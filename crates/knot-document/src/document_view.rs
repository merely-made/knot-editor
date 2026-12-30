use crate::{
    DocumentCheckpointHooks, DocumentFormat, KnotDocumentIntentErrorV1, KnotDocumentIntentV1,
    KnotDocumentSaveFailureV1, KnotDocumentSession, KnotDocumentSnapshotV1,
    KnotDocumentSourceKindV1, KnotDocumentWritePostureV1,
};
use cambium::{
    AnyView, DomHandle, GenetAppRunner, GenetCtx, GenetElement, RunnerSurfaceSession, StyleRange,
    TextInput, button, div, el, lens, map_message_result, span, textarea_typed,
};
#[cfg(feature = "highlight")]
use cambium::{Highlight, highlighted_textarea};
use std::{path::PathBuf, sync::Arc};
use surface_api::{
    ProviderId, SourceKindId, SurfaceAvailability, SurfaceDescriptor, SurfaceId, SurfaceSourceShape,
};

pub const KNOT_DOCUMENT_CSS: &str = r#"
.knot-document { display: flex; flex-direction: column; gap: 8px; }
.knot-document-status { display: flex; flex-wrap: wrap; gap: 8px; align-items: center; }
.knot-document-status-item { white-space: nowrap; }
.knot-document-save { margin-left: auto; }
.knot-document-body { min-height: 240px; white-space: pre-wrap; }
.knot-document-read-only { cursor: default; user-select: text; }
.knot-document .syntax-keyword { color: var(--tabard-syntax-keyword, currentColor); font-weight: 600; }
.knot-document .syntax-string { color: var(--tabard-syntax-string, currentColor); }
.knot-document .syntax-number { color: var(--tabard-syntax-number, currentColor); }
.knot-document .syntax-comment { color: var(--tabard-syntax-comment, currentColor); font-style: italic; }
"#;

pub struct KnotDocumentSurfaceState {
    pub(crate) changes: Vec<crate::CommittedEdit>,
    pub(crate) passage_writer: Option<crate::source_edit::PassageWriter>,
    session: KnotDocumentSession,
    pub(crate) checkpoints: Option<Arc<dyn DocumentCheckpointHooks>>,
    pub(crate) checkpoint_status: Option<String>,
    pub(crate) history: crate::document_checkpoint_history::CheckpointHistory,
    pub(crate) copy_path: Option<TextInput>,
    pending_facets: Vec<PendingFacetSave>,
}

struct PendingFacetSave {
    ticket: String,
    facets: Option<Vec<u8>>,
    instance: u64,
    path: PathBuf,
}

impl PendingFacetSave {
    fn belongs_to(&self, session: &KnotDocumentSession) -> bool {
        self.instance == session.source_version.instance()
            && Some(self.path.as_path()) == session.source_path()
    }
}

impl KnotDocumentSurfaceState {
    pub fn new(session: KnotDocumentSession) -> Self {
        Self {
            session,
            checkpoints: None,
            changes: Vec::new(),
            passage_writer: None,
            checkpoint_status: None,
            history: Default::default(),
            copy_path: None,
            pending_facets: Vec::new(),
        }
    }
    pub fn with_checkpoint_hooks(mut self, hooks: Arc<dyn DocumentCheckpointHooks>) -> Self {
        self.attach_checkpoint_hooks(hooks);
        self
    }

    /// Connects version history, or connects it again after custody returned.
    pub fn attach_checkpoint_hooks(&mut self, hooks: Arc<dyn DocumentCheckpointHooks>) {
        self.checkpoints = Some(hooks);
        self.checkpoint_status = None;
        if !self.session.recovery_observation().3 {
            self.load_saved_facets();
        }
    }

    pub fn has_checkpoint_hooks(&self) -> bool {
        self.checkpoints.is_some()
    }

