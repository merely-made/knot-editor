//! Kept versions through the resident's own custody door, on a machine whose vault has no main key.
use super::*;
use crate::{
    Keys, SIGNING_SALT,
    exchange::tests::{Shared, keep, sync},
    fixture::plain,
};
use castellan::{
    authority::PersonaeHost,
    custody::{IdentityStorage, IdentityVault, Profile, SealedProfileStorage},
};
use castellan_client::custody_identity::CustodyIdentity;
use djinn::door::app_admission::{AllowedAppRoutes, AppRouteGrants};
use dramatis::view::VaultProtectionView;
use dramatis_resident::{custody_host::ResidentCustody, keeper::Keeper as Custodian};
use eidetic::{Hash, PayloadSealer as _};
use identity::{Ed25519Keypair, ProfileId};
use insigne::document::persona::PersonaDocument;
use knot_document::DocumentCheckpointHooks;
use mere_resident::{
    applications,
    door::app_broker::{AppEndpointCatalog, serve_app_broker},
    test_custody::{enroll_second, list_without, start_wallet},
};
use ostiary::app_admission::AppId;
use std::path::Path;

const PERSON: [u8; 32] = [0x6b; 32];
const PROFILE: &str = "kept-versions";

fn main_key() -> Ed25519Keypair {
    Ed25519Keypair::from_seed(PERSON)
}

fn custody(root: &Path, vault: &str, profile: Profile) -> Arc<dyn ResidentCustody> {
    let storage = SealedProfileStorage::open_with_key(root.join(vault), [0x64; 32]);
    storage.enroll_passphrase(b"kept versions fixture").unwrap();
    storage.save_profile(&profile).unwrap();
    Arc::new(PersonaeHost::new(
        IdentityVault::with_profile(storage, profile),
        Some(root.join("wallet")),
        VaultProtectionView::OsProtected,
    ))
}

fn holding_main(root: &Path) -> Arc<dyn ResidentCustody> {
    let host = custody(root, "main", Profile::new(ProfileId(PROFILE.into()), "Kept", main_key()));
    host.name_device(Some("fixture".into()));
    host
}

/// The same machine's custody after joining: its wallet, and a vault that only names the person.
fn joined(root: &Path) -> Arc<dyn ResidentCustody> {
    let person = Profile::elsewhere(ProfileId(PROFILE.into()), "Kept", main_key().public_key());
    let host = custody(root, "joined", person);
    host.name_device(Some("fixture".into()));
    host
}

