//! Kept versions of Djot and Markdown documents, for any application that hosts Knot.
use custody::{BoundSealer, Root};
use eidetic::{Hash, PrivacyClass, Store, custody::CustodyScope};
use graphshell_host::document_checkpoint::{Revision, Showing};
use knot_document::{
    DocumentCheckpointHooks, KnotDocumentCheckpointBaselineV1 as Base,
    KnotDocumentCheckpointSourceV1 as Snapshot,
};
use mere::{
    checkpoint::{Scope, Selection, Syntax},
    dataset::{IndexedDataset, View},
};
use muniment::DirectoryBackend;
use pandect::document::{
    Baseline, Binding, Source, Trigger, Triggers,
    owner::{Admission, Owner, Request, Retained, State},
    profile::schema,
};
use pollster::block_on;
use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use uuid::Uuid;
#[cfg(feature = "citations")]
mod citations;
mod comparison;
pub mod custody;
mod disclosure;
mod draft;
mod effects;
mod exchange;
#[cfg(any(test, feature = "fixture"))]
pub mod fixture;
pub mod keeper;
pub mod note;
pub mod resident;
pub mod vault;
mod journal;
mod projection;
pub mod relations;
pub mod signatures;
pub mod paired;
#[cfg(test)]
mod recovery_tests;
#[cfg(test)]
mod outcome_tests;
use journal::Keys;
use projection::Projection;
pub use effects::Offered;
pub use journal::continuity::Candidate;

/// The derived key that signs retention. Applications declare it to custody.
/// The name is recorded in every history, so it keeps its first application's prefix.
pub const SIGNING_SALT: &str = "turnstone.document-retention.v1";
const LOCKED: &str = "Personal custody is locked";
const PARTIAL: &str = "Saved, version not kept";

#[derive(Default)]
struct Inner {
    keys: Option<Keys>,
    graph: Option<Projection>,
    pending: BTreeMap<Uuid, (PathBuf, Trigger)>,
    reservation_errors: BTreeMap<Uuid, String>,
    last_capture: BTreeMap<PathBuf, std::time::Instant>,
    latest: BTreeMap<PathBuf, Uuid>,
    status: BTreeMap<PathBuf, String>,
    triggers: Triggers,
    accepted_facets: BTreeSet<Uuid>,
    extra: BTreeMap<PathBuf, BTreeSet<String>>,
    reproject: bool,
    nudge: Option<std::sync::mpsc::Sender<()>>,
    news: bool,
    exchange: Option<exchange::Exchange>,
}

#[derive(Clone, Default)]
pub struct Versions(
    Arc<Mutex<Inner>>,
    Option<Uuid>,
    Arc<Mutex<Option<PathBuf>>>,
);
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
impl Versions {
    pub fn at_showing(&self, node: Uuid) -> Option<Self> {
        (self.1 != Some(node)).then(|| {
            let mut bridge = self.clone();
            bridge.1 = Some(node);
            bridge
        })
    }
    pub fn configure(&self, triggers: Triggers) {
        if let Ok(mut state) = self.0.lock() {
            state.triggers = triggers;
        }
    }
    /// Where the clips a document may cite are held.
    pub fn set_evidence_root(&self, path: Option<PathBuf>) {
        if let Ok(mut root) = self.2.lock() {
            *root = path
        }
    }
    pub fn lock(&self) {
        if let Ok(mut inner) = self.0.lock() {
            *inner = Inner {
                triggers: inner.triggers.clone(),
                ..Default::default()
            };
        }
    }
    /// `devices` names this application to the resident that reaches paired devices.
    pub fn unlock(
        &self,
        data: &Path,
        root: Arc<dyn Root>,
        bound: Arc<BoundSealer>,
        principal: [u8; 32],
        devices: Option<resident::App>,
    ) -> Result<(), String> {
        let keys = Keys::new(data, root, bound, principal)?;
        keys.recover_owned()?;
        let outstanding = keys.outstanding()?;
        let mut state = self.0.lock().map_err(err)?;
        *state = Inner {
            triggers: keys.settings.triggers.clone(),
            keys: Some(keys.clone()),
            ..Default::default()
        };
        drop(state);
        self.schedule(keys.clone(), None, outstanding);
        if let Some(app) = devices {
            self.follow_devices(keys, app);
        }
        Ok(())
    }

