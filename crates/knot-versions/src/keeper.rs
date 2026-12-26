//! Keeps versions connected to personal custody for an application without its own custody loop.
use crate::{
    SIGNING_LABEL, Versions,
    custody::*,
    err,
    machine::{MachineSignature, device_document},
    resident::App,
};
use castellan_client::custody::{DeviceEntry, PersonaDocuments};
use identity::{DeviceKeyProvider, IdentityProvider, PersonaId};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex, atomic::AtomicU64, mpsc},
    time::{Duration, Instant},
};

const CHECK: Duration = Duration::from_millis(250);
const RETRY: Duration = Duration::from_secs(5);
const CONNECT: Duration = Duration::from_secs(2);

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Keeping {
    /// Personal custody is locked, absent or not yet granted.
    #[default]
    Waiting,
    /// Versions can be kept. The number rises with each connection.
    Ready(u64),
    Failed(String),
}

/// Unlocks versions while custody is available, and locks them when it goes.
pub struct Keeper {
    stop: mpsc::Sender<()>,
    state: Arc<Mutex<Keeping>>,
}

impl Keeper {
    /// Connects to the resident custodian as `app`, keeping histories under `data`.
    pub fn start(
        versions: Versions,
        data: PathBuf,
        app: App,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> std::io::Result<Self> {
        let named = app.clone();
        Self::start_with(versions, data, Some(app), wake, move || {
            castellan_client::custody_identity::CustodyIdentity::connect_declared_timeout(
                &named.id,
                named.declaration.clone(),
                CONNECT,
            )
            .ok()
            .map(Arc::new)
        })
    }

    pub(crate) fn start_with<C: Root + BindingAuthority + 'static>(
        versions: Versions,
        data: PathBuf,
        app: Option<App>,
        wake: Arc<dyn Fn() + Send + Sync>,
        connect: impl Fn() -> Option<Arc<C>> + Send + 'static,
    ) -> std::io::Result<Self> {
        let (stop, stopping) = mpsc::channel();
        let state = Arc::new(Mutex::new(Keeping::Waiting));
        let shown = state.clone();
        std::thread::Builder::new()
            .name("document-versions".into())
            .spawn(move || {
                let show = |next: Keeping| {
                    if let Ok(mut current) = shown.lock()
                        && *current != next
                    {
                        *current = next;
                        drop(current);
                        wake();
                    }
                };
                let stopped = |wait| stopping.recv_timeout(wait) != Err(mpsc::RecvTimeoutError::Timeout);
                let host = Arc::new(AtomicU64::new(1));
                let session = uuid::Uuid::new_v4();
                let mut connection = 0;
                loop {
                    let bound = connect().and_then(|root| {
                        let principal = root.principal()?;
                        let bound = BoundSealer::bind(root.clone(), host.clone()).ok()?;
                        Some((root, principal, bound))
                    });
                    let Some((root, principal, bound)) = bound else {
                        show(Keeping::Waiting);
                        if stopped(RETRY) {
                            return;
                        }
                        continue;
                    };
                    if let Err(error) =
                        versions.unlock(&data, root, bound.clone(), principal, app.clone())
                    {
                        bound.retire();
                        show(Keeping::Failed(error));
                        if stopped(RETRY) {
                            return;
                        }
                        continue;
                    }
                    versions.project(session, &kernel::graph::Graph::new());
                    connection += 1;
                    show(Keeping::Ready(connection));
                    let mut periodic = Instant::now();
                    let ended = loop {
                        if stopped(CHECK) {
                            break true;
                        }
                        if !bound.check_status() {
                            break false;
                        }
                        let due = periodic.elapsed() >= RETRY && versions.periodic_waiting();
                        if due {
                            periodic = Instant::now();
                        }
                        if versions.take_news() || due {
                            wake();
                        }
                    };
                    bound.retire();
                    versions.lock();
                    if ended {
                        return;
                    }
                    show(Keeping::Waiting);
                }
            })?;
        Ok(Self { stop, state })
    }

    pub fn state(&self) -> Keeping {
        self.state.lock().map(|state| state.clone()).unwrap_or_default()
    }
}

impl Drop for Keeper {
    fn drop(&mut self) {
        let _ = self.stop.send(());
    }
}

impl Root for castellan_client::custody_identity::CustodyIdentity {
    fn principal(&self) -> Option<[u8; 32]> {
        self.profile()?;
        Some(self.persona_public_key().to_bytes())
    }

