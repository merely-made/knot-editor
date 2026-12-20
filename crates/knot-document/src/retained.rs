use cambium::{CaretSelection, TextCommand, TextInput};
use illume::{Fold, OutlineItem, Span};
#[cfg(feature = "engine")]
use inker::EngineDocument;

pub use crate::readout::KnotReadout;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EditOutcome {
    pub state_changed: bool,
    pub source_changed: bool,
}

pub struct KnotEditor {
    #[cfg_attr(not(feature = "engine"), allow(dead_code))]
    address: String,
    original: String,
    original_facets: Option<Vec<u8>>,
    input: TextInput,
    readout: KnotReadout,
}

impl KnotEditor {
    pub(crate) fn relocate(&mut self, address: String) {
        self.address = address;
    }

    pub fn scratch(address: impl Into<String>, source: impl Into<String>) -> Self {
        let source = source.into();
        Self {
            address: address.into(),
            original: source.clone(),
            original_facets: None,
            input: TextInput::new(source),
            readout: KnotReadout::new(),
        }
    }

    pub fn input(&self) -> &TextInput {
        &self.input
    }

    pub fn input_mut(&mut self) -> &mut TextInput {
        &mut self.input
    }

    pub fn source(&self) -> &str {
        self.input.text()
    }

    pub fn saved_source(&self) -> &str {
        &self.original
    }

    pub fn selection(&self) -> CaretSelection {
        self.input.caret_selection()
    }

    pub fn apply(&mut self, command: TextCommand) -> EditOutcome {
        let before = self.input.text().to_string();
        let state_changed = self.input.apply(command);
        EditOutcome {
            state_changed,
            source_changed: self.input.text() != before,
        }
    }

    pub fn apply_layout_selection(&mut self, selection: CaretSelection) -> EditOutcome {
        self.apply(TextCommand::SetSelection(selection))
    }

    pub fn highlights(&self) -> Vec<Span> {
        self.readout.highlights(self.input.text())
    }

    pub fn markdown_highlights(&self) -> Vec<Span> {
        self.readout.markdown_highlights(self.input.text())
    }

    pub fn outline(&self) -> Vec<OutlineItem> {
        self.readout.outline(self.input.text())
    }

    pub fn folds(&self) -> Vec<Fold> {
        self.readout.folds(self.input.text())
    }

    #[cfg(feature = "engine")]
    pub fn preview(&self) -> Result<EngineDocument, String> {
        self.readout
            .rendered(&self.address, self.input.text())
            .map_err(|error| format!("could not render Knot preview: {error}"))
    }

    pub fn is_dirty(&self) -> bool {
        self.input.text() != self.original || self.draft_facets_dirty()
    }

    pub fn draft_facets_dirty(&self) -> bool {
        self.input.draft_facets().map(AsRef::as_ref) != self.original_facets.as_deref()
    }

    pub fn draft_facets(&self) -> Option<Vec<u8>> {
        self.input.draft_facets().map(|facets| facets.to_vec())
    }

    pub fn saved_facets(&self) -> Option<Vec<u8>> {
        self.original_facets.clone()
    }

    pub fn initialize_saved_facets(&mut self, facets: Option<Vec<u8>>) -> Result<(), String> {
        if self.original_facets == facets {
            return Ok(());
        }
        if self.is_dirty()
            || self.input.can_undo()
            || self.input.can_redo()
            || self.input.composition().is_some()
        {
            return Err("Saved facets cannot replace an active draft".into());
        }
        let selection = self.input.caret_selection();
        self.input = TextInput::new_draft(self.original.clone(), facets.as_deref().map(Into::into));
        self.input.set_caret_selection(selection);
        self.original_facets = facets;
        Ok(())
    }

    pub fn restore_draft(&mut self, source: String, facets: Option<Vec<u8>>) -> Result<(), String> {
        self.input.replace_draft(source, facets.map(Into::into))?;
        Ok(())
    }