    pub fn project(&self, session: Uuid, graph: &kernel::graph::Graph) {
        let Ok(mut state) = self.0.lock() else { return };
        if state.keys.is_none() {
            return;
        }
        let note = periplus::FacetId::new(crate::note::FACET);
        let profiles: BTreeMap<_, _> = graph
            .facets()
            .iter()
            .filter_map(|(node, _)| {
                graph
                    .facets()
                    .get(node, &note)
                    .map(|value| (*node, value.clone()))
            })
            .collect();
        if state.graph.as_ref().is_some_and(|g| {
            g.session == session && g.index.is_current(graph) && g.profiles == profiles
        }) {
            return;
        }
        use mere::RdfSource;
        let mut showings = BTreeMap::<_, Vec<_>>::new();
        for (key, node) in graph.nodes() {
            let resource = graph
                .shown_resource_id(key)
                .and_then(|id| graph.resource_graph().resource(id))
                .map(|r| r.canonical_iri().to_owned());
            showings
                .entry(node.primary_address().as_url_str().to_owned())
                .or_default()
                .push((node.id, resource));
        }
        state.reproject = true;
        let inherited = state
            .graph
            .take()
            .map(|old| old.inherited)
            .unwrap_or_default();
        state.graph = Some(Projection {
            profiles,
            inherited,
            showings,
            session,
            revision: Default::default(),
            index: IndexedDataset::for_graph(graph),
            author: graph.write_author().asserter_iri(),
        });
    }

    /// Whether a version settled since the last call.
    pub fn take_news(&self) -> bool {
        self.0.lock().is_ok_and(|mut state| std::mem::take(&mut state.news))
    }

    fn periodic_waiting(&self) -> bool {
        let paths: Vec<PathBuf> = match self.0.lock() {
            Ok(state) => state.last_capture.keys().cloned().collect(),
            Err(_) => return false,
        };
        paths.iter().any(|path| self.periodic_due(path))
    }

    fn schedule(&self, keys: Keys, request: Option<(Uuid, PathBuf)>, outstanding: Vec<Uuid>) {
        let bridge = self.clone();
        let on_failure = request.clone();
        let result = std::thread::Builder::new()
            .name("document-retention".into())
            .spawn(move || {
                let jobs = if let Some(job) = request {
                    vec![job]
                } else {
                    match keys.recover(outstanding, None) {
                        Ok(jobs) => jobs,
                        Err(e) => {
                            tracing::warn!(%e,"could not resume document history");
                            return;
                        },
                    }
                };
                for (id, path) in jobs {
                    let outcome = keys.complete(id);
                    if let Ok(mut state) = bridge.0.lock()
                        && state.keys.as_ref().is_some_and(|k| k.same_session(&keys))
                        && let Some((requested, trigger)) = state.pending.remove(&id)
                        && requested == path
                    {
                        if state.latest.get(&path) != Some(&id) {
                            continue;
                        }
                        let label = match outcome {
                            Ok(_) => "Version kept".to_string(),
                            Err(e) if trigger == Trigger::Save => format!(
                                "{PARTIAL}: {e}. Unlock again to retry the retained capture."
                            ),
                            Err(e) => format!(
                                "Version not kept: {e}. Unlock again to retry the retained capture."
                            ),
                        };
                        state.status.insert(path, label);
                        state.news = true;
                    }
                }
                bridge.nudge();
            });
        if let Err(e) = result
            && let Some((_, path)) = on_failure
            && let Ok(mut state) = self.0.lock()
        {
            state
                .status
                .insert(path, format!("Keeping paused: {e}. Will retry on unlock."));
        }
    }

    fn prepare(
        &self,
        path: &Path,
        source: Snapshot,
        reason: Trigger,
    ) -> Result<(Uuid, Keys), String> {
        let mut state = self.0.lock().map_err(err)?;
        let keys = state.keys.clone().ok_or(LOCKED)?;
        let graph = state.graph.as_ref().ok_or("Document graph unavailable")?;
        let mut journal = keys.journal()?;
        let existing = journal.lookup(path)?;
        let document = existing.unwrap_or_else(Uuid::new_v4);
        let (generation, mut parents) = journal.next(document)?;
        if generation == 1
            && let Some(origin) = journal.origin(path)?
        {
            parents = origin.heads;
        }
        let mut extra = (reason == Trigger::Manual)
            .then(|| state.extra.get(path).cloned())
            .flatten()
            .unwrap_or_default();
        extra.extend(source.effects.lexical.keys().cloned());
        let ((mut capture, expected, result), outputs) =
            self.observe(graph, &journal, document, generation, source, Some(&extra))?;
        effects::attach(&mut capture, &keys.settings.evidence, outputs, &extra)?;
        let id = Uuid::new_v4();
        let req = Request {
            id,
            author: keys.author(),
            authority: "turnstone.personal".into(),
            claimant: keys.scope(),
            parents,
            at_ms: now(),
            trigger: reason,
            label: String::new(),
        };
        let write = (reason == Trigger::Save).then_some((expected, result));
        journal.prepare(path, req, &capture, write)?;
        if reason == Trigger::Save
            && keys.settings.quota_bytes.is_some()
            && let Err(message) = journal.reserve_save(document, id)
        {
            state.reservation_errors.insert(id, message);
        }
        if reason == Trigger::Manual {
            state.extra.remove(path);
        }
        state.pending.insert(id, (path.to_owned(), reason));
        state
            .last_capture
            .insert(path.to_owned(), std::time::Instant::now());
        state.latest.insert(path.to_owned(), id);
        state.status.remove(path);
        drop(journal);
        Ok((id, keys))
    }
}

