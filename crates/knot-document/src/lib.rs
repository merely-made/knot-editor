mod document_checkpoint_history;
mod document_checkpoint_hooks;
mod document_effect_capture;
mod document_save_copy;
mod document_surface;
mod document_version_export;
mod document_view;
mod editor;
mod hard_wrap;
mod readout;
pub mod retained;
mod source_edit;
pub use source_edit::TextReview;
pub use mere_source_edit::{EditReceipt, Proposal, SourceSnapshot, SourceStamp, TextEdit};
pub use mere_source_edit::{CommittedEdit, RefreshError, authoring, grant, parts};
mod writer;

pub use document_checkpoint_hooks::{DocumentCheckpointHooks, EarlierHistory};
pub use document_effect_capture::{
    KnotCheckpointEffectPartV1, KnotCheckpointEffectsV1, KnotCheckpointInterpretationV1,
};
pub use document_surface::{
    KnotDiskComparisonV1, KnotDocumentCheckpointBaselineV1, KnotDocumentCheckpointSourceV1,
    KnotDocumentIntentErrorV1, KnotDocumentIntentV1, KnotDocumentRefusalV1,
    KnotDocumentSaveFailureV1, KnotDocumentSaveOutcomeV1, KnotDocumentSession,
    KnotDocumentSnapshotV1, KnotDocumentSourceKindV1, KnotDocumentSourceV1,
    KnotDocumentWritePostureV1, KnotOutlineItemV1, KnotOutlineSnapshotV1,
};
#[cfg(feature = "engine")]
pub use document_surface::{
    KnotFoldItemV1, KnotFoldKindV1, KnotFoldSnapshotV1, KnotPreviewSnapshotV1,
};
pub use document_view::{
    KNOT_DOCUMENT_CSS, KnotDocumentStatus, KnotDocumentSurfaceState, KnotDocumentView,
    knot_document_descriptor, knot_document_format_label, knot_document_posture_label,
    knot_document_refusal_label, knot_document_save_outcome_label, knot_document_surface,
    knot_document_version_controls, knot_document_view, knot_document_view_with_highlighting,
    knot_document_view_with_status,
};
pub use editor::{EditOutcome, KnotEditor, KnotEditorSaveError};
pub use hard_wrap::hard_wrap_column;
pub use readout::KnotReadout;
#[cfg(feature = "engine")]
pub use writer::AuthoredFile;
pub use writer::file_address;
#[doc(hidden)]
pub use writer::write_if_distinct;
pub use writer::{DocumentFormat, RETIRED_KNOT_FORMAT, SaveOutcome, is_retired_knot_path};
