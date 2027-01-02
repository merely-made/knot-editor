use std::sync::Arc;
use std::time::Duration;

use castellan::{
    authority::PersonaeHost,
    custody::{IdentityVault, InMemoryStorage, Profile},
};
use castellan_client::custody::ReleasedEpochKey;
use djinn::door::app_admission::{AllowedAppRoutes, AppRouteGrants};
use graphshell_host::endpoint_catalog::ResidentEndpointCatalog;
use knot_editor::declaration::RESERVOIR_ROUTE;
use knot_editor::{
    KNOT_APP_ID, KnotDevice, PersonalVaultKeys, SharedHistory, StartupUnlockedPersonalVault,
    VaultDocument, persona_vault_root,
};
use mere_resident::door::app_broker::{AppEndpointCatalog, serve_app_broker};
use ostiary::app_admission::AppId;
use ostiary::route::ResidentEndpointRoute;
use personae::{Ed25519Keypair, PersonaId, ProfileId};

#[path = "support/notes_door.rs"]
mod notes_door;

fn address() -> String {
    let name = uuid::Uuid::new_v4();
    if cfg!(windows) {
        format!(r"\\.\pipe\knot-history-{name}")
    } else {
        format!("/tmp/knot-history-{name}.sock")
    }
}

async fn djinn(root: &std::path::Path, persona: PersonaId) -> String {
    with_window(root, persona).await.0
}

