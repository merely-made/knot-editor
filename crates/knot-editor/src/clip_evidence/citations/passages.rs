use super::*;
#[cfg(test)]
mod tests;
use knot_document::parts::{Continuity, Part, Pin, Retention};
use std::collections::{BTreeMap, BTreeSet};

type Edition = (String, String);
type Location = Pin<Edition, Range<usize>>;

/// Immutable original pin plus a proved occurrence. The profile is the
/// authored UTF-8 source; all files are in the private evidence directory.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Passage {
    pub part: Part<String, Edition, Range<usize>>,
    pub revision: String,
    pub range: Range<usize>,
    pub previous: Option<Location>,
    pub moved: bool,
    /// Reference to the owner's explicit continuity decision, never a
    /// string guessed from the replacement text or supplied by a tool.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub continuity_evidence: Option<String>,
}

fn revision(source: &str) -> String {
    blake3::hash(source.as_bytes()).to_hex().to_string()
}

fn serialize(value: &impl Serialize) -> Result<Vec<u8>, String> {
    serde_json::to_vec(value).map_err(|e| e.to_string())
}

impl KnotClipCitationIndex {
    fn store_passage(&self, address: &str, entry: &Passage) -> Result<(), String> {
        let directory = self
            .directory(address)
            .join("passages-v1")
            .join(&entry.revision);
        Self::store(&directory, &serialize(entry)?)
    }

    pub(super) fn locations(
        &self,
        address: &str,
        revision: &str,
        source: &str,
    ) -> Result<BTreeMap<String, Passage>, String> {
        let directory = self.directory(address).join("passages-v1").join(revision);
        let mut entries = BTreeMap::<String, Passage>::new();
        let mut ambiguous = BTreeSet::new();
        let files = match fs::read_dir(directory) {
            Ok(files) => files,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(entries),
            Err(e) => return Err(e.to_string()),
        };
        for file in files {
            let path = file.map_err(|e| e.to_string())?.path();
            if path.extension().and_then(|s| s.to_str()) != Some("json") {
                continue;
            }
            let bytes = fs::read(&path).map_err(|e| e.to_string())?;
            let entry: Passage = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
            if path.file_stem().and_then(|s| s.to_str())
                != Some(blake3::hash(&bytes).to_hex().as_str())
                || entry.part.original.edition.0 != address
                || entry.revision != revision
                || entry.range.is_empty()
                || source.get(entry.range.clone()).is_none()
            {
                return Err("Passage evidence does not match its edition".into());
            }
            let id = entry.part.id.clone();
            if let Some(prior) = entries.get(&id)
                && (prior.range != entry.range || prior.part != entry.part)
            {
                ambiguous.insert(id);
            } else {
                entries.insert(id, entry);
            }
        }
        entries.retain(|id, _| !ambiguous.contains(id));
        Ok(entries)
    }

    /// The citation file's content identity is also its retained part ID.
    /// Reading ordinary selections never enters this path.
    ///
    /// # Errors
    /// Reject unreadable or mismatched evidence.
    pub fn passages(&self, address: &str, source: &str) -> Result<Vec<Passage>, String> {
        let rev = revision(source);
        let mut entries = self.locations(address, &rev, source)?;
        for citation in self.citations(address, source)? {
            if citation.record.revision != rev {
                continue;
            }
            if let Some(range) = citation.range.filter(|r| !r.is_empty()) {
                let original = Pin {
                    edition: (address.to_owned(), rev.clone()),
                    selector: range.clone(),
                };
                entries.insert(
                    citation.part_id.clone(),
                    Passage {
                        part: Part {
                            id: citation.part_id,
                            reason: Retention::Reference,
                            original,
                            derived_from: None,
                        },
                        revision: rev.clone(),
                        range,
                        previous: None,
                        moved: false,
                        continuity_evidence: None,
                    },
                );
            }
        }
        Ok(entries.into_values().collect())
    }

    /// Called on explicit retain/name/reference, or on an owner-confirmed
    /// copy. The parent occurrence is retained even across documents.
    ///
    /// # Errors
    /// Reject invalid spans, blank names or a failed sidecar write.
    pub fn retain_passage(
        &self,
        address: &str,
        source: &str,
        range: Range<usize>,
        reason: Retention,
        parent: Option<&Passage>,
    ) -> Result<Passage, String> {
        if range.is_empty()
            || source.get(range.clone()).is_none()
            || matches!(&reason,Retention::Named(name) if name.trim().is_empty())
        {
            return Err("Invalid retained passage".into());
        }
        let revision = revision(source);
        let original = Pin {
            edition: (address.to_owned(), revision.clone()),
            selector: range.clone(),
        };
        let derived_from = parent.map(|p| p.part.id.clone());
        let id = blake3::hash(&serialize(&(&original, &reason, &derived_from))?)
            .to_hex()
            .to_string();
        let entry = Passage {
            part: Part {
                id,
                original,
                reason,
                derived_from,
            },
            revision,
            range,
            previous: parent.map(Passage::location),
            moved: false,
            continuity_evidence: None,
        };
        self.store_passage(address, &entry)?;
        Ok(entry)
    }

