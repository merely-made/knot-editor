// Copyright 2026 Mark Alan Boykin
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
// SPDX-License-Identifier: MPL-2.0

//! Resident Knot sync for one persona.
//!
//! `knot_endpoint` serves a projection to whoever launches it and exits with
//! them. This process instead stays up and keeps the persona's vault space
//! joined, which is what makes an edit on one device reach the others without
//! either being opened at the time.
//!
//! It deliberately does not serve a projection. Knot's endpoint is mounted per
//! session by a host; the sync lane wants a different lifetime, and running
//! both from one process would tie the lane's uptime to a viewer's.
//!
//! ```text
//! knot_sync_host [<data-root>] [<persona-uuid>] [--label <name>] [--log-file <path>]
//! pair and exit:   --pair-carrier <64-hex> --pair-writer <64-hex>
//! unpair and exit: --unpair-carrier <64-hex> --unpair-writer <64-hex>
//! what the others need: --pairing-facts
//! ```
//!
//! Both positionals are optional. Omitted, the family answers: the shared
//! root ([`pandect::shared_root`]), and the persona of the profile djinn has
//! open, so the ordinary machine runs `knot_sync_host` bare. A locked or
//! absent djinn is told plainly rather than guessed around, and a scratch root
//! or explicit persona still overrides, which is what the tests and receipts use.

use std::path::Path;

use dramatis::view::VaultLockView;
use ostiary::app_admission::AppId;
use castellan_client::custody_client::CustodyClient;
use knot_editor::{
    KnotSettings, KnotSyncHost, KnotSyncHostConfig, KnotSyncSettings, PersonalVaultKeys,
    StartupUnlockedPersonalVault, knot_settings_path,
};

const PAIRING_POLL: std::time::Duration = std::time::Duration::from_secs(5);

#[path = "knot_sync_host/args.rs"]
mod args;
use args::Args;

fn main() {
    // Before the runtime's threads start.
    knot_editor::declaration::claim_launch();
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("Knot's sync host could not start its runtime")
        .block_on(host());
}

async fn host() {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let open_profile = match args::names_no_persona(&argv) {
        true => Some(open_profile_persona().await),
        false => None,
    };
    let args = match args::parse_from(argv, open_profile) {
        Ok(args) => args,
        Err(message) => {
            eprintln!("{message}");
            std::process::exit(2);
        }
    };
    // Management verbs edit settings or derive public pairing facts. They do
    // not open Knot's vault or operation store, so they run beside a resident.
    if let Some(result) = management(&args).await {
        match result {
            Ok(message) => {
                println!("{message}");
                return;
            }
            Err(error) => {
                eprintln!("knot sync host: {error}");
                std::process::exit(1);
            }
        }
    }
    if let Err(error) = init_logging(args.log_file.as_deref()) {
        eprintln!("knot sync host: initialize logging: {error}");
        std::process::exit(1);
    }
    if let Err(error) = run(args).await {
        tracing::error!(%error, "knot sync host stopped");
        std::process::exit(1);
    }
}

async fn management(args: &Args) -> Option<Result<String, String>> {
    match (args.pairings.is_empty(), args.pairing_facts) {
        (false, _) => Some(pair(args)),
        (true, true) => Some(pairing_facts(args).await),
        (true, false) => None,
    }
}

/// Apply every pairing change, then write the settings once.
fn pair(args: &Args) -> Result<String, String> {
    let path = knot_settings_path(&args.data_root, args.persona);
    let mut settings = KnotSettings::load(&path).map_err(|error| error.to_string())?;
    let sync = settings.sync.get_or_insert_with(KnotSyncSettings::default);
    let mut lines = Vec::new();
    for change in &args.pairings {
        let key = knot_editor::parse_hex32(&change.key).map_err(|error| error.to_string())?;
        let (what, done) = match (change.carrier, change.add) {
            (true, true) => ("carrier", sync.pair_carrier(key)),
            (true, false) => ("carrier", sync.unpair_carrier(key)),
            (false, true) => ("writer", sync.pair(key)),
            (false, false) => ("writer", sync.unpair(key)),
        };
        let verb = match (change.add, done) {
            (true, true) => "paired",
            (false, true) => "unpaired",
            (true, false) => "already paired",
            (false, false) => "not paired",
        };
        lines.push(format!("{what} {} {verb}", change.key));
    }
    settings.save(&path).map_err(|error| error.to_string())?;
    lines.push(format!("settings: {}", path.display()));
    Ok(lines.join("\n"))
}