type Window = (
    mere_resident::resident_reservoir::ResidentReservoir,
    mere_resident::resident_mere::MereRoutes,
);
async fn with_window(root: &std::path::Path, persona: PersonaId) -> (String, Arc<Window>) {
    let catalog = AppEndpointCatalog::new(ResidentEndpointCatalog::new());
    let route = |name| ResidentEndpointRoute::new(name, Duration::from_millis(50)).unwrap();
    let grants = AppRouteGrants::new(AllowedAppRoutes::new([
        (AppId::new(KNOT_APP_ID), route("mere/notes")),
        (AppId::new(KNOT_APP_ID), route(RESERVOIR_ROUTE)),
    ]));
    let window = Arc::new(notes_door::keep_notes(root, persona, &catalog, &grants).await);
    let kept = window.clone();
    let host = Arc::new(PersonaeHost::new(
        IdentityVault::with_profile(
            InMemoryStorage::new(),
            Profile::new(
                ProfileId("knot-history".into()),
                "Knot history fixture",
                Ed25519Keypair::from_seed([0x4c; 32]),
            ),
        ),
        None,
        dramatis::view::VaultProtectionView::Ephemeral,
    ));
    let endpoint = address();
    let serving = endpoint.clone();
    tokio::spawn(async move {
        let _kept = kept;
        let keeper = Arc::new(dramatis_resident::keeper::Keeper::new(host));
        serve_app_broker(&serving, keeper, grants, 60_000, None, catalog)
            .await
            .unwrap();
    });
    for _ in 0..200 {
        if ostiary::local_endpoint::connect_local(&endpoint)
            .await
            .is_ok()
        {
            return (endpoint, window);
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("the door never opened");
}

fn keys() -> PersonalVaultKeys {
    let released: Vec<_> = PersonalVaultKeys::requests()
        .into_iter()
        .map(|request| ReleasedEpochKey {
            request,
            generation: uuid::Uuid::from_bytes([7; 16]),
            key: [7; 32],
        })
        .collect();
    PersonalVaultKeys::from_released(&released, KnotDevice::fixture([7; 32])).unwrap()
}

fn note(id: &str) -> VaultDocument {
    VaultDocument {
        id: id.into(),
        title: id.into(),
        body: format!("# {id}\n").into_bytes(),
        media_type: "text/djot".into(),
    }
}

fn titles(vault: &StartupUnlockedPersonalVault) -> Vec<String> {
    let mut titles: Vec<_> = vault
        .relation_projection()
        .unwrap()
        .documents
        .into_iter()
        .map(|document| document.id)
        .collect();
    titles.sort();
    titles
}

#[tokio::test(flavor = "multi_thread")]
async fn existing_documents_move_into_djinn_and_two_knots_share_them() {
    let persona = PersonaId::new();
    let resident = tempfile::tempdir().unwrap();
    let endpoint = djinn(resident.path(), persona).await;
    tokio::task::spawn_blocking(move || {
        let data = tempfile::tempdir().unwrap();
        let root = data.path();
        let before = StartupUnlockedPersonalVault::open(root, persona, keys(), []).unwrap();
        before.author_document(note("first")).unwrap();
        before.author_document(note("second")).unwrap();
        drop(before);
        let file = persona_vault_root(root, persona).join("knot/sync.redb");
        assert!(file.is_file());

        let shared = || {
            let history = SharedHistory::open_at(endpoint.clone(), persona).unwrap();
            keys().with_history(history)
        };
        let desktop = StartupUnlockedPersonalVault::open(root, persona, shared(), []).unwrap();
        assert_eq!(titles(&desktop), ["first", "second"]);
        let sync =
            StartupUnlockedPersonalVault::open_existing(root, persona, || Ok(shared())).unwrap();
        desktop.author_document(note("third")).unwrap();
        sync.author_document(note("fourth")).unwrap();
        for open in [&desktop, &sync] {
            assert_eq!(titles(open), ["first", "fourth", "second", "third"]);
        }
        drop((desktop, sync));

        let old = StartupUnlockedPersonalVault::open(root, persona, keys(), []).unwrap();
        assert_eq!(titles(&old), ["first", "second"]);
        drop(old);

        let again = StartupUnlockedPersonalVault::open(root, persona, shared(), []).unwrap();
        assert_eq!(titles(&again).len(), 4);
        let elsewhere = tempfile::tempdir().unwrap();
        let fresh =
            StartupUnlockedPersonalVault::open(elsewhere.path(), persona, shared(), []).unwrap();
        assert_eq!(titles(&fresh).len(), 4);
    })
    .await
    .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn additional_notebook_reopens_on_its_own_history() {
    use mere_resident::resident_reservoir::client::Client;
    let persona = PersonaId::new();
    let resident = tempfile::tempdir().unwrap();
    let endpoint = djinn(resident.path(), persona).await;
    let mut client = Client::connect(
        &endpoint,
        AppId::new(KNOT_APP_ID),
        knot_editor::declaration::app_declaration(),
    )
    .await
    .unwrap();
    let home = client.create_local("Other notebook".into()).await.unwrap();
    tokio::task::spawn_blocking(move || {
        let data = tempfile::tempdir().unwrap();
        let root = data.path();
        let other = || {
            SharedHistory::open_at_in(endpoint.clone(), persona, home)
                .map(|history| keys().with_history(history))
        };
        let personal = || {
            SharedHistory::open_at(endpoint.clone(), persona)
                .map(|history| keys().with_history(history))
        };
        let a = StartupUnlockedPersonalVault::open(root, persona, personal().unwrap(), []).unwrap();
        let b = StartupUnlockedPersonalVault::open(root, persona, other().unwrap(), []).unwrap();
        a.author_document(note("personal")).unwrap();
        b.author_document(note("private")).unwrap();
        assert_eq!(titles(&a), ["personal"]);
        assert_eq!(titles(&b), ["private"]);
        assert_ne!(a.store().space_id(), b.store().space_id());
        drop((a, b));
        assert!(
            StartupUnlockedPersonalVault::open_existing_in(root, persona, home, personal).is_err()
        );
        let reopened =
            StartupUnlockedPersonalVault::open_existing_in(root, persona, home, other).unwrap();
        assert_eq!(titles(&reopened), ["private"]);
        let default = StartupUnlockedPersonalVault::open_existing(root, persona, personal).unwrap();
        assert_eq!(titles(&default), ["personal"]);
    })
    .await
    .unwrap();
}

#[cfg(any(feature = "projection-provider", feature = "live-drafts"))]
#[tokio::test(flavor = "multi_thread")]
async fn reviewed_import_reopens_fresh_and_rejects_stale_or_unbounded_writes() {
    use domain_store::imports::{Location, Owner, Pair};
    use knot_editor::{KnotSettings, KnotSyncSettings, imports, knot_settings_path};
    use mere_resident::resident_reservoir::client::Client;
    let persona = PersonaId::new();
    let resident = tempfile::tempdir().unwrap();
    let endpoint = djinn(resident.path(), persona).await;
    let mut client = Client::connect(
        &endpoint,
        AppId::new(KNOT_APP_ID),
        knot_editor::declaration::app_declaration(),
    )
    .await
    .unwrap();
    let home = client.create_local("Destination".into()).await.unwrap();
    tokio::task::spawn_blocking(move || {
        let data = tempfile::tempdir().unwrap();
        let root = data.path();
        let pair = Pair {
            source: Location::personal(persona),
            destination: Location { persona, home },
            widening: false,
        };
        let issue = move |l: Location| {
            SharedHistory::open_at_in(endpoint.clone(), l.persona, l.home)
                .map(|history| keys().with_history(history))
        };
        let a = StartupUnlockedPersonalVault::open(root, persona, issue(pair.source).unwrap(), [])
            .unwrap();
        let b =
            StartupUnlockedPersonalVault::open(root, persona, issue(pair.destination).unwrap(), [])
                .unwrap();
        let mut saved = note("saved");
        saved.body = "original λ\n".as_bytes().to_vec();
        a.author_document(saved.clone()).unwrap();
        let mut owner = imports::owner(root, persona, 4096, issue.clone());
        assert_eq!(owner.catalog(pair).unwrap().len(), 1);
        let review = owner.plan(pair, &saved.id, &[]).unwrap();
        assert!(
            owner
                .install(pair, &review, Arc::new(|| Err("withdrawn".into())))
                .is_err()
        );
        saved.title = "  À  saved title  ".into();
        saved.body = "changed λ:\nhttps://example.test/kept\r\n".as_bytes().to_vec();
        a.author_document(saved.clone()).unwrap();
        assert!(owner.install(pair, &review, Arc::new(|| Ok(()))).is_err());
        assert!(titles(&b).is_empty());
        let review = owner.plan(pair, &saved.id, &[]).unwrap();
        let receipt = owner.install(pair, &review, Arc::new(|| Ok(()))).unwrap();
        assert_ne!(receipt.key, saved.id);
        assert!(owner.install(pair, &review, Arc::new(|| Ok(()))).is_err());
        assert_eq!(
            a.relation_projection().unwrap().documents,
            vec![saved.clone()]
        );
        drop((a, b));
        let again = StartupUnlockedPersonalVault::open_existing_in(root, persona, home, || {
            issue(pair.destination)
        })
        .unwrap();
        let view = again.relation_projection().unwrap();
        saved.id = receipt.key;
        assert_eq!(view.documents, vec![saved.clone()]);
        assert_eq!(view.document_heads.len(), 1);
        drop(again);
        let settings = KnotSettings {
            sync: Some(KnotSyncSettings {
                listed: true,
                ..Default::default()
            }),
        };
        settings.save(&knot_settings_path(root, persona)).unwrap();
        let reverse = Pair {
            source: pair.destination,
            destination: pair.source,
            widening: true,
        };
        let reason = owner.plan(reverse, &saved.id, &[]).unwrap_err();
        assert!(reason.contains("device list"), "{reason}");
    })
    .await
    .unwrap();
}

#[cfg(any(feature = "projection-provider", feature = "live-drafts"))]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn trusted_review_crosses_the_admitted_door_and_installs_exactly_once() {
    use domain_store::imports::{Location, serve};
    use mere_resident::resident_reservoir::{client::Client, copies::Desk};
    let root = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let persona = PersonaId::new();
    let (endpoint, window) = with_window(root.path(), persona).await;
    let declaration = knot_editor::declaration::app_declaration();
    let mut client = Client::connect(&endpoint, AppId::new(KNOT_APP_ID), declaration.clone())
        .await
        .unwrap();
    let dest = client.create_local("Second notebook".into()).await.unwrap();
    let source = Location::personal(persona);
    let at = Location {
        persona,
        home: dest,
    };
    let addr = endpoint.clone();
    let keys_for = move |l: Location| {
        SharedHistory::open_at_in(addr.clone(), l.persona, l.home).map(|s| keys().with_history(s))
    };
    let setup = keys_for.clone();
    let dir = data.path().to_path_buf();
    tokio::task::spawn_blocking(move || {
        let a =
            StartupUnlockedPersonalVault::open(&dir, persona, setup(source).unwrap(), []).unwrap();
        let b = StartupUnlockedPersonalVault::open(&dir, persona, setup(at).unwrap(), []).unwrap();
        a.author_document(note("visible")).unwrap();
        assert!(titles(&b).is_empty());
    })
    .await
    .unwrap();
    let owner = knot_editor::imports::owner(data.path(), persona, 4096, keys_for.clone());
    let _service = serve(endpoint, KNOT_APP_ID, declaration, owner).unwrap();
    let mut d = Desk::default();
    let (r, routes) = &*window;
    macro_rules! click {
        ($menu:expr,$label:expr) => {{
            let index = $menu
                .actions
                .iter()
                .position(|l| l.contains($label))
                .unwrap_or_else(|| panic!("{} in {:?}: {}", $label, $menu.actions, $menu.text));
            d.respond(r, routes, Some(($menu.token, index)))
                .await
                .unwrap()
        }};
    }
    tokio::time::timeout(Duration::from_secs(50), async {
        for repeat in [false, true] {
            let start = loop {
                let menu = d.respond(r, routes, None).await.unwrap();
                if menu
                    .actions
                    .iter()
                    .any(|a| a.contains("knot-editor → Second notebook"))
                {
                    break menu;
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            };
            let items = click!(start, "knot-editor → Second notebook");
            let review = click!(items, "visible");
            assert_eq!(review.text.contains("Already copied"), repeat);
            if !repeat {
                let ok = click!(review, "Approve selected");
                let result = click!(ok, "Make independent copy");
                assert!(
                    result.text.contains("Private receipt saved"),
                    "{}",
                    result.text
                );
            }
        }
    })
    .await
    .expect("the owner review stalled");
    tokio::task::spawn_blocking(move || {
        let saved =
            StartupUnlockedPersonalVault::open_existing_in(data.path(), persona, dest, || {
                keys_for(at)
            })
            .unwrap();
        let view = saved.relation_projection().unwrap();
        assert_eq!(view.documents.len(), 1);
        assert_ne!(view.documents[0].id, "visible");
        assert_eq!(view.documents[0].body, note("visible").body);
    })
    .await
    .unwrap();
}