    fn load_saved_facets(&mut self) {
        let Some((hooks, path)) = self.checkpoints.as_ref().zip(self.session.source_path()) else {
            return;
        };
        let facets = hooks.initial_draft_facets(path);
        if let Err(error) = facets.and_then(|facets| self.session.initialize_saved_facets(facets)) {
            self.checkpoint_status = Some(error);
        }
    }
    pub fn session(&self) -> &KnotDocumentSession {
        &self.session
    }
    pub fn session_mut(&mut self) -> &mut KnotDocumentSession {
        &mut self.session
    }
    fn input_mut_for_editable_view(&mut self) -> &mut TextInput {
        self.session.input_mut_for_editable_view()
    }
    pub fn snapshot(&self) -> KnotDocumentSnapshotV1 {
        self.session.snapshot()
    }
    pub fn apply(
        &mut self,
        intent: KnotDocumentIntentV1,
    ) -> Result<KnotDocumentSnapshotV1, KnotDocumentIntentErrorV1> {
        self.poll_saved_draft_facets();
        if matches!(intent, KnotDocumentIntentV1::Reload) && self.session.recovery_observation().3 {
            let _ = self.keep_version("pre-destructive");
        }
        let edit = matches!(intent, KnotDocumentIntentV1::Edit(_));
        let observed = match &intent {
            KnotDocumentIntentV1::Edit(command) => Some((self.capture_edit(), command.clone())),
            _ => None,
        };
        let reload = matches!(intent, KnotDocumentIntentV1::Reload);
        let navigation = matches!(
            intent,
            KnotDocumentIntentV1::Reload | KnotDocumentIntentV1::SaveAs(_)
        );
        let before = self.session.source_version;
        let mut ticket = None;
        if matches!(intent, KnotDocumentIntentV1::Save)
            && self.session.snapshot().write_posture == KnotDocumentWritePostureV1::FileTarget
            && let (Some(path), Some(hooks)) = (self.session.source_path(), &self.checkpoints)
        {
            let submitted = self.session.checkpoint_source();
            let facets = (self.session.draft_facets_dirty() || !self.pending_facets.is_empty())
                .then(|| (path.to_owned(), submitted.draft_facets.clone()));
            match hooks.prepare_save(path, submitted) {
                Ok(request) => ticket = Some((request, facets)),
                Err(message) => {
                    self.checkpoint_status = Some(message.clone());
                    return Err(KnotDocumentIntentErrorV1::SaveFailed(
                        KnotDocumentSaveFailureV1 { message },
                    ));
                },
            }
        }
        let result = self.session.apply(intent);
        if let (Some((ticket, facets)), Some(hooks)) = (ticket, &self.checkpoints) {
            let finished = hooks.finish_save(&ticket, result.is_ok());
            if result.is_ok()
                && finished.is_ok()
                && let Some((path, facets)) = facets
            {
                self.pending_facets.push(PendingFacetSave {
                    ticket,
                    facets,
                    instance: before.instance(),
                    path,
                });
            }
            self.checkpoint_status = Some(finished.unwrap_or_else(|error| error));
        }
        if navigation && result.is_ok() && before != self.session.source_version {
            self.changes.clear();
            self.history = Default::default();
            self.pending_facets.clear();
            if reload {
                self.load_saved_facets();
                return Ok(self.session.snapshot());
            }
        }
        if edit && before != self.session.source_version
            && let Some((old, command)) = observed
        {
            self.observe_edit(old, &[command]);
        }
        if self.poll_saved_draft_facets() {
            return result.map(|_| self.session.snapshot());
        }
        result
    }

    fn poll_saved_draft_facets(&mut self) -> bool {
        let Some(hooks) = &self.checkpoints else {
            return false;
        };
        let mut newest = None;
        for receipt in std::mem::take(&mut self.pending_facets) {
            if !receipt.belongs_to(&self.session) {
                continue;
            }
            match hooks.saved_draft_facets(&receipt.ticket) {
                Some(true) => {
                    self.pending_facets.clear();
                    newest = Some(receipt.facets);
                },
                Some(false) => (),
                None => self.pending_facets.push(receipt),
            }
        }
        if let Some(facets) = newest {
            self.session.accept_saved_facets(facets);
            return true;
        }
        false
    }

    pub fn keep_version(&mut self, reason: &str) -> Result<String, String> {
        self.keep_version_with(reason, Default::default())
    }

