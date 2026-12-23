#![cfg(feature = "door-custody")]

#[allow(unused_imports)]
use knot_editor::{KnotFileStoreExt as _, KnotMemoryStoreExt as _};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use castellan::authority::PersonaeHost;
use castellan::custody::{IdentityStorage, IdentityVault, InMemoryStorage, Profile};
use chirograph::{KnotClipArtifactRoleV1, KnotClipArtifactV1};
use djinn::door::app_admission::{AllowedAppRoutes, AppRouteGrants};
use dramatis::view::VaultProtectionView;
use dramatis_resident::keeper::Keeper;
use graphshell_host::endpoint_catalog::ResidentEndpointCatalog;
use knot_editor::{
    KnotAuthoritySource, KnotClipEvidenceRef, KnotEvidenceFetchStatus, KnotSettings,
    KnotSpaceAuthoritySnapshot, KnotSyncFileStore, KnotSyncHost, KnotSyncHostConfig,
    KnotSyncHostError, KnotSyncSettings, PersonalVaultKeys,
    StartupUnlockedPersonalVault, VaultDocument, knot_settings_path,
};
use mere_resident::door::app_broker::{AppEndpointCatalog, serve_app_broker};
use mere_resident::resident_blob_door::BlobDoor;
use mere_resident::resident_blobs::ResidentBlobCustody;
use mere_resident::settings::{ResidentContentSettings, SupervisedAppSettings};
use mere_resident::supervisor::AppSupervisor;
use ostiary::declaration::AppGrant;
use personae::{Ed25519Keypair, PersonaId, ProfileId};
use transport::{BlobLease, BlobScope};

const DEVICE: &str = "supervised-evidence";

#[path = "support/custody_device.rs"]
mod custody_device;
#[path = "support/notes_door.rs"]
mod notes_door;

const MASTER: [u8; 32] = [0x5e; 32];

fn chain_root() -> personae::carry::PersonaChainRoot {
    personae::carry::PersonaChainRoot(Ed25519Keypair::from_seed(MASTER).public_key().to_bytes())
}

fn persona() -> PersonaId {
    chain_root().persona_id()
}

fn owner_grant() -> Vec<AppGrant> {
    serde_json::from_value(serde_json::json!([{
        "app": "knot-editor",
        "routes": [
            {"exact": "custody"},
            {"exact": "blob-custody-v1"},
            {"exact": "reservoir"},
            {"prefix": "mere/"}
        ],
        "custody": {
            "operations": [
                "status", "roster", "watch_lock", "release_epoch_keys",
                "device_carrier_key", "device_author_key", "device_author_sign",
                "documents", "publish_device_entries"
            ],
            "epoch": [{"prefix": "mere.knot."}],
            "device_labels": [{"exact": "knot"}]
        }
    }]))
    .unwrap()
}

fn resident_host(wallet: Option<&std::path::Path>) -> Arc<PersonaeHost<InMemoryStorage>> {
    let profile = Profile::new(
        ProfileId("default".into()),
        "Default",
        Ed25519Keypair::from_seed(MASTER),
    );
    let storage = InMemoryStorage::new();
    storage.save_profile(&profile).unwrap();
    Arc::new(PersonaeHost::new(
        IdentityVault::with_profile(storage, profile),
        wallet.map(std::path::Path::to_path_buf),
        VaultProtectionView::Ephemeral,
    ))
}

fn artifact(uri: &str, bytes: &[u8]) -> KnotClipArtifactV1 {
    KnotClipArtifactV1 {
        role: KnotClipArtifactRoleV1::SourceResponse,
        media_type: "text/plain".into(),
        canonical_uri: uri.into(),
        bytes: bytes.to_vec(),
    }
}

fn reference_to(artifact: &KnotClipArtifactV1) -> KnotClipEvidenceRef {
    KnotClipEvidenceRef::portable(artifact)
}

fn provenance(references: &[KnotClipEvidenceRef]) -> Vec<u8> {
    let block = serde_json::json!({
        "schema": "knot.clip.insert/v2",
        "evidence": references,
    });
    format!(
        "# Supervised evidence\n\n```knot.clip.provenance\n{}\n```\n",
        serde_json::to_string(&block).unwrap()
    )
    .into_bytes()
}

