// Copyright 2026 Mark Alan Boykin
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
// SPDX-License-Identifier: MPL-2.0

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

pub use crate::retained::EditOutcome;
use crate::retained::KnotEditor as SharedKnotEditor;
use cambium::{CaretSelection, TextCommand, TextInput};
#[cfg(feature = "engine")]
use illume::{Fold, OutlineItem, Span};
#[cfg(feature = "engine")]
use inker::EngineDocument;
use same_file::Handle;

use crate::{DocumentFormat, KnotOutlineItemV1, SaveOutcome, write_if_distinct};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KnotEditorSaveError {
    ExternalChange,
    Failed(String),
}

#[derive(Debug)]
struct FileBaseline {
    bytes: Vec<u8>,
    handle: Handle,
}

impl FileBaseline {
    fn observe(path: &Path) -> Result<Self, String> {
        let mut file = fs::File::open(path)
            .map_err(|error| format!("could not read {}: {error}", path.display()))?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)
            .map_err(|error| format!("could not read {}: {error}", path.display()))?;
        let handle = Handle::from_file(file)
            .map_err(|error| format!("could not inspect {}: {error}", path.display()))?;
        Ok(Self { bytes, handle })
    }

    fn still_matches(&self, path: &Path) -> Result<bool, String> {
        let handle = Handle::from_path(path)
            .map_err(|error| format!("could not inspect {}: {error}", path.display()))?;
        let bytes = fs::read(path)
            .map_err(|error| format!("could not read {}: {error}", path.display()))?;
        Ok(handle == self.handle && bytes == self.bytes)
    }
}

/// One source-first document session. Its Cambium input is the only source buffer.
pub struct KnotEditor {
    path: Option<PathBuf>,
    address: String,
    format: DocumentFormat,
    editor: SharedKnotEditor,
    baseline: Option<FileBaseline>,
}

impl KnotEditor {
    pub fn open(path: impl Into<PathBuf>) -> Result<Self, String> {
        let requested_path = path.into();
        if crate::is_retired_knot_path(&requested_path) {
            return Err(crate::RETIRED_KNOT_FORMAT.into());
        }
        let format = DocumentFormat::from_path(&requested_path)
            .filter(|format| {
                matches!(
                    format,
                    DocumentFormat::Markdown
                        | DocumentFormat::Djot
                        | DocumentFormat::Scroll
                        | DocumentFormat::Gemtext
                        | DocumentFormat::Micron
                )
            })
            .ok_or_else(|| {
                format!(
                    "KnotEditor requires a .djot, .md, .scroll, .gmi, .gemini, or .mu file: {}",
                    requested_path.display()
                )
            })?;
        // A document opened through a symlink keeps editing the resolved file,
        // rather than later replacing the symlink itself during atomic save.
        let path = fs::canonicalize(&requested_path)
            .map_err(|error| format!("could not resolve {}: {error}", requested_path.display()))?;
        if crate::is_retired_knot_path(&path) {
            return Err(crate::RETIRED_KNOT_FORMAT.into());
        }
        let baseline = FileBaseline::observe(&path)?;
        let source = String::from_utf8(baseline.bytes.clone())
            .map_err(|error| format!("{} is not UTF-8: {error}", path.display()))?;
        let address = crate::writer::file_address(&path)?;
        Ok(Self {
            path: Some(path),
            editor: SharedKnotEditor::scratch(address.clone(), source),
            address,
            format,
            baseline: Some(baseline),
        })
    }

    pub fn scratch(address: impl Into<String>, source: impl Into<String>) -> Self {
        Self::scratch_with_format(address, source, DocumentFormat::Djot)
    }

    /// Build an in-memory source with an explicit parser format.
    pub fn scratch_with_format(
        address: impl Into<String>,
        source: impl Into<String>,
        format: DocumentFormat,
    ) -> Self {
        let address = address.into();
        Self {
            path: None,
            editor: SharedKnotEditor::scratch(address.clone(), source),
            address,
            format,
            baseline: None,
        }
    }

