// Copyright 2026 Mark Alan Boykin
// SPDX-License-Identifier: MPL-2.0

use std::path::Path;

use cambium::{TextInput, button, div, lens, textarea_typed};

use crate::{DocumentFormat, KnotDocumentSurfaceState, KnotDocumentView};

pub(crate) fn save_copy_button(
    state: &KnotDocumentSurfaceState,
    read_only: bool,
) -> Option<KnotDocumentView> {
    if read_only || state.checkpoints.is_none() || state.session().source_path().is_none() {
        return None;
    }
    Some(Box::new(button(
        "Save As",
        |state: &mut KnotDocumentSurfaceState, _| {
            state.copy_path = Some(TextInput::default());
        },
    )))
}

pub(crate) fn save_copy_controls(state: &KnotDocumentSurfaceState) -> Option<KnotDocumentView> {
    state.copy_path.as_ref()?;
    Some(Box::new(div((
        lens(
            |input: &mut TextInput| textarea_typed(input).attr("aria-label", "New file path"),
            |state: &mut KnotDocumentSurfaceState| {
                state.copy_path.as_mut().expect("Save As is open")
            },
        ),
        button("Save copy", |state: &mut KnotDocumentSurfaceState, _| {
            let Some(path) = &state.copy_path else {
                return;
            };
            let path = path.text().trim().to_owned();
            let outcome = state.write_live_copy(Path::new(&path));
            state.checkpoint_status = Some(match outcome {
                Ok(status) => {
                    state.copy_path = None;
                    status
                },
                Err(error) => error,
            });
        }),
        button(
            "Cancel Save As",
            |state: &mut KnotDocumentSurfaceState, _| {
                state.copy_path = None;
            },
        ),
    ))))
}

impl KnotDocumentSurfaceState {
    fn write_live_copy(&self, requested: &Path) -> Result<String, String> {
        let original = self
            .session()
            .source_path()
            .ok_or("This document has no file")?;
        let parent = original
            .parent()
            .ok_or("This document has no containing directory")?;
        let destination = parent.join(requested);
        let source = self.session().checkpoint_source();
        if crate::is_retired_knot_path(&destination) {
            return Err(crate::RETIRED_KNOT_FORMAT.into());
        }
        if DocumentFormat::from_path(&destination) != Some(source.format) {
            return Err("Choose a new path with the same native document format".into());
        }
        let hooks = self
            .checkpoints
            .as_ref()
            .ok_or("Version history is not configured")?;
        crate::writer::create_bytes_new(&destination, &source.working)?;
        Ok(hooks
            .saved_copy(original, &destination, source)
            .unwrap_or_else(|error| {
                format!("Saved a new file, but could not record its lineage: {error}")
            }))
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::{DocumentCheckpointHooks, KnotDocumentCheckpointSourceV1, KnotDocumentIntentV1};

    #[derive(Default)]
    struct Copies(Mutex<Vec<PathBuf>>);

    impl DocumentCheckpointHooks for Copies {
        fn prepare_save(
            &self,
            _: &Path,
            _: KnotDocumentCheckpointSourceV1,
        ) -> Result<String, String> {
            unreachable!("Save As does not save the original");
        }

        fn finish_save(&self, _: &str, _: bool) -> Result<String, String> {
            unreachable!("Save As does not finish a save of the original");
        }

        fn keep(
            &self,
            _: &Path,
            _: KnotDocumentCheckpointSourceV1,
            _: &str,
        ) -> Result<String, String> {
            Ok("Kept".into())
        }

        fn saved_copy(
            &self,
            original: &Path,
            destination: &Path,
            source: KnotDocumentCheckpointSourceV1,
        ) -> Result<String, String> {
            assert_ne!(original, destination);
            assert_eq!(std::fs::read(destination).unwrap(), source.working);
            self.0.lock().unwrap().push(destination.to_owned());
            Ok("Recorded copy".into())
        }
    }

    #[test]
    fn save_as_only_reports_lineage_after_exclusive_creation() {
        let directory = tempfile::tempdir().unwrap();
        let original = directory.path().join("original.md");
        let copy = directory.path().join("copy.md");
        let old = b"# Draft\r\n";
        std::fs::write(&original, old).unwrap();
        let mut session = crate::KnotDocumentSession::open(&original).unwrap();
        let dirty = session
            .apply(KnotDocumentIntentV1::Edit(cambium::TextCommand::Insert(
                "addition\n".into(),
            )))
            .unwrap();
        let copies = Arc::new(Copies::default());
        let surface = KnotDocumentSurfaceState::new(session).with_checkpoint_hooks(copies.clone());
        assert!(surface.write_live_copy(&original).is_err());
        assert!(copies.0.lock().unwrap().is_empty());
        assert_eq!(surface.write_live_copy(&copy).unwrap(), "Recorded copy");
        assert_eq!(std::fs::read(&copy).unwrap(), dirty.text.as_bytes());
        assert_eq!(std::fs::read(&original).unwrap(), old);
        assert!(surface.snapshot().dirty);
        assert_eq!(copies.0.lock().unwrap().as_slice(), &[copy]);
    }
}