/// What the persona's other devices need to reach this one and read its
/// earlier logs (D89): its carrier key and its earlier writers. Its listed
/// author needs no pairing: the persona's documents admit it.
///
/// Custody answers without a second Knot store owner, so this runs beside
/// the resident.
async fn pairing_facts(args: &Args) -> Result<String, String> {
    let keys = PersonalVaultKeys::from_djinn_async(args.persona, Some(&args.label)).await?;
    let carrier = knot_editor::hex32(&keys.device().carrier().public_key());
    let path = knot_settings_path(&args.data_root, args.persona);
    let sync = KnotSettings::load(&path)
        .map_err(|error| error.to_string())?
        .sync
        .unwrap_or_default();
    let mut command = format!(
        "knot_sync_host <data-root> {} --pair-carrier {carrier}",
        args.persona.as_uuid()
    );
    for writer in &sync.paired_writers {
        command.push_str(&format!(" --pair-writer {}", writer.key));
    }
    let mut facts = format!(
        "carrier {carrier}\nauthor {}\nearlier writers {}\n\nOn each other device, run:\n  {command}",
        knot_editor::hex32(&keys.writer()),
        sync.paired_writers.len(),
    );
    if !sync.listed {
        facts.push_str(
            "\n\nThis device has not opened listed yet: its earlier writers are \
             complete after its first open.",
        );
    }
    Ok(facts)
}

async fn run(args: Args) -> Result<(), Box<dyn std::error::Error>> {
    let settings_file = knot_settings_path(&args.data_root, args.persona);
    let stored = KnotSettings::load(&settings_file)?;
    tracing::info!(
        path = %settings_file.display(),
        configured = stored.sync.is_some(),
        "knot sync settings"
    );
    let Some(sync) = stored.sync else {
        return Err(format!(
            "knot sync is not configured for this persona; add a sync section to {}",
            settings_file.display()
        )
        .into());
    };

    let snapshot = knot_editor::KnotSpaceAuthoritySnapshot::from_personal_settings(&sync)?;
    // A pending persona (djinn absent or Locked) stops here: no fallback key,
    // nothing opened (D12).
    let keys = PersonalVaultKeys::from_djinn_async(args.persona, Some(&args.label)).await?;
    let authority = StartupUnlockedPersonalVault::open(
        &args.data_root,
        args.persona,
        keys,
        snapshot.writers(),
    )?;
    // At the first listed open, every other author with a log here stays
    // admitted as an earlier writer (D89).
    let mut sync = sync;
    let authors = authority.store().authors().await?;
    let snapshot = match sync.adopt_earlier_writers(authors, authority.writer()) {
        false => snapshot,
        true => {
            KnotSettings { sync: Some(sync.clone()) }.save(&settings_file)?;
            let snapshot = knot_editor::KnotSpaceAuthoritySnapshot::from_personal_settings(&sync)?;
            for writer in snapshot.writers() {
                authority.store().admit_writer(writer);
            }
            tracing::info!(earlier = sync.paired_writers.len(), "took this store's earlier writers");
            snapshot
        }
    };

    let relays = murm_sync::overlay::HostPolicy::parse_relay_urls(
        sync.relay_urls.iter().map(String::as_str),
    )?;

    let host_config = KnotSyncHostConfig {
        authority: snapshot,
        relay_urls: relays,
    };
    // The one process that owns Knot's redb store also serves its projection
    // (the editor lane), so the source stays here beside the host.
    #[cfg(feature = "door-custody")]
    let mut provider: std::pin::Pin<Box<dyn std::future::Future<Output = ()>>> =
        Box::pin(std::future::pending());
    let mut host = if args.door_custody {
        #[cfg(feature = "door-custody")]
        {
            let (host, source) = open_door_host(&args, authority, host_config).await?;
            if let Some(route) = args.offer_route.clone() {
                provider = Box::pin(offer_projection(source.clone(), route));
            }
            // The source holds the retention port: keep it for the process's life.
            std::mem::forget(source);
            host
        }
        #[cfg(not(feature = "door-custody"))]
        {
            return Err("--door-custody needs a build with the door-custody feature".into());
        }
    } else {
        KnotSyncHost::open(authority.store(), authority.device(), host_config).await?
    };

    if let Some(path) = &args.ticket_file {
        let ticket = host.ticket().await?;
        std::fs::write(path, ticket)?;
    }

    // The carrier is what the other devices dial; `--pairing-facts` prints
    // what they need.
    tracing::info!(
        persona = %args.persona.as_uuid(),
        carrier = %knot_editor::hex32(&host.node_id()),
        carriers = sync.paired_carriers.len(),
        earlier_writers = sync.paired_writers.len(),
        relays = sync.relay_urls.len(),
        "knot vault sync listening"
    );
    if sync.paired_carriers.is_empty() {
        tracing::warn!(
            "no paired carriers: this device will hold its own vault and \
             converge with nothing"
        );
    }

    // Reconcile pairing live. Writer admission and evidence access are shared
    // mutable Personae materializations, while the address-book topic is only
    // the route used to reach that admitted identity. A lock in djinn revokes
    // the released keys, so the host stops with it (D11).
    let reconcile = async {
        loop {
            tokio::time::sleep(PAIRING_POLL).await;
            let reloaded = match KnotSettings::load(&settings_file) {
                Ok(settings) => settings,
                Err(error) => {
                    tracing::warn!(%error, "could not reload knot sync settings");
                    continue;
                }
            };
            let Some(sync) = reloaded.sync else { continue };
            let desired =
                match knot_editor::KnotSpaceAuthoritySnapshot::from_personal_settings(&sync) {
                    Ok(snapshot) => snapshot,
                    Err(error) => {
                        tracing::warn!(%error, "knot sync settings hold an unusable writer key");
                        continue;
                    }
                };
            match host.apply_authority(desired).await {
                Ok(true) => tracing::info!(
                    revision = %knot_editor::hex32(&host.authority_revision()),
                    "applied a new Knot space-authority revision"
                ),
                Ok(false) => {}
                Err(error) => {
                    tracing::warn!(%error, "could not apply Knot space authority");
                    continue;
                }
            }
            host.refresh_dial_hints(&settings_file).await;
            // Devices the persona lists since: evidence access follows them.
            if let Err(error) = host.refresh_listed().await {
                tracing::warn!(%error, "could not give listed devices evidence access");
            }
        }
    };
    #[cfg(not(feature = "door-custody"))]
    let provider = std::future::pending::<()>();
    tokio::select! {
        reason = until_locked() => {
            Err(format!("dropping the released Knot keys: {reason}").into())
        }
        // The projection offer never stops the host: sync is this process's
        // job, the editor lane its extra. An offer the door refuses or ends
        // is logged and the host carries on (a lock ends the process anyway).
        () = provider => Ok(()),
        () = reconcile => Ok(()),
    }
}