    pub fn input(&self) -> &TextInput {
        self.editor.input()
    }
    pub fn input_mut(&mut self) -> &mut TextInput {
        self.editor.input_mut()
    }
    pub fn source(&self) -> &str {
        self.editor.source()
    }
    pub(crate) fn saved_bytes(&self) -> Option<&[u8]> {
        self.baseline
            .as_ref()
            .map(|baseline| baseline.bytes.as_slice())
    }
    pub fn address(&self) -> &str {
        &self.address
    }
    pub fn format(&self) -> DocumentFormat {
        self.format
    }
    pub fn selection(&self) -> CaretSelection {
        self.editor.selection()
    }
    pub fn apply(&mut self, command: TextCommand) -> EditOutcome {
        self.editor.apply(command)
    }
    pub fn apply_layout_selection(&mut self, selection: CaretSelection) -> EditOutcome {
        self.apply(TextCommand::SetSelection(selection))
    }
    pub fn is_dirty(&self) -> bool {
        self.editor.is_dirty()
    }
    pub fn draft_facets(&self) -> Option<Vec<u8>> {
        self.editor.draft_facets()
    }
    pub(crate) fn saved_facets(&self) -> Option<Vec<u8>> {
        self.editor.saved_facets()
    }
    pub(crate) fn initialize_saved_facets(
        &mut self,
        facets: Option<Vec<u8>>,
    ) -> Result<(), String> {
        self.editor.initialize_saved_facets(facets)
    }
    pub fn restore_draft(&mut self, source: String, facets: Option<Vec<u8>>) -> Result<(), String> {
        self.editor.restore_draft(source, facets)
    }
    pub(crate) fn draft_facets_dirty(&self) -> bool {
        self.editor.draft_facets_dirty()
    }
    pub(crate) fn accept_saved_facets(&mut self, facets: Option<Vec<u8>>) {
        self.editor.accept_saved_facets(facets);
    }
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    pub(crate) fn follow_observed_move(&mut self, path: &Path) -> Result<(), String> {
        let old_path = self.path.as_deref().ok_or("This document has no file")?;
        if !fs::symlink_metadata(old_path)
            .is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound)
        {
            return Err("The original file path still exists or could not be checked".into());
        }
        let path = fs::canonicalize(path).map_err(|error| error.to_string())?;
        let format =
            DocumentFormat::from_path(&path).ok_or("The moved file has an unsupported format")?;
        let baseline = self
            .baseline
            .as_ref()
            .ok_or("The original file has no saved baseline")?;
        if !baseline.still_matches(&path)? {
            return Err("The moved file differs from this editor's saved baseline".into());
        }
        let address = crate::writer::file_address(&path)?;
        self.editor.relocate(address.clone());
        self.path = Some(path);
        self.address = address;
        self.format = format;
        Ok(())
    }
    pub fn is_file_read_only(&self) -> bool {
        self.path.as_ref().is_some_and(|path| {
            fs::metadata(path).is_ok_and(|metadata| metadata.permissions().readonly())
        })
    }

    pub(crate) fn compare_disk(&self) -> Result<(String, bool), String> {
        let path = self
            .path
            .as_deref()
            .ok_or_else(|| "scratch Knot editor has no disk target".to_owned())?;
        let baseline = self
            .baseline
            .as_ref()
            .ok_or_else(|| "file document has no disk baseline".to_owned())?;
        let disk = FileBaseline::observe(path)?;
        let disk_changed_since_baseline =
            disk.handle != baseline.handle || disk.bytes != baseline.bytes;
        let disk_text = String::from_utf8(disk.bytes)
            .map_err(|error| format!("{} is not UTF-8: {error}", path.display()))?;
        Ok((disk_text, disk_changed_since_baseline))
    }

    pub fn save(&mut self) -> Result<SaveOutcome, String> {
        self.save_guarded().map_err(|error| match error {
            KnotEditorSaveError::ExternalChange => "file changed on disk since opening".to_owned(),
            KnotEditorSaveError::Failed(message) => message,
        })
    }

    pub fn save_guarded(&mut self) -> Result<SaveOutcome, KnotEditorSaveError> {
        let path = self.path.as_deref().ok_or_else(|| {
            KnotEditorSaveError::Failed("scratch Knot editor has no save path".to_owned())
        })?;
        let baseline = self.baseline.as_ref().ok_or_else(|| {
            KnotEditorSaveError::Failed("file document has no disk baseline".to_owned())
        })?;
        match fs::metadata(path) {
            Ok(metadata) if metadata.permissions().readonly() => {
                return Err(KnotEditorSaveError::Failed(
                    "document target is read-only".to_owned(),
                ));
            },
            Ok(_) => {},
            Err(error) => {
                return match error.kind() {
                    std::io::ErrorKind::NotFound => Err(KnotEditorSaveError::ExternalChange),
                    _ => Err(KnotEditorSaveError::Failed(format!(
                        "could not inspect {}: {error}",
                        path.display()
                    ))),
                };
            },
        }
        let matches_baseline = baseline
            .still_matches(path)
            .map_err(KnotEditorSaveError::Failed)?;
        if !matches_baseline {
            return Err(KnotEditorSaveError::ExternalChange);
        }
        if self.editor.source() == self.editor.saved_source() {
            return Ok(SaveOutcome::Unchanged);
        }
        let source = self.editor.source().to_owned();
        let outcome = write_if_distinct(path, &baseline.bytes, source.as_bytes())
            .map_err(KnotEditorSaveError::Failed)?;
        let updated_baseline = FileBaseline::observe(path).map_err(KnotEditorSaveError::Failed)?;
        if updated_baseline.bytes != source.as_bytes() {
            return Err(KnotEditorSaveError::ExternalChange);
        }
        self.editor.accept_saved_source(&source);
        self.baseline = Some(updated_baseline);
        Ok(outcome)
    }

    pub fn save_as(
        &mut self,
        target: impl Into<PathBuf>,
    ) -> Result<SaveOutcome, KnotEditorSaveError> {
        let target = target.into();
        if crate::is_retired_knot_path(&target) {
            return Err(KnotEditorSaveError::Failed(
                crate::RETIRED_KNOT_FORMAT.into(),
            ));
        }
        let format = DocumentFormat::from_path(&target)
            .filter(|format| {
                matches!(
                    format,
                    DocumentFormat::Markdown
                        | DocumentFormat::Djot
                        | DocumentFormat::Scroll
                        | DocumentFormat::Gemtext
                        | DocumentFormat::Micron
                )
            })
            .ok_or_else(|| {
                KnotEditorSaveError::Failed(format!(
                    "KnotEditor requires a .djot, .md, .scroll, .gmi, .gemini, or .mu save target: {}",
                    target.display()
                ))
            })?;
        if (self.format.native_source() || format.native_source()) && self.format != format {
            return Err(KnotEditorSaveError::Failed(
                "Save As cannot convert native protocol source to another format".into(),
            ));
        }
        if self.is_current_path(&target) {
            return self.save_guarded();
        }
        let source = self.editor.source().to_owned();
        crate::writer::create_bytes_new(&target, source.as_bytes())
            .map_err(KnotEditorSaveError::Failed)?;
        let target = fs::canonicalize(&target).map_err(|error| {
            KnotEditorSaveError::Failed(format!(
                "could not resolve saved target {}: {error}",
                target.display()
            ))
        })?;
        let address = crate::writer::file_address(&target).map_err(KnotEditorSaveError::Failed)?;
        let baseline = FileBaseline::observe(&target).map_err(KnotEditorSaveError::Failed)?;
        if baseline.bytes != source.as_bytes() {
            return Err(KnotEditorSaveError::ExternalChange);
        }
        self.path = Some(target);
        self.address = address.clone();
        self.format = format;
        let mut replacement = SharedKnotEditor::scratch(address, "");
        std::mem::swap(replacement.input_mut(), self.editor.input_mut());
        replacement.accept_saved_source(&source);
        self.editor = replacement;
        self.baseline = Some(baseline);
        Ok(SaveOutcome::Written)
    }

    pub fn reload(&mut self) -> Result<(), String> {
        let path = self
            .path
            .as_deref()
            .ok_or_else(|| "scratch Knot editor has no reload path".to_owned())?;
        let baseline = FileBaseline::observe(path)?;
        let source = String::from_utf8(baseline.bytes.clone())
            .map_err(|error| format!("{} is not UTF-8: {error}", path.display()))?;
        let address = crate::writer::file_address(path)?;
        self.address = address.clone();
        self.editor = SharedKnotEditor::scratch(address, source);
        self.baseline = Some(baseline);
        Ok(())
    }

    fn is_current_path(&self, target: &Path) -> bool {
        self.path.as_ref().is_some_and(|path| {
            path == target
                || matches!(
                    (fs::canonicalize(path).ok(), fs::canonicalize(target).ok()),
                    (Some(path), Some(target)) if path == target
                )
        })
    }

    pub(crate) fn outline_items(&self) -> Vec<KnotOutlineItemV1> {
        // The shared readout is Djot-specific. Native protocol previews keep
        // their own structure; source-addressed outlines are separate work.
        if self.format != DocumentFormat::Djot {
            return Vec::new();
        }
        self.editor
            .outline()
            .into_iter()
            .map(|item| KnotOutlineItemV1 {
                label: item.text,
                level: item.level,
                start: item.range.start,
                end: item.range.end,
            })
            .collect()
    }

    #[cfg(feature = "engine")]
    pub fn highlights(&self) -> Vec<Span> {
        if self.format == DocumentFormat::Markdown {
            return self.editor.markdown_highlights();
        }
        if self.format != DocumentFormat::Djot {
            return Vec::new();
        }
        self.editor.highlights()
    }
    #[cfg(feature = "engine")]
    pub fn outline(&self) -> Vec<OutlineItem> {
        if self.format != DocumentFormat::Djot {
            return Vec::new();
        }
        self.editor.outline()
    }
    #[cfg(feature = "engine")]
    pub fn folds(&self) -> Vec<Fold> {
        if self.format != DocumentFormat::Djot {
            return Vec::new();
        }
        self.editor.folds()
    }
    #[cfg(feature = "engine")]
    pub fn preview(&self) -> Result<EngineDocument, String> {
        if self.format == DocumentFormat::Markdown {
            use inker::{Engine, EngineInput};
            return nematic::MarkdownEngine::new()
                .render(&EngineInput::new(&self.address, self.source()))
                .map_err(|error| error.to_string());
        }
        if self.format == DocumentFormat::Scroll {
            use inker::{Engine, EngineInput};
            return nematic::ScrollEngine::new()
                .render(
                    &EngineInput::new(&self.address, self.source())
                        .with_content_type("text/scroll"),
                )
                .map_err(|e| e.to_string());
        }
        if self.format == DocumentFormat::Gemtext {
            use inker::{Engine, EngineInput};
            return nematic::GemtextEngine::new()
                .render(
                    &EngineInput::new(&self.address, self.source())
                        .with_content_type("text/gemini"),
                )
                .map_err(|e| e.to_string());
        }
        if self.format == DocumentFormat::Micron {
            use inker::{Engine, EngineInput};
            return nematic::MicronEngine::new()
                .render(&EngineInput::new(&self.address, self.source()))
                .map_err(|e| e.to_string());
        }
        self.editor.preview()
    }
}

#[cfg(test)]
mod native_format_tests;

#[cfg(test)]
mod tests;
