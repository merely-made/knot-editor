//! An unlocked person in memory, for tests of applications that keep versions.
use super::*;
use crate::custody::BindingAuthority;
use identity::{Ed25519Keypair, Ed25519PublicKey, IdentityError, IdentityProvider, InMemoryProvider};
use std::sync::atomic::AtomicU64;

struct Person(InMemoryProvider);
impl IdentityProvider for Person {
    fn master_public_key(&self) -> Ed25519PublicKey {
        self.0.master_public_key()
    }
    fn derive_keypair(&self, salt: &[u8]) -> Result<Ed25519Keypair, IdentityError> {
        self.0.derive_keypair(salt)
    }
    fn attest_derived_key(&self, salt: &[u8]) -> Result<insigne::DerivedKeyAttestation, IdentityError> {
        self.0.attest_derived_key(salt)
    }
    fn derive_secret(&self, salt: &[u8]) -> Result<zeroize::Zeroizing<[u8; 32]>, IdentityError> {
        self.0.derive_secret(salt)
    }
}
impl Root for Person {
    fn principal(&self) -> Option<[u8; 32]> {
        Some(self.0.master_public_key().to_bytes())
    }
}

struct Epoch(sporran::WalletEpochSealer);
impl eidetic::PayloadSealer for Epoch {
    fn seal(&self, h: &Hash, b: &[u8]) -> eidetic::Result<(Vec<u8>, eidetic::SealedBlobRef)> {
        self.0.seal(h, b)
    }
    fn unseal(&self, h: &Hash, m: &eidetic::SealedBlobRef, b: &[u8]) -> eidetic::Result<Vec<u8>> {
        self.0.unseal(h, m, b)
    }
}
impl BindingAuthority for Epoch {
    fn custody_epoch(&self) -> Option<u64> {
        Some(1)
    }
    fn check_bound_status(&self) -> bool {
        true
    }
}
fn wallet() -> sporran::WalletEpochSealer {
    sporran::WalletEpochSealer::from_epoch(
        pandect::PersonaId(Uuid::from_u128(17)),
        sporran::KeyEpochId(Uuid::from_u128(18)),
        &[21; 32],
    )
}
pub fn connected_bridge(dir: &Path) -> Versions {
    connect(dir).0
}

pub(crate) fn connect(dir: &Path) -> (Versions, Keys) {
    connect_as(dir, [14; 32])
}

pub(crate) fn connect_as(dir: &Path, seed: [u8; 32]) -> (Versions, Keys) {
    let root = Arc::new(Person(InMemoryProvider::from_seed(seed)));
    let principal = root.0.master_public_key().to_bytes();
    let bound = BoundSealer::bind(Arc::new(Epoch(wallet())), Arc::new(AtomicU64::new(1))).unwrap();
    let keys = Keys::new(dir, root, bound, principal).unwrap();
    let bridge = Versions::default();
    bridge.0.lock().unwrap().keys = Some(keys.clone());
    bridge.project(Uuid::new_v4(), &kernel::graph::Graph::new());
    (bridge, keys)
}

pub(crate) fn plain(path: &Path, working: &[u8]) -> Snapshot {
    Snapshot {
        draft_facets: None,
        saved_facets: None,
        draft_facets_dirty: false,
        address: url::Url::from_file_path(path).unwrap().to_string(),
        format: knot_document::DocumentFormat::Markdown,
        working: working.to_vec(),
        baseline: Base::SameAsWorking,
        effects: Default::default(),
    }
}

/// A person whose custody a test locks and unlocks.
#[cfg(test)]
pub(crate) struct Unlockable {
    person: Person,
    wallet: Epoch,
    open: std::sync::atomic::AtomicBool,
}
#[cfg(test)]
impl Unlockable {
    pub(crate) fn new(seed: [u8; 32]) -> Self {
        Self {
            person: Person(InMemoryProvider::from_seed(seed)),
            wallet: Epoch(wallet()),
            open: false.into(),
        }
    }
    pub(crate) fn unlocked(&self) -> bool {
        self.open.load(std::sync::atomic::Ordering::SeqCst)
    }
    pub(crate) fn set(&self, open: bool) {
        self.open.store(open, std::sync::atomic::Ordering::SeqCst);
    }
}
#[cfg(test)]
impl IdentityProvider for Unlockable {
    fn master_public_key(&self) -> Ed25519PublicKey {
        self.person.master_public_key()
    }
    fn derive_keypair(&self, salt: &[u8]) -> Result<Ed25519Keypair, IdentityError> {
        self.person.derive_keypair(salt)
    }
    fn attest_derived_key(&self, salt: &[u8]) -> Result<insigne::DerivedKeyAttestation, IdentityError> {
        self.person.attest_derived_key(salt)
    }
    fn derive_secret(&self, salt: &[u8]) -> Result<zeroize::Zeroizing<[u8; 32]>, IdentityError> {
        self.person.derive_secret(salt)
    }
}
#[cfg(test)]
impl Root for Unlockable {
    fn principal(&self) -> Option<[u8; 32]> {
        self.unlocked().then(|| self.person.principal()).flatten()
    }
}
#[cfg(test)]
impl eidetic::PayloadSealer for Unlockable {
    fn seal(&self, h: &Hash, b: &[u8]) -> eidetic::Result<(Vec<u8>, eidetic::SealedBlobRef)> {
        self.wallet.seal(h, b)
    }
    fn unseal(&self, h: &Hash, m: &eidetic::SealedBlobRef, b: &[u8]) -> eidetic::Result<Vec<u8>> {
        self.wallet.unseal(h, m, b)
    }
}
#[cfg(test)]
impl BindingAuthority for Unlockable {
    fn custody_epoch(&self) -> Option<u64> {
        self.unlocked().then_some(1)
    }
    fn check_bound_status(&self) -> bool {
        self.unlocked()
    }
}

/// Draft facets naming `path`'s document, as its editor would hand them to Save.
pub fn note_facets(versions: &Versions, path: &Path, note: Option<&serde_json::Value>) -> Vec<u8> {
    let keys = versions.0.lock().unwrap().keys.clone().unwrap();
    let document = keys.journal().unwrap().lookup(path).unwrap().unwrap();
    let facets: BTreeMap<_, _> = note
        .map(|note| {
            let part = pandect::document::Part {
                schema: schema(note::SCHEMA),
                bytes: serde_json::to_vec(note).unwrap(),
            };
            (note::FACET, part)
        })
        .into_iter()
        .collect();
    serde_json::to_vec(&(1u8, document, facets)).unwrap()
}