/// Knot's own connection to a resident serving `host`, admitted as its declaration asks.
async fn connect(root: &Path, host: Arc<dyn ResidentCustody>) -> Arc<CustodyIdentity> {
    let custodian = Arc::new(Custodian::new(host));
    let person = PersonaId::for_master(&main_key().public_key().to_bytes());
    custodian
        .configure_payload_custody(ProfileId(PROFILE.into()), person, root.join("wallet"))
        .unwrap();
    let app = AppId::new(knot_editor::KNOT_APP_ID);
    let declaration = knot_editor::declaration::app_declaration();
    let grants = AppRouteGrants::new(AllowedAppRoutes::none());
    mere_resident::custody::grant(&grants).unwrap();
    applications::install(&grants, vec![applications::grant_for(&app, &declaration, None)]);
    let name = uuid::Uuid::new_v4();
    let endpoint = match cfg!(windows) {
        true => format!(r"\\.\pipe\knot-kept-{name}"),
        false => format!("/tmp/knot-kept-{name}.sock"),
    };
    let serving = endpoint.clone();
    tokio::spawn(async move {
        let catalog = AppEndpointCatalog::default();
        serve_app_broker(&serving, custodian, grants, 60_000, None, catalog).await
    });
    let mut refused = None;
    for _ in 0..200 {
        let (endpoint, declaration) = (endpoint.clone(), declaration.clone());
        let opened = tokio::task::spawn_blocking(move || {
            CustodyIdentity::connect_declared_at_timeout(
                &endpoint,
                knot_editor::KNOT_APP_ID,
                declaration,
                CONNECT,
            )
        });
        match opened.await.unwrap() {
            Ok(identity) => return Arc::new(identity),
            Err(error) => refused = Some(error),
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("custody never answered: {refused:?}");
}

/// Custody inside this process names no generation, which an installed one does, so this stands in.
struct Steady(Arc<CustodyIdentity>);
impl eidetic::PayloadSealer for Steady {
    fn seal(&self, h: &Hash, b: &[u8]) -> eidetic::Result<(Vec<u8>, eidetic::SealedBlobRef)> {
        self.0.seal(h, b)
    }
    fn unseal(&self, h: &Hash, m: &eidetic::SealedBlobRef, b: &[u8]) -> eidetic::Result<Vec<u8>> {
        self.0.unseal(h, m, b)
    }
}
impl BindingAuthority for Steady {
    fn custody_epoch(&self) -> Option<u64> {
        Some(1)
    }
    fn check_bound_status(&self) -> bool {
        true
    }
}

fn versions(dir: &Path, identity: &Arc<CustodyIdentity>) -> (Versions, Keys) {
    let bound = BoundSealer::bind(Arc::new(Steady(identity.clone())), Arc::new(AtomicU64::new(1))).unwrap();
    let principal = identity.principal().unwrap();
    let keys = Keys::new(dir, identity.clone(), bound, principal).unwrap();
    let versions = Versions::default();
    versions.0.lock().unwrap().keys = Some(keys.clone());
    versions.project(uuid::Uuid::new_v4(), &kernel::graph::Graph::new());
    (versions, keys)
}

fn list_at(host: &Arc<dyn ResidentCustody>, wallet: &Path) -> String {
    host.documents(wallet, None).unwrap().persona.unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn custody_without_the_main_key_keeps_versions_until_the_machine_is_removed() {
    let (home, away) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let wallets = [home.path().join("wallet"), away.path().join("wallet")];
    for wallet in &wallets {
        start_wallet(wallet, PERSON, "fixture").unwrap();
    }
    let main = holding_main(home.path());
    let enrolling = holding_main(away.path());
    let machines = [(&main, wallets[0].as_path()), (&enrolling, wallets[1].as_path())];
    enroll_second(&main_key(), machines, [0x5a; 32]).unwrap();
    drop(enrolling);
    let second = joined(away.path());
    let removed = second.documents(&wallets[1], None).unwrap().tag.unwrap();

    let here = connect(home.path(), main.clone()).await;
    let there = connect(away.path(), second.clone()).await;
    let handle = tokio::runtime::Handle::current();
    let run = move || {
        let _entered = handle.enter();
        assert!(there.sign_derived(SIGNING_SALT.as_bytes(), b"any").is_err());
        assert!(there.derived_public_key(SIGNING_SALT.as_bytes()).is_err());
        let (path, copy) = (home.path().join("note.md"), away.path().join("note.md"));
        std::fs::write(&path, b"one").unwrap();
        std::fs::write(&copy, b"two").unwrap();
        let (first, a) = versions(&home.path().join("data"), &here);
        let (kept_there, b) = versions(&away.path().join("data"), &there);
        let mut shared = Shared::default();
        let one = keep(&first, &a, &path, b"one");
        let two = keep(&kept_there, &b, &copy, b"two");
        sync(&a, &mut shared, 1, true);
        assert_eq!(sync(&b, &mut shared, 2, true).received, 1);
        assert_eq!(sync(&a, &mut shared, 1, true).received, 1);
        assert_eq!(a.open(two).unwrap().0, b"two");
        assert_eq!(b.open(one).unwrap().0, b"one");

        // Both computers held one list. The first hears of a newer one before the second does.
        let late = keep(&kept_there, &b, &copy, b"two, later");
        sync(&b, &mut shared, 2, true);
        let newer = list_without(&main_key(), &list_at(&main, &wallets[0]), &removed).unwrap();
        assert_eq!(PersonaDocument::parse_signed(&newer).unwrap().document().devices().len(), 1);
        main.take_persona_document(&wallets[0], &newer).unwrap();
        assert_eq!(sync(&a, &mut shared, 1, true).received, 0);
        assert!(a.open(late).is_err());
        assert_eq!(a.open(two).unwrap().0, b"two", "what it kept while listed stays");

        second.take_persona_document(&wallets[1], &newer).unwrap();
        let next = plain(&copy, b"three");
        let (id, _) = kept_there.prepare(&copy, next, crate::Trigger::Manual).unwrap();
        assert!(b.complete(id).is_err(), "it can't keep one once its own custody hears");
        drop((first, kept_there));
    };
    tokio::task::spawn_blocking(run).await.unwrap();
}
