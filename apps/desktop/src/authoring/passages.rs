//! Local notes share the existing per-user Turnstone index. An explicit
//! root (or an isolated desktop run) must not inherit another profile.
use crate::workspace::{DesktopState, DesktopView};
use cambium::{Keyed, button, el, span};
use knot_document::{KnotDocumentSurfaceState, SourceStamp};
use knot_editor::KnotClipCitationIndex;
use std::{ops::Range, path::Path, sync::Arc};

#[derive(Default)]
pub(crate) struct Passages {
    index: Option<KnotClipCitationIndex>,
    candidates: Vec<Candidate>,
    next: Option<(SourceStamp, usize)>,
}

#[derive(Clone)]
struct Candidate {
    stamp: SourceStamp,
    id: String,
    range: Range<usize>,
    label: String,
}

impl Passages {
    pub(super) fn open(root: &Path) -> Self {
        let base = directories::BaseDirs::new();
        let default = base
            .as_ref()
            .is_some_and(|b| root == b.data_local_dir().join("Knot"));
        let path = std::env::var_os("KNOT_EVIDENCE_ROOT")
            .filter(|p| !p.is_empty())
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| match (default, base) {
                (true, Some(b)) => b.data_dir().join("turnstone/knot-evidence"),
                _ => root.join("knot-evidence"),
            });
        Self {
            index: Some(KnotClipCitationIndex::new(path)),
            ..Self::default()
        }
    }

    pub(crate) fn attach(&self, doc: &mut KnotDocumentSurfaceState) {
        doc.set_passage_writer(self.index.clone().map(|index| {
            Arc::new(move |edit: &knot_document::CommittedEdit| {
                if edit.before().stamp().document.starts_with("file:") {
                    index.record_change(edit)?;
                }
                Ok(())
            }) as _
        }));
    }

    fn index(&self) -> Result<&KnotClipCitationIndex, String> {
        self.index
            .as_ref()
            .ok_or_else(|| "Local evidence storage unavailable.".into())
    }
}

impl DesktopState {
    fn find_detached(&mut self) -> Result<String, String> {
        self.match_page(0)
    }

    fn next_matches(&mut self) -> Result<String, String> {
        let Some((stamp, skip)) = &self.editing.passages.next else {
            return Err("Check citations again.".into());
        };
        if self.document().session().source_stamp() != *stamp {
            return Err("The note changed. Check its citations again.".into());
        }
        self.match_page(*skip)
    }

    fn match_page(&mut self, skip: usize) -> Result<String, String> {
        let snapshot = self.document().session().source_snapshot();
        let address = &snapshot.stamp().document;
        let passages = &mut self.editing.passages;
        passages.candidates.clear();
        passages.next = None;
        let mut seen = 0;
        if !address.starts_with("file:") {
            return Err("Open a local note to check its citations.".into());
        }
        let text = snapshot.source();
        let records = passages.index()?.citations(address, text)?;
        let mut detached = 0;
        for row in records.into_iter().filter(|c| c.range.is_none()) {
            detached += 1;
            let quote = row.record.authored_passage;
            if quote.is_empty() {
                continue;
            }
            let mut offset = 0;
            // Include overlapping matches. A candidate never writes evidence.
            while let Some(at) = text[offset..].find(&quote) {
                let start = offset + at;
                let end = start + quote.len();
                offset = start + quote.chars().next().unwrap().len_utf8();
                seen += 1;
                if seen <= skip {
                    continue;
                }
                if passages.candidates.len() == 100 {
                    passages.next = Some((snapshot.stamp().clone(), seen - 1));
                    return Ok(format!(
                        "Showing matches {} to {}. Confirm only the original passage.",
                        skip + 1,
                        seen - 1
                    ));
                }
                let line = text[..start].bytes().filter(|&b| b == b'\n').count() + 1;
                let preview: String = text[start..].chars().take(100).collect();
                passages.candidates.push(Candidate {
                    stamp: snapshot.stamp().clone(),
                    id: row.part_id.clone(),
                    range: start..end,
                    label: format!(
                        "{} · {} · line {line}, byte {start}: {preview}",
                        row.citation.source_url,
                        &row.part_id[..12]
                    ),
                });
            }
        }
        Ok(format!(
            "Detached citations: {detached}. Possible matches: {seen}."
        ))
    }

