#[path = "residue/mod.rs"]
mod residue;
mod residue_verdict;

#[allow(unused_imports)]
use knot_editor::{KnotFileStoreExt as _, KnotMemoryStoreExt as _};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use knot_editor::{
    KnotCaptureGrant, KnotFileRevisionV1, KnotResidentSource, KnotSyncEvent, KnotSyncFileStore,
    KnotSyncHost, KnotSyncHostConfig, KnotVault, KnotWriteGrant, VaultDocument,
};
use murm_sync::overlay::HostPolicy;
use murm_sync::{IrohOverlay, OverlayHost, sync_overlay_topic};
use p2panda_core::SigningKey;
use residue::*;
use residue_verdict::{Run, own_blocks, unjudged};
use transport::IrohTransport;

const RUNS: usize = 5;
const SPACE: [u8; 32] = [0x91; 32];
const VAULT_KEY: [u8; 32] = [0xa1; 32];

type Seed = &'static [u8; 32];

fn lend(seed: Seed) -> &'static [u8; 32] {
    seed
}

fn measure<F>(rt: &tokio::runtime::Runtime, name: &str, mut work: impl FnMut(usize) -> F) -> Vec<Run>
where
    F: Future<Output = ()> + Send + 'static,
{
    (0..RUNS).map(|n| measure_once(rt, name, work(n))).collect()
}

fn measure_once<F>(rt: &tokio::runtime::Runtime, name: &str, future: F) -> Run
where
    F: Future<Output = ()> + Send + 'static,
{
    let frame = std::mem::size_of::<F>();
    arm();
    rt.block_on(async { tokio::spawn(future).await.unwrap() });
    rt.block_on(async { tokio::time::sleep(std::time::Duration::from_millis(300)).await });
    let (hits, overflow) = disarm();
    assert!(!overflow, "{name}: the allocation table overflowed");
    let sizes = |live: bool| {
        let mut sizes: Vec<usize> = hits
            .iter()
            .filter(|h| h.live == live)
            .map(|h| h.size)
            .collect();
        sizes.sort_unstable();
        sizes
    };
    let (freed, live) = (sizes(false), sizes(true));
    println!(
        "knot residue {name}: live {live:?}, freed uncleared {} {freed:?} (outer frame {frame})",
        freed.len()
    );
    Run { freed, live, frame }
}

fn fixture(root: &Path, seed: Seed) -> (KnotVault, KnotSyncFileStore) {
    let writer = *SigningKey::from_bytes(seed).verifying_key().as_bytes();
    std::fs::create_dir_all(root).unwrap();
    let vault = KnotVault::open(root.join("vault"), VAULT_KEY).unwrap();
    let store = KnotSyncFileStore::open(root.join("sync.redb"), SPACE, [writer]).unwrap();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    runtime
        .block_on(store.author(lend(seed), &vault, &note("setup")))
        .unwrap();
    (vault, store)
}

fn note(id: &str) -> KnotSyncEvent {
    KnotSyncEvent::Put(VaultDocument {
        id: id.into(),
        title: "Note".into(),
        body: b"# Residue\n".to_vec(),
        media_type: "text/djot".into(),
    })
}

fn revision() -> KnotFileRevisionV1 {
    KnotFileRevisionV1 {
        document_id: "file:essay".into(),
        title: "Essay".into(),
        media_type: "text/x-djot".into(),
        body: b"reviewed source\n".to_vec(),
    }
}

async fn author(vault: KnotVault, store: KnotSyncFileStore, seed: Seed) {
    store
        .author(lend(seed), &vault, &note("authored"))
        .await
        .unwrap();
}

async fn source_and_session(vault: KnotVault, store: KnotSyncFileStore, seed: Seed) {
    tokio::task::spawn_blocking(move || {
        let source = KnotResidentSource::from_synced_vault(vault, store, lend(seed)).unwrap();
        let session = source.session(Some(KnotWriteGrant::new(4096)));
        drop(session);
        drop(source);
    })
    .await
    .unwrap();
}

async fn capture(vault: KnotVault, store: KnotSyncFileStore, seed: Seed) {
    tokio::task::spawn_blocking(move || {
        let source = KnotResidentSource::from_synced_vault(vault, store, lend(seed)).unwrap();
        let port = source
            .capture_retention(KnotCaptureGrant::new([revision().document_id], 4096))
            .unwrap();
        let prepared = port.prepare(revision()).unwrap();
        assert!(!port.retain(&prepared).unwrap().already_retained);
        drop(port);
        drop(source);
    })
    .await
    .unwrap();
}

async fn sync_host(store: KnotSyncFileStore, seed: Seed) {
    let host = KnotSyncHost::open(&store, lend(seed), KnotSyncHostConfig::default())
        .await
        .unwrap();
    host.close().await.unwrap();
    drop(store);
}

async fn carrier_and_overlay(seed: Seed) {
    let carrier = Arc::new(
        IrohTransport::builder_from_seed_ref(seed)
            .bind()
            .await
            .unwrap(),
    );
    let overlay = IrohOverlay::builder()
        .gossip()
        .mount(Arc::clone(&carrier))
        .await
        .unwrap();
    drop(overlay);
    carrier.close().await.unwrap();
    drop(carrier);
}