    fn sign_as_machine(&self, message: &[u8]) -> Result<MachineSignature, String> {
        let persona = PersonaId::for_master(&self.persona_public_key().to_bytes());
        let (uuid, name) = (*persona.as_uuid(), self.device_label());
        let keys = self.device_keys(name.clone());
        let label = SIGNING_LABEL.as_bytes();
        let signer = keys.author_public_key(persona, label).map_err(err)?.to_bytes();
        let find = |held: PersonaDocuments| {
            device_document(held.persona.as_deref()?, &held.devices, &signer)
        };
        let device = match find(self.documents(Some(uuid)).map_err(err)?) {
            Some(device) => device,
            None => {
                let entry = DeviceEntry {
                    label: SIGNING_LABEL.into(),
                    author: true,
                    carrier: false,
                    agree: false,
                    services: Vec::new(),
                };
                find(self.publish_device_entries(uuid, name, vec![entry]).map_err(err)?)
                    .ok_or("custody's documents do not list this machine's key for versions")?
            },
        };
        let signature = keys.author_sign(persona, label, message).map_err(err)?;
        Ok(MachineSignature {
            signer,
            signature: signature.to_bytes().to_vec(),
            device,
        })
    }

    fn persona_document(&self) -> Result<String, String> {
        let persona = PersonaId::for_master(&self.persona_public_key().to_bytes());
        self.documents(Some(*persona.as_uuid()))
            .map_err(err)?
            .persona
            .ok_or_else(|| "custody holds no list of this person's machines".into())
    }
}

impl BindingAuthority for castellan_client::custody_identity::CustodyIdentity {
    fn custody_epoch(&self) -> Option<u64> {
        self.custody_epoch()
    }

    /// Whether the resident still serves the same unlocked person this was opened for.
    fn check_bound_status(&self) -> bool {
        let Some(before) = self.custody_epoch() else {
            return false;
        };
        let Ok(status) = self.status_timeout(CONNECT) else {
            return false;
        };
        let opened = self.connected_status();
        status.lock == dramatis::view::VaultLockView::Unlocked
            && opened.custody_epoch.as_ref().is_some_and(|epoch| epoch.valid())
            && status.custody_epoch == opened.custody_epoch
            && self.profile().is_some()
            && status.profile.as_ref() == self.profile()
            && status.persona_public_key == Some(self.persona_public_key().to_bytes())
            && self.custody_epoch() == Some(before)
    }
}

#[cfg(test)]
mod custody_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::{Unlockable, plain};
    use knot_document::DocumentCheckpointHooks;

    fn until(mut ready: impl FnMut() -> bool) {
        let started = Instant::now();
        while !ready() {
            assert!(started.elapsed() < Duration::from_secs(30), "did not settle");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn versions_follow_custody_and_survive_a_relock() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("note.md");
        std::fs::write(&path, "one\n").unwrap();
        let person = Arc::new(Unlockable::new([14; 32]));
        let offered = person.clone();
        let versions = Versions::default();
        let (woke, wakes) = mpsc::channel();
        let woke = Mutex::new(woke);
        let keeper = Keeper::start_with(
            versions.clone(),
            dir.path().join("data"),
            None,
            Arc::new(move || {
                let _ = woke.lock().unwrap().send(());
            }),
            move || offered.unlocked().then(|| offered.clone()),
        )
        .unwrap();
        assert_eq!(keeper.state(), Keeping::Waiting);
        assert!(versions.keep(&path, plain(&path, b"one\n"), "manual").is_err());

        person.set(true);
        until(|| keeper.state() == Keeping::Ready(1));
        versions.keep(&path, plain(&path, b"one\n"), "manual").unwrap();
        until(|| versions.version_status(&path).as_deref() == Some("Version kept"));
        assert_eq!(versions.versions(&path).unwrap().len(), 1);
        assert!(wakes.try_iter().count() > 0, "the window hears about it");

        person.set(false);
        until(|| keeper.state() == Keeping::Waiting);
        assert!(versions.versions(&path).is_err(), "nothing is readable while locked");

        person.set(true);
        until(|| keeper.state() == Keeping::Ready(2));
        assert_eq!(versions.versions(&path).unwrap().len(), 1);
    }

    #[test]
    fn a_second_window_waits_for_the_store() {
        let dir = tempfile::tempdir().unwrap();
        let person = Arc::new(Unlockable::new([14; 32]));
        person.set(true);
        let open = |person: Arc<Unlockable>| {
            Keeper::start_with(
                Versions::default(),
                dir.path().to_owned(),
                None,
                Arc::new(|| {}),
                move || Some(person.clone()),
            )
            .unwrap()
        };
        let first = open(person.clone());
        until(|| first.state() == Keeping::Ready(1));
        let second = open(person);
        until(|| matches!(second.state(), Keeping::Failed(_)));
        drop(first);
        until(|| second.state() == Keeping::Ready(1));
    }
}
