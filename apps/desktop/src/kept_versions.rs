//! Connects open documents to their kept versions while personal custody is available.
use std::sync::Arc;

use crate::documents::DocKey;
use crate::workspace::DesktopState;
use knot_document::{DocumentCheckpointHooks, KnotDocumentSurfaceState};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Availability {
    #[default]
    Waiting,
    Ready(u64),
    Failed(String),
}

/// Opens kept versions once the window can be woken.
pub type Open = Box<dyn FnOnce(cambium_genet_winit_host::HostWake) -> Result<KeptVersions, String>>;

/// A source of kept versions, and how to ask whether it is open.
pub struct KeptVersions {
    hooks: Arc<dyn DocumentCheckpointHooks>,
    ask: Box<dyn Fn() -> Availability>,
    seen: Availability,
    opened: bool,
}

impl KeptVersions {
    pub fn new(
        hooks: Arc<dyn DocumentCheckpointHooks>,
        ask: impl Fn() -> Availability + 'static,
    ) -> Self {
        Self {
            hooks,
            ask: Box::new(ask),
            seen: Availability::Waiting,
            opened: false,
        }
    }

    /// Keeps histories under `root` for the person the resident custodian has unlocked.
    #[cfg(feature = "mere-retention")]
    pub fn resident(
        root: std::path::PathBuf,
        wake: cambium_genet_winit_host::HostWake,
    ) -> Result<Self, String> {
        use knot_versions::{Versions, keeper::{Keeper, Keeping}, resident::App};
        let versions = Versions::default();
        let app = App {
            id: knot_editor::KNOT_APP_ID.into(),
            declaration: knot_editor::declaration::app_declaration(),
        };
        let keeper = Keeper::start(versions.clone(), root, app, Arc::new(move || wake.wake()))
            .map_err(|error| error.to_string())?;
        Ok(Self::new(Arc::new(versions), move || match keeper.state() {
            Keeping::Waiting => Availability::Waiting,
            Keeping::Ready(connection) => Availability::Ready(connection),
            Keeping::Failed(error) => Availability::Failed(error),
        }))
    }

    pub(crate) fn admit(&self, document: &mut KnotDocumentSurfaceState) {
        if self.opened {
            document.attach_checkpoint_hooks(self.hooks.clone());
        }
    }
}

impl DesktopState {
    pub fn set_kept_versions(&mut self, kept: Option<KeptVersions>) {
        self.kept_versions = kept;
        self.poll_kept_versions();
    }

    pub(crate) fn kept_versions_due(&self) -> bool {
        self.kept_versions.as_ref().is_some_and(|kept| {
            (kept.ask)() != kept.seen
                || self.docs.docs().any(|(_, entry)| entry.document.checkpoint_poll_due())
        })
    }

    pub(crate) fn poll_kept_versions(&mut self) {
        let Some(kept) = &mut self.kept_versions else {
            return;
        };
        let now = (kept.ask)();
        let changed = now != kept.seen;
        kept.seen = now.clone();
        match now {
            Availability::Ready(_) if changed => {
                kept.opened = true;
                for (_, entry) in self.docs.docs_mut() {
                    kept.admit(&mut entry.document);
                }
            },
            Availability::Failed(error) if changed => {
                self.message = Some(format!("Version history could not open: {error}"));
            },
            _ => {},
        }
        for (_, entry) in self.docs.docs_mut() {
            entry.document.poll_checkpoints();
        }
    }

    pub(crate) fn keep_unavailable(&self, key: Option<DocKey>) -> Option<&'static str> {
        let Some(document) = key.and_then(|key| self.docs.doc(key)).map(|entry| &entry.document)
        else {
            return Some("No document is open.");
        };
        match self.kept_versions.as_ref().map(|kept| &kept.seen) {
            None => return Some("This window does not keep versions."),
            Some(Availability::Waiting) => {
                return Some("Your profile is locked, or Knot is waiting for your permission.");
            },
            Some(Availability::Failed(_)) => return Some("Version history could not open."),
            Some(Availability::Ready(_)) => {},
        }
        document
            .session()
            .source_path()
            .is_none()
            .then_some("Save As first to choose a file.")
    }

    pub(crate) fn keep_version(
        &mut self,
        key: DocKey,
        effects: knot_document::KnotCheckpointEffectsV1,
    ) -> Result<String, String> {
        if let Some(reason) = self.keep_unavailable(Some(key)) {
            return Err(reason.into());
        }
        self.surface_mut_for(key).keep_version_with("manual", effects)
    }
}

#[cfg(test)]
mod tests;