async fn overlay_alone(seed: Seed, mdns: bool) {
    let host = bind_overlay(seed, SPACE, mdns).await;
    host.close().await.unwrap();
    drop(host);
}

async fn joined_alone(store: KnotSyncFileStore, seed: Seed) {
    let host = bind_overlay(seed, store.space_id(), true).await;
    let (endpoint, gossip) = host.overlay().space_parts().unwrap();
    let joined = store.join(&endpoint, &gossip).await.unwrap();
    joined.leave_and_wait().await.unwrap();
    host.close().await.unwrap();
    drop((host, store));
}

async fn bind_overlay(seed: Seed, space: [u8; 32], mdns: bool) -> OverlayHost {
    let default = HostPolicy::default();
    let policy = HostPolicy {
        mdns: if mdns { default.mdns.clone() } else { None },
        ..default
    };
    OverlayHost::bind(
        IrohTransport::builder_from_seed_ref(seed),
        IrohOverlay::builder().gossip(),
        sync_overlay_topic(space),
        &policy,
    )
    .await
    .unwrap()
}

async fn iroh_alone(seed: Seed) {
    let endpoint = iroh::Endpoint::builder(iroh::endpoint::presets::Minimal)
        .secret_key(iroh::SecretKey::from_bytes(seed))
        .bind()
        .await
        .unwrap();
    endpoint.close().await;
}

fn main() {
    let seed: [u8; 32] = canary_bytes(0);
    positive_control(&seed);
    clear_canaries();
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let seed: Seed = Box::leak(Box::new(seed));
    let root = |name: &str, n: usize| -> PathBuf { dir.path().join(format!("{name}-{n}")) };
    plant(0, "Knot signing seed", seed, true);

    let (vault, store) = fixture(&root("control", 0), seed);
    arm();
    let held = KnotResidentSource::from_synced_vault(vault, store, lend(seed)).unwrap();
    let (hits, overflow) = disarm();
    let live = hits.iter().filter(|h| h.live).count();
    println!("knot control: a held resident source keeps the seed in {live} live block(s)");
    assert!(!overflow && live > 0, "the instrument must see Knot's live seed");
    drop(held);

    let mut failures = Vec::new();
    let mut strict = |name: &str, run: Run| {
        if !run.freed.is_empty() || !run.live.is_empty() {
            failures.push(format!(
                "{name}: live {:?}, freed uncleared {:?}",
                run.live, run.freed
            ));
        }
    };
    let (vault, store) = fixture(&root("author", 0), seed);
    strict("author", measure_once(&rt, "author", author(vault, store, seed)));
    let (vault, store) = fixture(&root("session", 0), seed);
    strict(
        "source and session",
        measure_once(&rt, "source and session", source_and_session(vault, store, seed)),
    );
    let (vault, store) = fixture(&root("capture", 0), seed);
    strict(
        "capture retention",
        measure_once(&rt, "capture retention", capture(vault, store, seed)),
    );

    let iroh = measure(&rt, "iroh endpoint alone", |_| iroh_alone(seed));
    let mounted = measure(&rt, "carrier and overlay alone, gossip", |_| {
        carrier_and_overlay(seed)
    });
    let overlay = measure(&rt, "overlay host alone, mDNS on", |_| overlay_alone(seed, true));
    let quiet = measure(&rt, "overlay host alone, mDNS off", |_| overlay_alone(seed, false));
    let stores = |kind: &str| {
        (0..RUNS)
            .map(|n| fixture(&root(kind, n), seed).1)
            .collect::<Vec<_>>()
            .into_iter()
    };
    let mut joins = stores("join");
    let joined = measure(&rt, "overlay host and Knot's join, seed held here", |_| {
        joined_alone(joins.next().unwrap(), seed)
    });
    let mut hosts = stores("host");
    let host = measure(&rt, "sync host", |_| sync_host(hosts.next().unwrap(), seed));
    clear_canaries();
    drop(rt);

    println!(
        "knot residue overlay host, mDNS on, beyond iroh and the carrier and overlay {:?}",
        own_blocks(&overlay, &[&iroh, &mounted])
    );
    println!(
        "knot residue overlay host, mDNS off, beyond iroh and the carrier and overlay {:?}",
        own_blocks(&quiet, &[&iroh, &mounted])
    );
    println!(
        "knot residue join, beyond iroh, the carrier and overlay, and the overlay host {:?}",
        own_blocks(&joined, &[&iroh, &mounted, &overlay])
    );

    let baselines: [&[Run]; 3] = [&iroh, &mounted, &joined];
    let own = own_blocks(&host, &baselines);
    println!("knot residue sync host: blocks (live, size) beyond the join baseline {own:?}");
    if !own.is_empty() {
        failures.push(format!("sync host: Knot's own blocks {own:?}"));
    }
    let unjudged = unjudged(&host, &baselines);
    for block in &unjudged {
        println!("knot residue sync host: unjudged {block}");
    }
    if !failures.is_empty() {
        println!("knot residue: FAILED {failures:?}");
        std::process::exit(1);
    }
    println!(
        "knot residue: no seed-bearing block (live, size) is in all {RUNS} sync-host runs and \
         absent from every baseline run; {} host block(s) unjudged, listed above",
        unjudged.len()
    );
}
