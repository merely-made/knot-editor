//! Plain words for a document's format, posture and save result.
use crate::{DocumentFormat, KnotDocumentSnapshotV1, KnotDocumentWritePostureV1};

pub fn knot_document_format_label(format: DocumentFormat) -> &'static str {
    match format {
        DocumentFormat::Djot => "Djot",
        DocumentFormat::Scroll => "Scrolltext",
        DocumentFormat::Gemtext => "Gemtext",
        DocumentFormat::Micron => "Micron",
        DocumentFormat::Markdown => "Markdown",
        DocumentFormat::Json => "JSON",
    }
}
pub fn knot_document_posture_label(posture: KnotDocumentWritePostureV1) -> &'static str {
    match posture {
        KnotDocumentWritePostureV1::FileTarget => "file target",
        KnotDocumentWritePostureV1::Scratch => "scratch",
        KnotDocumentWritePostureV1::ReadOnly => "read-only",
    }
}

pub fn knot_document_save_outcome_label(
    outcome: Option<crate::KnotDocumentSaveOutcomeV1>,
) -> &'static str {
    match outcome {
        None => "not attempted",
        Some(crate::KnotDocumentSaveOutcomeV1::Written) => "written",
        Some(crate::KnotDocumentSaveOutcomeV1::Unchanged) => "unchanged",
        Some(crate::KnotDocumentSaveOutcomeV1::Refused) => "refused",
        Some(crate::KnotDocumentSaveOutcomeV1::Failed) => "failed",
    }
}

pub(super) fn save_outcome_label(snapshot: &KnotDocumentSnapshotV1) -> String {
    let outcome = format!(
        "Save: {}",
        knot_document_save_outcome_label(snapshot.last_save_outcome)
    );
    if let Some(refusal) = snapshot.refusal {
        format!("{outcome}: {}", knot_document_refusal_label(refusal))
    } else if let Some(failure) = &snapshot.last_save_failure {
        format!("{outcome} ({})", failure.message)
    } else {
        outcome
    }
}

pub fn knot_document_refusal_label(refusal: crate::KnotDocumentRefusalV1) -> &'static str {
    match refusal {
        crate::KnotDocumentRefusalV1::ScratchHasNoSaveTarget => "a new document has no file yet",
        crate::KnotDocumentRefusalV1::ReadOnly => "this document is read-only",
        crate::KnotDocumentRefusalV1::ExternalChange => "the file changed on disk",
    }
}