    /// Keeps a version together with results the person chose for it.
    pub fn keep_version_with(
        &mut self,
        reason: &str,
        effects: crate::KnotCheckpointEffectsV1,
    ) -> Result<String, String> {
        let hooks = self
            .checkpoints
            .as_ref()
            .ok_or("Version history is not configured")?;
        let path = self
            .session
            .source_path()
            .ok_or("This document has no file")?;
        let mut source = self.session.checkpoint_source();
        source.effects = effects;
        let result = hooks.keep(path, source, reason);
        self.checkpoint_status = Some(result.as_ref().unwrap_or_else(|error| error).clone());
        result
    }

    /// Records that `original` was written to this document's path as a new document.
    pub fn note_saved_copy(&mut self, original: &std::path::Path) {
        if let (Some(hooks), Some(path)) = (&self.checkpoints, self.session.source_path()) {
            let recorded = hooks.saved_copy(original, path, self.session.checkpoint_source());
            self.checkpoint_status = Some(recorded.unwrap_or_else(|error| error));
        }
    }

    fn periodic_due(&self) -> bool {
        self.session.recovery_observation().3
            && self
                .checkpoints
                .as_ref()
                .zip(self.session.source_path())
                .is_some_and(|(hooks, path)| hooks.periodic_due(path))
    }

    pub fn checkpoint_poll_due(&self) -> bool {
        (self.history.is_open() && !self.history_current())
            || self.periodic_due()
            || self.checkpoints.as_ref().is_some_and(|hooks| {
                self.pending_facets.iter().any(|receipt| {
                    !receipt.belongs_to(&self.session)
                        || hooks.saved_draft_facets(&receipt.ticket).is_some()
                })
            })
            || self.checkpoint_status_label() != self.checkpoint_status
    }

    pub fn poll_checkpoints(&mut self) {
        if self.history.is_open() && !self.history_current() {
            self.history = Default::default();
            self.checkpoint_status = Some("Version history is unavailable".into());
        }
        self.poll_saved_draft_facets();
        if self.periodic_due() {
            let _ = self.keep_version("periodic");
        }
        self.checkpoint_status = self.checkpoint_status_label();
    }

    pub(crate) fn history_available(&self) -> bool {
        self.checkpoints
            .as_ref()
            .is_some_and(|hooks| hooks.history_available())
    }

    pub(crate) fn history_current(&self) -> bool {
        self.history_available()
            && self.history.source_path.as_deref() == self.session.source_path()
            && self.history.document_instance == Some(self.session.source_version.instance())
            && self
                .checkpoints
                .as_ref()
                .is_some_and(|hooks| self.history.generation == Some(hooks.history_generation()))
    }

    pub(crate) fn note_accepted_edit(&mut self) {
        if let (Some(path), Some(hooks)) = (self.session.source_path(), &self.checkpoints)
            && let Err(error) = hooks.accepted_edit(path)
        {
            self.checkpoint_status = Some(error);
        }
    }

    fn checkpoint_status_label(&self) -> Option<String> {
        let status = self.checkpoint_status.as_ref()?;
        if matches!(
            status.as_str(),
            "Saved, keeping version" | "Keeping version"
        ) && let (Some(path), Some(hooks)) = (self.session.source_path(), &self.checkpoints)
            && let Some(completed) = hooks.version_status(path)
        {
            return Some(completed);
        }
        Some(status.clone())
    }
}