    /// Only the append owner can supply this proof. Never use a common
    /// prefix to infer the operation from two independently read editions.
    pub(crate) fn record_append(
        &self,
        address: &str,
        old: &str,
        installed: &str,
    ) -> Result<(), String> {
        if !installed.starts_with(old) || old.len() >= installed.len() {
            return Err("The published note does not match the append".into());
        }
        let revision = revision(installed);
        for entry in self.passages(address, old)? {
            self.store_passage(
                address,
                &Passage {
                    previous: Some(entry.location()),
                    revision: revision.clone(),
                    moved: false,
                    continuity_evidence: None,
                    ..entry
                },
            )?;
        }
        Ok(())
    }

    /// Record only after the editor commits. A rewrite leaves the old
    /// record intact, with no current location. Never relocate by quote.
    ///
    /// # Errors
    /// Report a sidecar read or write failure separately from the edit.
    pub fn record_change(&self, edit: &knot_document::CommittedEdit) -> Result<(), String> {
        let address = &edit.before().stamp().document;
        let current = edit.after().source();
        let rev = revision(current);
        for passage in self.passages(address, edit.before().source())? {
            let tracking = edit.track(passage.range.clone());
            for copy in tracking.copies {
                self.retain_passage(address, current, copy, Retention::Reference, Some(&passage))?;
            }
            let moved = matches!(tracking.original, Continuity::Moved(_));
            if let Continuity::Untouched(range) | Continuity::Moved(range) = tracking.original {
                let previous = Some(passage.location());
                self.store_passage(
                    address,
                    &Passage {
                        part: passage.part,
                        revision: rev.clone(),
                        range,
                        previous,
                        moved,
                        continuity_evidence: None,
                    },
                )?;
            }
        }
        Ok(())
    }

    /// Reattach an exact, user-chosen occurrence. The caller rechecks
    /// the live document stamp before forwarding this explicit decision.
    ///
    /// # Errors
    /// Refuse empty, foreign, moved or no longer detached selections.
    pub fn reattach(
        &self,
        address: &str,
        source: &str,
        id: &str,
        chosen: Range<usize>,
        evidence: &str,
    ) -> Result<(), String> {
        let row = self
            .citations(address, source)?
            .into_iter()
            .find(|r| r.part_id == id && r.range.is_none())
            .ok_or("The citation is not detached from this document")?;
        if evidence.trim().is_empty()
            || chosen.is_empty()
            || source.get(chosen.clone()) != Some(row.record.authored_passage.as_str())
        {
            return Err("Select an exact occurrence and confirm it".into());
        }
        let original = Pin {
            edition: (address.to_owned(), row.record.revision),
            selector: row.record.authored_range,
        };
        self.store_passage(
            address,
            &Passage {
                part: Part {
                    id: row.part_id,
                    reason: Retention::Reference,
                    original: original.clone(),
                    derived_from: None,
                },
                revision: revision(source),
                range: chosen,
                previous: Some(original),
                moved: false,
                continuity_evidence: Some(evidence.to_owned()),
            },
        )
    }

    /// The owner explicitly attests a complete replacement after publication.
    /// Keep the original pin even when the new passage has different words.
    ///
    /// # Errors
    /// Requires an evidence reference and the exact installed replacement
    /// of one known occurrence. A deletion or partial rewrite cannot qualify.
    pub fn attest_replacement(
        &self,
        part_id: &str,
        evidence: &str,
        edit: &knot_document::CommittedEdit,
        proposal: &knot_document::Proposal,
    ) -> Result<Passage, String> {
        if evidence.trim().is_empty() {
            return Err("Missing continuity evidence".into());
        }
        let before = edit.before();
        let address = &before.stamp().document;
        let old = self
            .passages(address, before.source())?
            .into_iter()
            .find(|p| p.part.id == part_id)
            .ok_or("Unknown prior occurrence")?;
        let application = proposal
            .application(before.stamp(), before.source())
            .map_err(|e| e.to_string())?;
        edit.after()
            .check(&application.receipt.result, &application.text)
            .map_err(|e| e.to_string())?;
        let changed = application
            .receipt
            .ranges
            .iter()
            .find(|r| (r.base_start..r.base_end) == old.range && r.result_start < r.result_end)
            .ok_or("The edit did not replace that whole passage")?;
        let entry = Passage {
            previous: Some(old.location()),
            part: old.part,
            revision: revision(edit.after().source()),
            range: changed.result_start..changed.result_end,
            moved: false,
            continuity_evidence: Some(evidence.to_owned()),
        };
        self.store_passage(address, &entry)?;
        Ok(entry)
    }
}

impl Passage {
    fn location(&self) -> Location {
        Pin {
            edition: (self.part.original.edition.0.clone(), self.revision.clone()),
            selector: self.range.clone(),
        }
    }
}