/// Open the host over the resident's blob custody. The vault source stays
/// alive beside it so the door-backed retention port has an owner and the
/// retained references of the synced documents are served again after a
/// restart (the leases are durable, the serving authority is not).
#[cfg(feature = "door-custody")]
async fn open_door_host(
    args: &Args,
    authority: StartupUnlockedPersonalVault,
    config: KnotSyncHostConfig,
) -> Result<(KnotSyncHost, knot_editor::KnotResidentSource), Box<dyn std::error::Error>> {
    use graphshell_door::blob_door::BlobDoorClient;
    use knot_editor::KnotContentRetentionPort;
    use knot_editor::DoorEvidence;
    use transport::BlobScope;

    let endpoint = ostiary::app_admission::configured_app_endpoint();
    let app = AppId::new(knot_editor::KNOT_APP_ID);
    let declaration = knot_editor::declaration::app_declaration();
    let custody = BlobDoorClient::open_declared_at(&endpoint, app.clone(), declaration.clone())
        .await?;
    let serving = BlobDoorClient::open_declared_at(&endpoint, app, declaration).await?;
    let store = authority.store().clone();
    let scope = BlobScope::new(store.space_id());
    let door = std::sync::Arc::new(DoorEvidence::open(custody, serving, scope).await?);
    let (source, device) = authority.into_resident_source_and_device()?;
    source.grant_content_retention(KnotContentRetentionPort::open_door(
        door.clone(),
        args.max_artifact_bytes,
    )?);
    let host = KnotSyncHost::open_with_door_evidence(
        &store,
        &device,
        config,
        door.clone(),
        args.max_artifact_bytes,
    )
    .await?;
    for reference in source.retained_evidence_references()? {
        // Refused (not leased) means the bytes are not here yet; a later
        // sync fetches them.
        if let Err(error) = host.retain_evidence(&reference).await {
            tracing::debug!(%error, "evidence not retained at startup");
        }
    }
    Ok((host, source))
}