impl Drop for KnotDocumentSurfaceState {
    fn drop(&mut self) {
        if self.session.recovery_observation().3
            && let Some((hooks, path)) = self.checkpoints.as_ref().zip(self.session.source_path())
        {
            let _ = hooks.keep(path, self.session.checkpoint_source(), "dirty-close");
        }
    }
}
pub type KnotDocumentView = Box<dyn AnyView<KnotDocumentSurfaceState, (), GenetCtx, GenetElement>>;
pub fn knot_document_view(state: &KnotDocumentSurfaceState) -> KnotDocumentView {
    knot_document_view_with_highlighting(state, false)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum KnotDocumentStatus {
    #[default]
    Embedded,
    HostOwned,
}

pub fn knot_document_view_with_highlighting(
    state: &KnotDocumentSurfaceState,
    enabled: bool,
) -> KnotDocumentView {
    knot_document_view_with_status(state, enabled, KnotDocumentStatus::Embedded)
}

pub fn knot_document_view_with_status(
    state: &KnotDocumentSurfaceState,
    enabled: bool,
    status: KnotDocumentStatus,
) -> KnotDocumentView {
    if let Some(history) = crate::document_checkpoint_history::opened_version(state) {
        return history;
    }
    let snapshot = state.snapshot();
    let read_only = snapshot.write_posture == KnotDocumentWritePostureV1::ReadOnly;
    let highlight_note = uses_note_highlighting(enabled, snapshot.format);
    let markdown = markdown_styles(
        state,
        enabled && snapshot.format == DocumentFormat::Markdown,
    );
    let save_affordance: Box<dyn AnyView<KnotDocumentSurfaceState, (), GenetCtx, GenetElement>> =
        if read_only {
            Box::new(
                span("Save disabled: read-only")
                    .attr("class", "knot-document-status-item")
                    .attr("aria-live", "polite"),
            )
        } else {
            Box::new(
                button("Save", |state: &mut KnotDocumentSurfaceState, _| {
                    let _ = state.apply(KnotDocumentIntentV1::Save);
                })
                .attr("class", "knot-document-save"),
            )
        };
    let status_row = div((
        span(format!("Source: {}", snapshot.display_label))
            .attr("class", "knot-document-status-item"),
        span(format!(
            "Format: {}",
            knot_document_format_label(snapshot.format)
        ))
        .attr("class", "knot-document-status-item"),
        span(if snapshot.dirty { "Dirty" } else { "Clean" })
            .attr("class", "knot-document-status-item"),
        span(format!(
            "Posture: {}",
            knot_document_posture_label(snapshot.write_posture)
        ))
        .attr("class", "knot-document-status-item"),
        span(
            state
                .checkpoint_status_label()
                .unwrap_or_else(|| save_outcome_label(&snapshot)),
        )
        .attr("class", "knot-document-status-item")
        .attr("aria-live", "polite"),
        save_affordance,
        keep_button(state),
        crate::document_checkpoint_history::history_button(state),
        crate::document_save_copy::save_copy_button(state, read_only),
    ))
    .attr("class", "knot-document-status");
    let body: Box<dyn AnyView<KnotDocumentSurfaceState, (), GenetCtx, GenetElement>> = if read_only
    {
        Box::new(
            div(snapshot.text)
                .attr("class", "knot-document-body knot-document-read-only")
                .attr("role", "document")
                .attr("aria-label", "Read-only document text")
                .attr("aria-readonly", "true"),
        )
    } else {
        Box::new(
            el("div", {
                let before = std::rc::Rc::new(std::cell::RefCell::new(None));
                let capture = before.clone();
                map_message_result(
                    lens(
                        move |input: &mut TextInput| {
                            editable_document_textarea(input, highlight_note, &markdown)
                                .attr("aria-label", "Document text")
                        },
                        move |state: &mut KnotDocumentSurfaceState| {
                            *capture.borrow_mut() = Some((state.capture_edit(),
                                state.session.input().draft_facets().cloned()));
                            let input = state.input_mut_for_editable_view();
                            input.record_commands(true);
                            input
                        },
                    ),
                    move |state: &mut KnotDocumentSurfaceState, result| {
                        if let Some((old, facets)) = before.borrow_mut().take() {
                            let live = state.input_mut_for_editable_view();
                            let commands = live.take_commands();
                            live.record_commands(false);
                            if old.0.source() != live.text() || facets.as_ref() != live.draft_facets() {
                                state.session.source_version.advance();
                                state.observe_edit(old, &commands);
                            }
                        }
                        result
                    },
                )
            })
            .attr("class", "knot-document-body"),
        )
    };
    let section = match status {
        KnotDocumentStatus::Embedded => el(
            "section",
            (
                Some(status_row),
                crate::document_checkpoint_history::version_list(state),
                crate::document_save_copy::save_copy_controls(state),
                body,
            ),
        ),
        KnotDocumentStatus::HostOwned => el("section", (None, None, None, body)),
    };
    Box::new(
        section
            .attr("class", "knot-document")
            .attr("data-surface", "knot.document.v1"),
    )
}

fn keep_button(state: &KnotDocumentSurfaceState) -> Option<KnotDocumentView> {
    (state.checkpoints.is_some() && state.session.source_path().is_some()).then(|| {
        Box::new(
            button("Keep version", |state: &mut KnotDocumentSurfaceState, _| {
                let _ = state.keep_version("manual");
            })
            .attr("class", "knot-document-keep"),
        ) as KnotDocumentView
    })
}

/// Version controls for a host that draws its own document status.
/// Absent without a file, without version history, or while a kept version is open.
pub fn knot_document_version_controls(
    state: &KnotDocumentSurfaceState,
) -> Option<KnotDocumentView> {
    let keep = keep_button(state)?;
    if crate::document_checkpoint_history::opened_version(state).is_some() {
        return None;
    }
    Some(Box::new(
        div((
            div((
                keep,
                crate::document_checkpoint_history::history_button(state),
                state.checkpoint_status_label().map(|status| {
                    span(status)
                        .attr("class", "knot-document-status-item")
                        .attr("aria-live", "polite")
                }),
            ))
            .attr("class", "knot-document-status"),
            crate::document_checkpoint_history::version_list(state),
        ))
        .attr("class", "knot-document-version-controls"),
    ))
}

fn uses_note_highlighting(enabled: bool, format: DocumentFormat) -> bool {
    enabled && matches!(format, DocumentFormat::Djot)
}

#[cfg(feature = "highlight")]
fn markdown_styles(state: &KnotDocumentSurfaceState, enabled: bool) -> Vec<StyleRange> {
    use illume::SyntaxKind;
    if !enabled {
        return Vec::new();
    }
    state
        .session
        .editor
        .highlights()
        .into_iter()
        .map(|span| {
            let class = match span.kind {
                SyntaxKind::StringLit => "syntax-string".into(),
                SyntaxKind::Blockquote => "syntax-quote".into(),
                _ => format!("syntax-{:?}", span.kind).to_ascii_lowercase(),
            };
            StyleRange {
                range: span.range,
                class,
            }
        })
        .collect()
}

#[cfg(not(feature = "highlight"))]
fn markdown_styles(_state: &KnotDocumentSurfaceState, _enabled: bool) -> Vec<StyleRange> {
    Vec::new()
}

#[cfg(feature = "highlight")]
fn editable_document_textarea(
    input: &TextInput,
    highlight_note: bool,
    markdown: &[StyleRange],
) -> cambium::TextField {
    if highlight_note {
        highlighted_textarea(input, Highlight::Note)
    } else if !markdown.is_empty() {
        cambium::styled_textarea(input, markdown)
    } else {
        textarea_typed(input)
    }
}

#[cfg(not(feature = "highlight"))]
fn editable_document_textarea(
    input: &TextInput,
    _highlight_note: bool,
    _markdown: &[StyleRange],
) -> cambium::TextField {
    textarea_typed(input)
}

pub fn knot_document_descriptor() -> SurfaceDescriptor {
    SurfaceDescriptor {
        provider_id: ProviderId::from("knot"),
        surface_id: SurfaceId::from("knot.document.v1"),
        label: "Document".to_owned(),
        accepted_source: SurfaceSourceShape::One(SourceKindId::from("knot.document.v1")),
    }
}
pub fn knot_document_surface(
    dom: DomHandle,
    state: KnotDocumentSurfaceState,
) -> Box<dyn cambium::RetainedSurfaceSession> {
    let runner = GenetAppRunner::new(dom, knot_document_view, state);
    Box::new(RunnerSurfaceSession::new(
        knot_document_descriptor(),
        runner,
        |state: &KnotDocumentSurfaceState| match state.snapshot().source.kind {
            KnotDocumentSourceKindV1::File | KnotDocumentSourceKindV1::Scratch => {
                SurfaceAvailability::Available
            },
        },
        |_state, _viewport| {},
        |_action: ()| Vec::new(),
    ))
}
mod labels;
use labels::save_outcome_label;
pub use labels::{
    knot_document_format_label, knot_document_posture_label, knot_document_refusal_label,
    knot_document_save_outcome_label,
};

#[cfg(test)]
mod tests;
