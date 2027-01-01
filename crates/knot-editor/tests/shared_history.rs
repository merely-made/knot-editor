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
    let catalog = AppEndpointCatalog::new(ResidentEndpointCatalog::new());
    let route = |name| ResidentEndpointRoute::new(name, Duration::from_millis(50)).unwrap();
    let grants = AppRouteGrants::new(AllowedAppRoutes::new([
        (AppId::new(KNOT_APP_ID), route("mere/notes")),
        (AppId::new(KNOT_APP_ID), route(RESERVOIR_ROUTE)),
    ]));
    let kept = notes_door::keep_notes(root, persona, &catalog, &grants).await;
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
            return endpoint;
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