    fn reattach_chosen(&mut self, choice: &Candidate) -> Result<String, String> {
        let current = self.document().session().source_snapshot();
        if current.stamp() != &choice.stamp {
            return Err("The note changed. Check its citations again.".into());
        }
        let passages = &mut self.editing.passages;
        passages.index()?.reattach(
            &choice.stamp.document,
            current.source(),
            &choice.id,
            choice.range.clone(),
            &format!("manual:{}", uuid::Uuid::new_v4()),
        )?;
        passages.candidates.clear();
        passages.next = None;
        Ok(
            "Location confirmed. Original citation unchanged. Check again for other matches."
                .into(),
        )
    }
}

pub(super) fn panel(state: &DesktopState) -> DesktopView {
    let stamp = state.document().session().source_stamp();
    let matches = state
        .editing
        .passages
        .candidates
        .iter()
        .filter(|c| c.stamp == stamp)
        .cloned()
        .enumerate()
        .map(|(i, c)| {
            (
                i,
                el(
                    "div",
                    (
                        span(c.label.clone()),
                        button("Confirm this occurrence", move |s: &mut DesktopState, _| {
                            s.message = Some(s.reattach_chosen(&c).unwrap_or_else(|e| e));
                        }),
                    ),
                ),
            )
        })
        .collect::<Vec<_>>();
    Box::new(el(
        "section",
        (
            button("Check detached citations", |s: &mut DesktopState, _| {
                s.message = Some(s.find_detached().unwrap_or_else(|e| e));
            })
            .attr("id", "knot-check-citations"),
            el("div", Keyed::new(matches)),
            state
                .editing
                .passages
                .next
                .as_ref()
                .filter(|(s, _)| s == &stamp)
                .map(|_| {
                    button("More matches", |s: &mut DesktopState, _| {
                        s.message = Some(s.next_matches().unwrap_or_else(|e| e));
                    })
                }),
        ),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use knot_document::{KnotDocumentIntentV1, KnotDocumentSession};
    use knot_editor::KnotClipCitationRecordV1;

    #[test]
    fn matching_words_are_only_candidates_until_the_exact_occurrence_is_chosen() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("Changed.djot");
        let body = "a".repeat(103);
        std::fs::write(&path, &body).unwrap();
        let mut s = DesktopState::new(
            KnotDocumentSession::open(&path).unwrap(),
            cambium_genet_winit_host::WindowCommands::new(),
        );
        s.set_command_packs_root(Some(root.path().to_owned()));
        let address = s.document().session().source_stamp().document;
        let index = s.editing.passages.index().unwrap().clone();
        let revision = blake3::hash(b"aa").to_hex().to_string();
        index
            .record(&KnotClipCitationRecordV1 {
                document_address: address.clone(),
                revision: revision.clone(),
                authored_range: 0..2,
                authored_passage: "aa".into(),
                provenance: serde_json::json!({"source_url":"urn:source","evidence":[]}),
            })
            .unwrap();
        s.find_detached().unwrap();
        assert_eq!(s.editing.passages.candidates.len(), 100);
        s.next_matches().unwrap();
        let candidates = &s.editing.passages.candidates;
        assert_eq!(candidates.len(), 2);
        assert!(index.citations(&address, &body).unwrap()[0].range.is_none());
        let choice = candidates[1].clone();
        s.reattach_chosen(&choice).unwrap();
        let citation = &index.citations(&address, &body).unwrap()[0];
        assert_eq!(citation.range, Some(101..103));
        assert_eq!(citation.record.revision, revision);
        assert_eq!(citation.record.authored_range, 0..2);
        s.document_mut()
            .apply(KnotDocumentIntentV1::Edit(cambium::TextCommand::Insert(
                "!".into(),
            )))
            .unwrap();
        assert!(s.reattach_chosen(&choice).is_err());
    }
}