/// Offer Knot's projection on `route` through the door's projection-provider
/// route: each viewer the owner permits gets its own session over the one
/// source this process holds, with the editor's write grant. If the door
/// refuses the offer (the owner granted no provider route) or later ends it,
/// the reason is logged and the future stays pending: it never stops the host.
#[cfg(feature = "door-custody")]
async fn offer_projection(source: knot_editor::KnotResidentSource, route: String) {
    let reason = offer_projection_until_ended(source, route).await;
    tracing::warn!(reason, "Knot's projection is no longer offered; sync continues");
    std::future::pending::<()>().await
}

#[cfg(feature = "door-custody")]
async fn offer_projection_until_ended(
    source: knot_editor::KnotResidentSource,
    route: String,
) -> String {
    use graphshell_door::{projection_offer::PROJECTION_PROVIDER_ROUTE, projection_provider};
    use ostiary::app_admission::AppRouteId;
    use ostiary::app_client::AppConnection;

    const LABEL: &str = "Knot";
    const MAX_SESSIONS: usize = 8;
    let offered = match AppRouteId::new(route) {
        Ok(route) => route,
        Err(error) => return format!("the offered route is not a route name: {error}"),
    };
    let provider_route =
        AppRouteId::new(PROJECTION_PROVIDER_ROUTE).expect("the provider protocol route is valid");
    let endpoint = ostiary::app_admission::configured_app_endpoint();
    let connection = match AppConnection::open_declared_route_at(
        &endpoint,
        AppId::new(knot_editor::KNOT_APP_ID),
        provider_route,
        knot_editor::declaration::offering(offered.clone(), LABEL),
    )
    .await
    {
        Ok(connection) => connection,
        Err(error) => return format!("the door refused the projection offer: {error}"),
    };
    tracing::info!(route = %offered.as_str(), "offering Knot's projection through the door");
    let rosette = knot_editor::KnotRosetteConfig::default();
    let result = projection_provider::serve(
        connection,
        offered,
        LABEL.into(),
        MAX_SESSIONS,
        move |_viewer| {
            Ok(source
                .session(Some(knot_editor::KnotWriteGrant::new(rosette.max_source_bytes)))
                .with_rosette_config(rosette))
        },
    )
    .await;
    match result {
        Ok(()) => "the provider session closed".into(),
        Err(error) => error.to_string(),
    }
}

/// The persona of the profile djinn has open: its UUID follows from the
/// profile's master key (persona document D23, D32). No wallet file is read.
async fn open_profile_persona() -> Result<personae::PersonaId, String> {
    let ask = async {
        let mut client = CustodyClient::open_declared(
            AppId::new(knot_editor::KNOT_APP_ID),
            knot_editor::declaration::app_declaration(),
        )
        .await?;
        client.status().await
    };
    let status = ask
        .await
        .map_err(|error| format!("djinn did not say which persona is open: {error}"))?;
    status
        .persona_public_key
        .map(|master| personae::PersonaId::for_master(&master))
        .ok_or_else(|| "djinn's vault is locked, so the open persona is not known".into())
}

/// Answers once djinn locks, or once it can no longer be asked.
async fn until_locked() -> String {
    let mut client = match CustodyClient::open_declared(
        AppId::new(knot_editor::KNOT_APP_ID),
        knot_editor::declaration::app_declaration(),
    )
    .await
    {
        Ok(client) => client,
        Err(error) => return error.to_string(),
    };
    let mut seen = VaultLockView::Unlocked;
    loop {
        match client.watch_lock(seen).await {
            Ok(VaultLockView::Locked) => return "djinn locked the vault".into(),
            Ok(lock) => seen = lock,
            Err(error) => return error.to_string(),
        }
    }
}


fn init_logging(path: Option<&Path>) -> Result<(), std::io::Error> {
    match path {
        Some(path) => {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let file = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)?;
            tracing_subscriber::fmt()
                .with_max_level(tracing::Level::INFO)
                .with_ansi(false)
                .with_writer(std::sync::Mutex::new(file))
                .init();
        }
        None => tracing_subscriber::fmt()
            .with_max_level(tracing::Level::INFO)
            .init(),
    }
    Ok(())
}
