//! Retain only proven inputs. Comparing the common prefix of two texts
//! is not proof: deleting the first of two equal words can look like
//! deleting the second.
use super::*;
use crate::CommittedEdit;
use std::sync::Arc;

pub(crate) type PassageWriter = Arc<dyn Fn(&CommittedEdit) -> Result<(), String> + Send + Sync>;

impl KnotDocumentSurfaceState {
    /// Private file evidence can be available independently of version custody.
    pub fn set_passage_writer(&mut self, write: Option<PassageWriter>) {
        self.passage_writer = write;
    }

    pub fn changes_since(&self, base: &SourceStamp) -> &[CommittedEdit] {
        self.changes
            .iter()
            .position(|c| c.before().stamp() == base)
            .map_or(&[], |i| &self.changes[i..])
    }

    pub(crate) fn capture_edit(&self) -> (SourceSnapshot, (usize, usize)) {
        (
            self.session().source_snapshot(),
            self.session().input().selection_bytes(),
        )
    }

    pub(crate) fn observe_key(
        &mut self,
        old: (SourceSnapshot, (usize, usize)),
        key: Option<cambium::KeyEvent>,
    ) {
        use cambium::{
            ClipboardCommand, TextFieldMode, clipboard_command_from_key, text_command_from_key,
        };
        let command = key.and_then(|event| match clipboard_command_from_key(&event) {
            Some(ClipboardCommand::Cut) if old.1.0 != old.1.1 => Some(TextCommand::Delete),
            Some(ClipboardCommand::Paste) => {
                // The actual selected interval fixes both outside lengths.
                // observe_splice verifies their bytes against the installed edit.
                let (start, end) = old.1;
                let source = self.session().input().text();
                let tail = old.0.source().len().checked_sub(end)?;
                Some(TextCommand::Paste(
                    source.get(start..source.len().checked_sub(tail)?)?.into(),
                ))
            },
            _ => text_command_from_key(&event, TextFieldMode::Multiline),
        });
        self.observe_edit(old, command.as_slice());
    }

    pub(crate) fn observe_edit(
        &mut self,
        (base, (start, end)): (SourceSnapshot, (usize, usize)),
        commands: &[TextCommand],
    ) {
        self.note_accepted_edit();
        let next = self.session().input().text();
        let Some(deleted) = base.source().len().checked_sub(next.len()) else {
            return self.observe_insert(base, start, end, commands);
        };
        let range = match commands {
            [TextCommand::Backspace | TextCommand::DeleteWordLeft] if start == end => {
                start.checked_sub(deleted).map(|at| at..start)
            },
            [TextCommand::Delete | TextCommand::DeleteWordRight] if start == end => {
                end.checked_add(deleted).map(|at| end..at)
            },
            [
                TextCommand::Backspace
                | TextCommand::DeleteWordLeft
                | TextCommand::Delete
                | TextCommand::DeleteWordRight
                | TextCommand::Cut(_),
            ] => Some(start..end),
            _ => return self.observe_insert(base, start, end, commands),
        };
        if let Some(range) = range {
            self.observe_splice(base, range, String::new());
        } else {
            self.changes.clear();
        }
    }

    fn observe_insert(
        &mut self,
        base: SourceSnapshot,
        start: usize,
        end: usize,
        commands: &[TextCommand],
    ) {
        match commands {
            [
                TextCommand::Insert(s) | TextCommand::Paste(s) | TextCommand::CommitComposition(s),
            ] => self.observe_splice(base, start..end, s.clone()),
            // A reload, unrecorded mutation or opaque undo group breaks
            // refresh. Previously pinned editions still resolve directly.
            _ => self.changes.clear(),
        }
    }

    fn observe_splice(&mut self, base: SourceSnapshot, range: Range<usize>, text: String) {
        if let Ok(p) = base.propose(vec![TextEdit {
            start: range.start,
            end: range.end,
            text,
        }]) {
            self.remember_edit(&p);
        } else {
            self.changes.clear();
        }
    }

    pub(super) fn remember_edit(&mut self, proposal: &Proposal) {
        let Ok(change) = proposal.committed(self.session().source_snapshot()) else {
            self.changes.clear();
            return;
        };
        let tracked = if let Some(write) = &self.passage_writer {
            write(&change)
        } else if let Some(hooks) = &self.checkpoints {
            hooks.committed_edit(&change)
        } else {
            Ok(())
        };
        if let Err(error) = tracked {
            self.checkpoint_status = Some(error);
        }
        if self
            .changes
            .last()
            .is_some_and(|c| c.after().stamp() != change.before().stamp())
        {
            self.changes.clear();
        }
        // Both snapshots are immutable. Expiring the prefix only disables
        // refresh across that prefix, never validates a missing revision.
        self.changes.push(change);
        let mut left = 16 * 1024 * 1024usize;
        let keep = self
            .changes
            .iter()
            .rev()
            .take(128)
            .take_while(|c| {
                let size = c
                    .before()
                    .source()
                    .len()
                    .saturating_add(c.after().source().len());
                let fits = size <= left;
                left = left.saturating_sub(size);
                fits
            })
            .count();
        self.changes.drain(..self.changes.len() - keep);
    }
}