#[test]
fn the_declaration_asks_for_what_the_owner_granted() {
    let declaration = knot_editor::declaration::app_declaration();
    assert!(declaration.declares_route(&ostiary::app_admission::AppRouteId::new("blob-custody-v1").unwrap()));
    let grant = owner_grant().remove(0);
    for request in PersonalVaultKeys::requests() {
        assert!(
            request.context.starts_with("mere.knot."),
            "{} is outside the granted epoch prefix",
            request.context
        );
    }
    assert_eq!(grant.app.as_str(), knot_editor::KNOT_APP_ID);
    let contexts: Vec<_> = PersonalVaultKeys::requests()
        .into_iter()
        .map(|request| (request.context, request.device_bound, request.public_only))
        .collect();
    assert_eq!(
        contexts,
        [("mere.knot.persona-vault.root.v1".to_string(), false, false)]
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_peer_fetches_evidence_from_the_supervised_child_and_revocation_cuts_it_off() {
    let temp = tempfile::tempdir().unwrap();
    let data_root = temp.path().join("shared");
    std::fs::create_dir_all(&data_root).unwrap();
    castellan::custody::os_kek::install_memory_os_kek(&data_root);
    castellan::custody::wallet::ensure_wallet_state(&data_root, chain_root(), DEVICE).unwrap();

    let released = dramatis_resident::custody::epoch_keys(
        &dramatis_resident::custody::ReleasePolicy::none()
            .with_declared_epochs(&knot_editor::declaration::app_declaration().custody.epoch),
        &data_root,
        persona(),
        Some(DEVICE),
        &PersonalVaultKeys::requests(),
    )
    .unwrap();
    let (device, child_carrier) = custody_device::custody_device(
        resident_host(Some(&data_root)),
        &data_root,
        persona(),
        DEVICE,
        Ed25519Keypair::from_seed(MASTER).public_key().to_bytes(),
    );
    let child_keys = PersonalVaultKeys::from_released(&released, device).unwrap();
    let child_writer = child_keys.writer();

    let peer_seed = [0x77u8; 32];
    let peer_writer = *p2panda_core::SigningKey::from_bytes(&peer_seed)
        .verifying_key()
        .as_bytes();
    let mut sync = KnotSyncSettings::default();
    assert!(sync.pair(peer_writer));
    let settings_file = knot_settings_path(&data_root, persona());
    KnotSettings { sync: Some(sync) }.save(&settings_file).unwrap();

    let first = artifact("https://example.test/first", b"evidence served before revocation");
    let second = artifact("https://example.test/second", b"evidence asked for after revocation");
    let (first_ref, second_ref) = (reference_to(&first), reference_to(&second));
    let space = {
        let vault = StartupUnlockedPersonalVault::open(&data_root, persona(), child_keys, [peer_writer]).unwrap();
        vault
            .author_document(VaultDocument {
                id: "supervised".into(),
                title: "Supervised".into(),
                body: provenance(&[first_ref.clone(), second_ref.clone()]),
                media_type: "text/djot".into(),
            })
            .unwrap();
        vault.store().space_id()
    };

    let custody = ResidentBlobCustody::open(
        &temp.path().join("resident"),
        &ResidentContentSettings {
            gc_interval_seconds: 60,
            ..ResidentContentSettings::default()
        },
    )
    .await
    .unwrap();
    let scope = BlobScope::new(space);
    for artifact in [&first, &second] {
        let digest = blake3::hash(&artifact.bytes);
        let lease = BlobLease::new(scope, knot_editor::EVIDENCE_LEASE, digest.as_bytes()).unwrap();
        custody
            .blobs()
            .put_bytes_leased(artifact.bytes.clone(), &lease)
            .await
            .unwrap();
    }
    let door = BlobDoor::new(custody.clone());
    let mut catalog = ResidentEndpointCatalog::new();
    let route = door.register(&mut catalog).unwrap();
    let grants = AppRouteGrants::new(AllowedAppRoutes::none());
    grants.update(|routes| routes.serve(route));
    mere_resident::custody::grant(&grants).unwrap();
    mere_resident::applications::install(
        &grants,
        mere_resident::applications::validated(owner_grant()).unwrap(),
    );
    let catalog = AppEndpointCatalog::new(catalog);
    let meres = temp.path().join("meres");
    let kept = notes_door::keep_notes(&meres, persona(), &catalog, &grants).await;
    let endpoint = door_endpoint("knot-supervised");
    let keeper = Arc::new(Keeper::new(resident_host(Some(&data_root))));
    let serving = endpoint.clone();
    let server = tokio::spawn(async move {
        let _ = serve_app_broker(&serving, keeper, grants, 60_000, None, catalog).await;
    });

    let ticket_file = temp.path().join("ticket");
    let mut supervisor = AppSupervisor::new(
        SupervisedAppSettings {
            app: knot_editor::KNOT_APP_ID.into(),
            command: env!("CARGO_BIN_EXE_knot_sync_host").into(),
            args: vec![
                "{data_root}".into(),
                persona().as_uuid().to_string(),
                "--label".into(),
                DEVICE.into(),
                "--door-custody".into(),
                "--ticket-file".into(),
                ticket_file.display().to_string(),
            ],
        },
        &data_root,
    );
    wait_for(|| Path::new(&endpoint).exists(), "the door never bound").await;
    assert!(supervisor.start(&endpoint).unwrap());
    wait_for(|| ticket_file.exists(), "the supervised child never listened").await;
    let ticket = std::fs::read_to_string(&ticket_file).unwrap();

    let peer_store = KnotSyncFileStore::open(
        temp.path().join("peer.redb"),
        space,
        [child_writer, peer_writer],
    )
    .unwrap();
    let peer_blobs = Arc::new(
        transport::BlobStore::open(temp.path().join("peer-evidence"))
            .await
            .unwrap(),
    );
    let peer = KnotSyncHost::open_with_evidence(
        &peer_store,
        &peer_seed,
        KnotSyncHostConfig {
            authority: KnotSpaceAuthoritySnapshot::new(
                KnotAuthoritySource::PersonalPairing,
                [child_writer],
                [child_carrier],
                [child_carrier],
                [(child_carrier, ticket)],
            ),
            relay_urls: vec![],
        },
        Arc::clone(&peer_blobs),
        4096,
    )
    .await
    .unwrap();

    let fetched = retry_fetch(&peer, &first_ref, child_carrier).await;
    assert_eq!(fetched, KnotEvidenceFetchStatus::Fetched, "the child serves through the door");
    assert_eq!(peer.read_evidence(&first_ref).await.unwrap(), first.bytes);

    door.revoke(knot_editor::KNOT_APP_ID).await.unwrap();
    let refused = peer.fetch_evidence(&second_ref, child_carrier).await;
    assert!(
        matches!(refused, Err(KnotSyncHostError::EvidenceBlob(_))),
        "revocation cuts the child off: {refused:?}"
    );
    assert!(custody
        .blobs()
        .leased_hashes(scope)
        .await
        .unwrap()
        .contains(&second_ref.blob_hash().unwrap()));

    assert!(supervisor.stop().await.unwrap());
    peer.close().await.unwrap();
    server.abort();
    let _ = server.await;
    drop(kept);
    drop(door);
    drop(custody);
}

fn door_endpoint(name: &str) -> String {
    let unique = format!("{name}-{}", uuid::Uuid::new_v4());
    #[cfg(windows)]
    return format!(r"\\.\pipe\{unique}");
    #[cfg(not(windows))]
    return std::env::temp_dir().join(format!("{unique}.sock")).display().to_string();
}

async fn wait_for(mut ready: impl FnMut() -> bool, message: &str) {
    tokio::time::timeout(Duration::from_secs(60), async {
        while !ready() {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("{message}"));
}

async fn retry_fetch(
    peer: &KnotSyncHost,
    reference: &KnotClipEvidenceRef,
    from: [u8; 32],
) -> KnotEvidenceFetchStatus {
    let mut last = None;
    for _ in 0..120 {
        match peer.fetch_evidence(reference, from).await {
            Ok(receipt) => return receipt.status,
            Err(error) => last = Some(error),
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    panic!("the peer never fetched the evidence: {last:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_door_backed_retention_port_retains_into_the_residents_custody() {
    use graphshell_door::blob_door::BlobDoorClient;
    use knot_editor::{DoorEvidence, KnotContentRetentionPort};

    let temp = tempfile::tempdir().unwrap();
    let custody = ResidentBlobCustody::open(
        &temp.path().join("resident"),
        &ResidentContentSettings {
            gc_interval_seconds: 60,
            ..ResidentContentSettings::default()
        },
    )
    .await
    .unwrap();
    let door = BlobDoor::new(custody.clone());
    let mut catalog = ResidentEndpointCatalog::new();
    let route = door.register(&mut catalog).unwrap();
    let grants = AppRouteGrants::new(AllowedAppRoutes::none());
    grants.update(|routes| routes.serve(route));
    mere_resident::applications::install(
        &grants,
        mere_resident::applications::validated(owner_grant()).unwrap(),
    );
    let endpoint = door_endpoint("knot-retention");
    let keeper = Arc::new(Keeper::new(resident_host(None)));
    let serving = endpoint.clone();
    let server = tokio::spawn(async move {
        let _ = serve_app_broker(&serving, keeper, grants, 60_000, None, AppEndpointCatalog::new(catalog)).await;
    });
    wait_for(|| Path::new(&endpoint).exists(), "the door never bound").await;

    let declaration = knot_editor::declaration::app_declaration();
    let open = || {
        BlobDoorClient::open_declared_at(&endpoint, ostiary::app_admission::AppId::new(knot_editor::KNOT_APP_ID), declaration.clone())
    };
    let scope = BlobScope::new([0x42; 32]);
    let evidence = Arc::new(DoorEvidence::open(open().await.unwrap(), open().await.unwrap(), scope).await.unwrap());
    let port = KnotContentRetentionPort::open_door(Arc::clone(&evidence), 64).unwrap();
    assert!(port.blob_store().is_none(), "a door-backed port holds no store");

    let kept = artifact("https://example.test/retained", b"kept in the resident");
    let reference = port.retain_async(&kept).await.unwrap();
    assert_eq!(reference, reference_to(&kept));
    let hash = reference.blob_hash().unwrap();
    assert_eq!(
        custody.blobs().get_bytes(hash).await.unwrap().as_ref(),
        kept.bytes.as_slice(),
        "the bytes are in the resident's store"
    );
    assert!(
        custody.blobs().leased_hashes(scope).await.unwrap().contains(&hash),
        "under Knot's lease in the Knot scope"
    );
    let reader = [0x09; 32];
    assert!(evidence.replace_readers_for_test(&[reader]).await);
    assert!(custody.authorizer().allows(scope, &reader, hash));

    let too_big = artifact("https://example.test/big", &[0u8; 65]);
    assert!(port.retain_async(&too_big).await.unwrap_err().contains("limit"));

    drop(port);
    server.abort();
    let _ = server.await;
}
