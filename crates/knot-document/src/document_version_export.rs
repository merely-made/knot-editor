// Copyright 2026 Mark Alan Boykin
// SPDX-License-Identifier: MPL-2.0

use std::path::Path;

use cambium::{TextInput, button, div, el, lens, textarea_typed};

use crate::{KnotDocumentSurfaceState, KnotDocumentView};

#[derive(Clone, Copy)]
enum Kind {
    File,
    TriG,
    NQuads,
    Context,
    Portable,
}

impl Kind {
    fn key(self) -> &'static str {
        match self {
            Self::File => "file",
            Self::TriG => "trig",
            Self::NQuads => "nquads",
            Self::Context => "context",
            Self::Portable => "portable",
        }
    }
}

struct ReviewedExport {
    kind: Kind,
    summary: String,
    guard: String,
}

#[derive(Default)]
pub(crate) struct VersionExport {
    destination: TextInput,
    review: Option<ReviewedExport>,
}

fn preview(state: &mut KnotDocumentSurfaceState, kind: Kind) -> Result<(), String> {
    state.history.export = Default::default();
    if !state.history_current() {
        return Err("Version history is unavailable".into());
    }
    let hooks = state
        .checkpoints
        .as_ref()
        .ok_or("Version history is unavailable")?;
    let opened = state
        .history
        .opened
        .as_ref()
        .ok_or("No kept version is open")?;
    let (summary, guard) = hooks.preview_export(&opened.id, kind.key())?;
    if !state.history_current() {
        return Err("Version history is unavailable".into());
    }
    state.history.export.review = Some(ReviewedExport {
        kind,
        summary,
        guard,
    });
    Ok(())
}

fn confirm(state: &mut KnotDocumentSurfaceState) -> Result<String, String> {
    if !state.history_current() {
        state.history = Default::default();
        return Err("Version history is unavailable".into());
    }
    let destination = state.history.export.destination.text().trim();
    if destination.is_empty() {
        return Err("Enter a new export destination".into());
    }
    let hooks = state
        .checkpoints
        .as_ref()
        .ok_or("Version history is unavailable")?;
    let opened = state
        .history
        .opened
        .as_ref()
        .ok_or("No kept version is open")?;
    let review = state
        .history
        .export
        .review
        .take()
        .ok_or("Review the export first")?;
    hooks.export_version(
        &opened.id,
        Path::new(destination),
        review.kind.key(),
        &review.guard,
    )
}

pub(crate) fn export_view(state: &KnotDocumentSurfaceState) -> KnotDocumentView {
    let choices: Vec<KnotDocumentView> = [
        (Kind::File, "Review exact native source"),
        (Kind::TriG, "Review exact TriG"),
        (Kind::NQuads, "Review exact N-Quads"),
        (Kind::Context, "Review exact context"),
        (Kind::Portable, "Review portable selection"),
    ]
    .into_iter()
    .map(|(kind, label)| {
        Box::new(
            button(label, move |state: &mut KnotDocumentSurfaceState, _| {
                state.history.action_status = preview(state, kind).err();
            })
            .attr("class", format!("knot-document-export-{}", kind.key())),
        ) as KnotDocumentView
    })
    .collect();
    let review = state.history.export.review.as_ref().map(|review| {
        let destination_label = match review.kind {
            Kind::Context | Kind::Portable => "New export directory path",
            _ => "New export file path",
        };
        div((
            el("pre", review.summary.clone()).attr("aria-label", "Export contents"),
            lens(
                move |input: &mut TextInput| {
                    textarea_typed(input).attr("aria-label", destination_label)
                },
                |state: &mut KnotDocumentSurfaceState| &mut state.history.export.destination,
            ),
            button(
                "Export reviewed version",
                |state: &mut KnotDocumentSurfaceState, _| {
                    let status = confirm(state).unwrap_or_else(|error| error);
                    if state.history.opened.is_some() {
                        state.history.action_status = Some(status);
                    } else {
                        state.checkpoint_status = Some(status);
                    }
                },
            )
            .attr("class", "knot-document-export-confirm"),
        ))
    });
    Box::new(div((choices, review)))
}

