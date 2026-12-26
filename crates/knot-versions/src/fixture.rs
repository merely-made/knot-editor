//! An unlocked person in memory, for tests of applications that keep versions.
use super::*;
use crate::{
    custody::BindingAuthority,
    machine::{MachineSignature, device_document},
};
use identity::{Ed25519Keypair, Ed25519PublicKey, IdentityError, IdentityProvider, InMemoryProvider};
use insigne::document::{Role, device::DeviceDocument, persona::PersonaDocument};
use std::{convert::Infallible, sync::atomic::AtomicU64};

const SIGNED_AT: &str = "2026-12-25T00:00:00Z";

/// One person's machines, and the main key that lists them.
pub(crate) struct Household {
    main: InMemoryProvider,
    listed: Mutex<BTreeSet<u8>>,
}

fn sign_with(key: Ed25519Keypair) -> impl FnOnce(&[u8; 64]) -> Result<[u8; 64], Infallible> {
    move |hash| Ok(key.sign(hash).to_bytes())
}
fn tag(machine: u8) -> String {
    char::from(b'a' + machine).to_string().repeat(16)
}
fn document_key(machine: u8) -> Ed25519Keypair {
    Ed25519Keypair::from_seed([machine; 32])
}
fn version_key(machine: u8) -> Ed25519Keypair {
    Ed25519Keypair::from_seed([machine | 0x80; 32])
}

impl Household {
    pub(crate) fn new(seed: [u8; 32], machines: impl IntoIterator<Item = u8>) -> Arc<Self> {
        Arc::new(Self {
            main: InMemoryProvider::from_seed(seed),
            listed: Mutex::new(machines.into_iter().collect()),
        })
    }
    #[cfg(test)]
    pub(crate) fn remove(&self, machine: u8) {
        self.listed.lock().unwrap().remove(&machine);
    }
    fn list(&self) -> PersonaDocument {
        let person = PersonaDocument::new(self.main.master_public_key().to_bytes());
        self.listed.lock().unwrap().iter().fold(person, |list, machine| {
            let key = document_key(*machine).public_key().to_bytes();
            list.with_device(&tag(*machine), key).unwrap()
        })
    }
    fn text(&self) -> String {
        let key = Ed25519Keypair::from_seed(self.main.master_keypair().to_seed());
        serde_json::Value::Object(self.list().sign(SIGNED_AT, sign_with(key)).unwrap()).to_string()
    }
}

/// The person at one machine. Only the main one holds the main key.
struct Person {
    home: Arc<Household>,
    machine: Option<u8>,
    main: bool,
}
impl Person {
    fn at_main(seed: [u8; 32]) -> Self {
        Self {
            home: Household::new(seed, [1]),
            machine: Some(1),
            main: true,
        }
    }
    fn main_key(&self) -> Result<&InMemoryProvider, IdentityError> {
        let refused = || IdentityError::DerivationFailed("no-master".into());
        self.main.then_some(&self.home.main).ok_or_else(refused)
    }
}
impl IdentityProvider for Person {
    fn master_public_key(&self) -> Ed25519PublicKey {
        self.home.main.master_public_key()
    }
    fn derive_keypair(&self, salt: &[u8]) -> Result<Ed25519Keypair, IdentityError> {
        self.main_key()?.derive_keypair(salt)
    }
    fn attest_derived_key(&self, salt: &[u8]) -> Result<insigne::DerivedKeyAttestation, IdentityError> {
        self.main_key()?.attest_derived_key(salt)
    }
    fn derive_secret(&self, salt: &[u8]) -> Result<zeroize::Zeroizing<[u8; 32]>, IdentityError> {
        self.main_key()?.derive_secret(salt)
    }
}
impl Root for Person {
    fn principal(&self) -> Option<[u8; 32]> {
        Some(self.master_public_key().to_bytes())
    }
    fn sign_as_machine(&self, message: &[u8]) -> Result<MachineSignature, String> {
        let machine = self.machine.ok_or("not granted: device label")?;
        let key = version_key(machine);
        let signer = key.public_key().to_bytes();
        let device = DeviceDocument::new(&self.home.list(), &tag(machine))
            .map_err(err)?
            .with_key(Role::Author, SIGNING_LABEL, signer)
            .map_err(err)?
            .sign(SIGNED_AT, sign_with(document_key(machine)))
            .map_err(err)?;
        let device = serde_json::Value::Object(device).to_string();
        Ok(MachineSignature {
            signer,
            signature: key.sign(message).to_bytes().to_vec(),
            device: device_document(&self.home.text(), &[device], &signer).ok_or("unlisted")?,
        })
    }
    fn persona_document(&self) -> Result<String, String> {
        Ok(self.home.text())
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
    connect_person(dir, Person::at_main(seed))
}

/// `machine` is `None` where custody has granted no machine key.
#[cfg(test)]
pub(crate) fn connect_at(
    dir: &Path,
    home: &Arc<Household>,
    machine: Option<u8>,
    main: bool,
) -> (Versions, Keys) {
    let home = home.clone();
    connect_person(dir, Person { home, machine, main })
}

fn connect_person(dir: &Path, person: Person) -> (Versions, Keys) {
    let root = Arc::new(person);
    let principal = root.master_public_key().to_bytes();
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
            person: Person::at_main(seed),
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
    fn sign_as_machine(&self, message: &[u8]) -> Result<MachineSignature, String> {
        self.person.sign_as_machine(message)
    }
    fn persona_document(&self) -> Result<String, String> {
        self.person.persona_document()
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