    pub fn accept_saved_source(&mut self, source: &str) {
        self.original = source.to_string();
    }

    pub fn accept_saved_draft(&mut self, source: &str, facets: Option<Vec<u8>>) {
        self.accept_saved_source(source);
        self.accept_saved_facets(facets);
    }

    pub fn accept_saved_facets(&mut self, facets: Option<Vec<u8>>) {
        self.original_facets = facets;
    }
}

#[cfg(test)]
mod tests {
    use cambium::{CaretAffinity, CaretPosition};

    use super::*;

    #[test]
    fn one_buffer_drives_edits_and_every_readout() {
        let mut editor = KnotEditor::scratch("memory:note", "# One\n");
        assert_eq!(editor.outline().len(), 1);

        let outcome = editor.apply(TextCommand::Insert("\n## Two\n".into()));
        assert!(outcome.source_changed);
        assert_eq!(editor.outline().len(), 2);
        assert!(!editor.highlights().is_empty());
        #[cfg(feature = "engine")]
        assert!(!editor.preview().unwrap().blocks.is_empty());

        editor.apply(TextCommand::Undo);
        assert_eq!(editor.source(), "# One\n");
    }

    #[test]
    fn an_async_save_only_accepts_the_source_the_authority_saw() {
        let mut editor = KnotEditor::scratch("memory:note", "one");
        editor.apply(TextCommand::Insert(" two".into()));
        let submitted = editor.source().to_string();
        editor.apply(TextCommand::Insert(" three".into()));

        editor.accept_saved_source(&submitted);

        assert!(editor.is_dirty());
        assert_eq!(editor.source(), "one two three");
    }

    #[test]
    fn facet_only_restore_is_dirty_and_undoable_across_a_later_save() {
        let mut editor = KnotEditor::scratch("memory:note", "same");
        editor.restore_draft("same".into(), Some(vec![])).unwrap();
        assert!(editor.is_dirty());
        assert_eq!(editor.draft_facets(), Some(vec![]));

        let submitted = editor.draft_facets();
        editor.restore_draft("same".into(), Some(vec![1])).unwrap();
        editor.accept_saved_draft("same", submitted);
        assert!(editor.is_dirty(), "newer facets were not submitted");
        let undo = editor.apply(TextCommand::Undo);
        assert!(undo.state_changed);
        assert!(!undo.source_changed);
        assert!(!editor.is_dirty());
        editor.apply(TextCommand::Undo);
        assert_eq!(editor.draft_facets(), None);
        assert!(editor.is_dirty());
        editor.apply(TextCommand::Redo);
        assert!(!editor.is_dirty());
    }

    #[test]
    fn reopening_loads_clean_facets_and_cannot_replace_an_active_journal() {
        let mut editor = KnotEditor::scratch("memory:note", "same");
        editor.initialize_saved_facets(Some(vec![7])).unwrap();
        assert_eq!(editor.saved_facets(), Some(vec![7]));
        assert_eq!(editor.draft_facets(), Some(vec![7]));
        assert!(!editor.apply(TextCommand::Undo).state_changed);
        assert!(!editor.is_dirty());

        editor.restore_draft("same".into(), None).unwrap();
        assert!(editor.is_dirty());
        assert!(editor.initialize_saved_facets(Some(vec![8])).is_err());
        assert_eq!(editor.draft_facets(), None);
        editor.apply(TextCommand::Undo);
        assert_eq!(editor.draft_facets(), Some(vec![7]));
        assert!(!editor.is_dirty());
    }

    #[test]
    fn layout_selection_preserves_byte_affinity() {
        let mut editor = KnotEditor::scratch("memory:note", "abc");
        let selection = CaretSelection {
            anchor: CaretPosition {
                byte: 0,
                affinity: CaretAffinity::Downstream,
            },
            focus: CaretPosition {
                byte: 2,
                affinity: CaretAffinity::Upstream,
            },
        };
        editor.apply_layout_selection(selection);
        assert_eq!(editor.selection(), selection);
    }
}