#[cfg(test)]
mod tests {
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };

    use super::*;
    use crate::{DocumentCheckpointHooks, KnotDocumentCheckpointSourceV1, KnotDocumentSession};

    #[derive(Default)]
    struct ExportHost(AtomicBool);

    impl DocumentCheckpointHooks for ExportHost {
        fn prepare_save(
            &self,
            _: &Path,
            _: KnotDocumentCheckpointSourceV1,
        ) -> Result<String, String> {
            unreachable!()
        }

        fn finish_save(&self, _: &str, _: bool) -> Result<String, String> {
            unreachable!()
        }

        fn keep(
            &self,
            _: &Path,
            _: KnotDocumentCheckpointSourceV1,
            _: &str,
        ) -> Result<String, String> {
            unreachable!()
        }

        fn history_available(&self) -> bool {
            !self.0.load(Ordering::SeqCst)
        }

        fn preview_export(&self, id: &str, kind: &str) -> Result<(String, String), String> {
            assert_eq!(id, "kept");
            let summary = match kind {
                "file" => "Exact native source, 5 bytes",
                "portable" => "Omitted: private identifiers and recorded effects",
                _ => panic!("unexpected export kind"),
            };
            Ok((summary.into(), kind.into()))
        }

        fn export_version(
            &self,
            id: &str,
            destination: &Path,
            kind: &str,
            guard: &str,
        ) -> Result<String, String> {
            assert_eq!(id, "kept");
            assert_eq!(kind, guard);
            match kind {
                "file" => crate::writer::create_bytes_new(destination, b"kept\n")?,
                "portable" => {
                    std::fs::create_dir(destination).map_err(|error| error.to_string())?
                },
                _ => panic!("unexpected export kind"),
            }
            Ok("Export complete".into())
        }
    }

    #[test]
    fn exact_export_needs_review_and_does_not_survive_custody_lock() {
        let host = Arc::new(ExportHost::default());
        let mut state = KnotDocumentSurfaceState::new(KnotDocumentSession::scratch(
            "test:source",
            "not exported",
        ))
        .with_checkpoint_hooks(host.clone());
        crate::document_checkpoint_history::set_test_opened(&mut state, "kept");
        let directory = tempfile::tempdir().unwrap();
        let destination = directory.path().join("kept.md");

        state.history.export.destination = TextInput::new(destination.to_string_lossy());
        assert_eq!(confirm(&mut state).unwrap_err(), "Review the export first");
        preview(&mut state, Kind::File).unwrap();
        assert!(!destination.exists());
        state.history.export.destination = TextInput::new(destination.to_string_lossy());
        host.0.store(true, Ordering::SeqCst);
        assert_eq!(
            confirm(&mut state).unwrap_err(),
            "Version history is unavailable"
        );
        assert!(!destination.exists());

        host.0.store(false, Ordering::SeqCst);
        crate::document_checkpoint_history::set_test_opened(&mut state, "kept");
        preview(&mut state, Kind::File).unwrap();
        state.history.export.destination = TextInput::new(destination.to_string_lossy());
        assert_eq!(confirm(&mut state).unwrap(), "Export complete");
        assert_eq!(std::fs::read(&destination).unwrap(), b"kept\n");
        assert_eq!(confirm(&mut state).unwrap_err(), "Review the export first");
    }

    #[test]
    fn portable_export_reviews_omissions_before_using_a_new_directory() {
        let mut state = KnotDocumentSurfaceState::new(KnotDocumentSession::scratch(
            "test:source",
            "not exported",
        ))
        .with_checkpoint_hooks(Arc::new(ExportHost::default()));
        crate::document_checkpoint_history::set_test_opened(&mut state, "kept");
        let directory = tempfile::tempdir().unwrap();
        let destination = directory.path().join("portable");

        preview(&mut state, Kind::Portable).unwrap();
        let reviewed = state.history.export.review.as_ref().unwrap();
        assert!(reviewed.summary.contains("Omitted: private identifiers"));
        assert!(!destination.exists());
        state.history.export.destination = TextInput::new(destination.to_string_lossy());
        assert_eq!(confirm(&mut state).unwrap(), "Export complete");
        assert!(destination.is_dir());
        assert_eq!(confirm(&mut state).unwrap_err(), "Review the export first");
    }
}