impl DocumentCheckpointHooks for Versions {
    fn preview_export(&self, id: &str, kind: &str) -> Result<(String, String), String> {
        self.preview_disclosure(id, kind)
    }
    fn export_version(
        &self,
        id: &str,
        destination: &Path,
        kind: &str,
        guard: &str,
    ) -> Result<String, String> {
        self.disclose_to(id, destination, kind, guard)
    }
    fn compare_version(&self, id: &str, path: &Path, source: Snapshot) -> Result<String, String> {
        self.review_version(id, path, source).map(|r| r.0)
    }
    fn review_version(
        &self,
        id: &str,
        path: &Path,
        source: Snapshot,
    ) -> Result<(String, Option<String>), String> {
        self.review(id, path, source)
    }
    fn restore_version(
        &self,
        id: &str,
        path: &Path,
        source: Snapshot,
        guard: &str,
    ) -> Result<(String, Option<Vec<u8>>), String> {
        self.restore(id, path, source, guard)
    }
    fn history_available(&self) -> bool {
        self.0
            .lock()
            .is_ok_and(|state| state.keys.as_ref().is_some_and(Keys::live))
    }
    fn history_generation(&self) -> u64 {
        self.0
            .lock()
            .ok()
            .and_then(|state| state.keys.as_ref()?.bound.epoch())
            .unwrap_or(0)
    }
    fn saved_copy(
        &self,
        original: &Path,
        destination: &Path,
        source: Snapshot,
    ) -> Result<String, String> {
        let keys = self.0.lock().map_err(err)?.keys.clone().ok_or(LOCKED)?;
        keys.journal()?.saved_copy(original, destination, source)?;
        Ok("Saved as a new document".into())
    }
    fn periodic_due(&self, path: &Path) -> bool {
        let Ok(state) = self.0.try_lock() else {
            return false;
        };
        state.last_capture.get(path).is_some_and(|instant| {
            state.triggers.due(
                Trigger::Periodic,
                true,
                instant.elapsed().as_millis() as u64,
            ) && state.keys.as_ref().is_some_and(Keys::live)
                && !state.pending.values().any(|(p, _)| p == path)
        })
    }
    fn accepted_edit(&self, path: &Path) -> Result<(), String> {
        let keys = self.0.lock().map_err(err)?.keys.clone().ok_or(LOCKED)?;
        keys.journal()?.bind_edit(path)?;
        self.0
            .lock()
            .map_err(err)?
            .last_capture
            .entry(path.to_owned())
            .or_insert_with(std::time::Instant::now);
        Ok(())
    }
    fn initial_draft_facets(&self, path: &Path) -> Result<Option<Vec<u8>>, String> {
        self.initial_facets(path)
    }
    fn saved_draft_facets(&self, ticket: &str) -> Option<bool> {
        let Some((id, _)) = ticket.split_once('@') else {
            return Some(false);
        };
        Some(
            Uuid::parse_str(id)
                .is_ok_and(|id| self.0.lock().is_ok_and(|s| s.accepted_facets.contains(&id))),
        )
    }
    fn prepare_save(&self, path: &Path, source: Snapshot) -> Result<String, String> {
        self.prepare_both(path, source)
    }
    fn finish_save(&self, ticket: &str, written: bool) -> Result<String, String> {
        self.finish_both(ticket, written)
    }
    fn keep(&self, path: &Path, source: Snapshot, reason: &str) -> Result<String, String> {
        let trigger = match reason {
            "pre-macro" => Trigger::BeforeMacro,
            "pre-destructive" => Trigger::BeforeDestructiveBatch,
            "dirty-close" => Trigger::DirtyClose,
            "periodic" => Trigger::Periodic,
            _ => Trigger::Manual,
        };
        let state = self.0.lock().map_err(err)?;
        let elapsed = state
            .last_capture
            .get(path)
            .map_or(0, |last| last.elapsed().as_millis() as u64);
        if !state.triggers.due(
            trigger,
            source.draft_facets_dirty || !matches!(source.baseline, Base::SameAsWorking),
            elapsed,
        ) {
            return Ok("Automatic capture disabled".into());
        }
        drop(state);
        let (id, keys) = self.prepare(path, source, trigger)?;
        self.schedule(keys, Some((id, path.to_owned())), Vec::new());
        Ok("Keeping version".into())
    }
    fn histories_to_continue(
        &self,
        path: &Path,
    ) -> Result<Vec<knot_document::EarlierHistory>, String> {
        Ok(self
            .earlier_histories(path)?
            .into_iter()
            .map(|(candidate, _)| knot_document::EarlierHistory {
                label: candidate.label(),
                guard: candidate.guard,
            })
            .collect())
    }
    fn choose_history(&self, path: &Path, guard: Option<&str>) -> Result<(), String> {
        let offered = self.earlier_histories(path)?;
        let choice = guard
            .map(|guard| {
                offered
                    .iter()
                    .map(|(candidate, _)| candidate)
                    .find(|candidate| candidate.guard == guard)
                    .ok_or("The file or its history changed. Open Version history again.")
            })
            .transpose()?;
        self.settle_history(path, choice)
    }
    fn can_release_versions(&self) -> bool {
        true
    }
    fn release_version(&self, id: &str) -> Result<(), String> {
        let keys = self.0.lock().map_err(err)?.keys.clone().ok_or(LOCKED)?;
        keys.journal()?.release(Uuid::parse_str(id).map_err(err)?)?;
        self.nudge();
        Ok(())
    }
    fn version_status(&self, path: &Path) -> Option<String> {
        self.0.lock().ok()?.status.get(path).cloned()
    }
    fn versions(&self, path: &Path) -> Result<Vec<(String, String)>, String> {
        let keys = self.0.lock().map_err(err)?.keys.clone().ok_or(LOCKED)?;
        keys.journal()?.versions(path)
    }
    fn open_version(&self, id: &str) -> Result<(Vec<u8>, String), String> {
        let keys = self.0.lock().map_err(err)?.keys.clone().ok_or(LOCKED)?;
        keys.open(Uuid::parse_str(id).map_err(err)?)
    }
}

impl Versions {
    pub fn earlier_histories(
        &self,
        path: &Path,
    ) -> Result<Vec<(Candidate, Vec<(String, String)>)>, String> {
        let keys = self.0.lock().map_err(err)?.keys.clone().ok_or(LOCKED)?;
        let journal = keys.journal()?;
        journal
            .continuity(path)?
            .into_iter()
            .map(|c| {
                let versions = journal.versions_of(c.document)?;
                Ok((c, versions))
            })
            .collect()
    }

    pub fn settle_history(
        &self,
        path: &Path,
        choice: Option<&Candidate>,
    ) -> Result<(), String> {
        let keys = self.0.lock().map_err(err)?.keys.clone().ok_or(LOCKED)?;
        keys.journal()?.settle(path, choice)?;
        Ok(())
    }

    fn finish_history(&self, ticket: &str, written: bool) -> Result<String, String> {
        if ticket == "disabled" || ticket == "locked" {
            return Ok(if !written {
                "Save failed".into()
            } else if ticket == "locked" {
                format!("{PARTIAL}: {LOCKED}")
            } else {
                "Saved".into()
            });
        }
        if let Some(reason) = ticket.strip_prefix("failed:") {
            return Ok(if written {
                format!("{PARTIAL}: {reason}")
            } else {
                "Save failed".into()
            });
        }
        let id = Uuid::parse_str(ticket).map_err(err)?;
        let (keys, path) = {
            let state = self.0.lock().map_err(err)?;
            let (Some(keys), Some((path, Trigger::Save))) = (&state.keys, state.pending.get(&id))
            else {
                return Ok(if written {
                    format!("{PARTIAL}: original session unavailable")
                } else {
                    "Save failed".into()
                });
            };
            (keys.clone(), path.clone())
        };
        keys.written(id, written, &path).map_err(|e| {
            if written {
                format!("{PARTIAL}: {e}")
            } else {
                format!("Save failed: {e}")
            }
        })?;
        if !written {
            let mut state = self.0.lock().map_err(err)?;
            state.pending.remove(&id);
            state.reservation_errors.remove(&id);
            return Ok("Save failed".into());
        }
        let mut state = self.0.lock().map_err(err)?;
        if let Some(reason) = state.reservation_errors.remove(&id) {
            state.pending.remove(&id);
            return Ok(format!(
                "{PARTIAL}: {reason}. Free space and unlock again to retry this capture."
            ));
        }
        drop(state);
        self.schedule(keys, Some((id, path.to_owned())), Vec::new());
        Ok("Saved, keeping version".into())
    }
}
