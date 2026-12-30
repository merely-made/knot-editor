use std::fs;
use std::io;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

use serde::{Deserialize, Serialize};

use super::{KnotClipCitation, NEXT_TEMPORARY, write_new};

mod passages;
pub use passages::Passage;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct KnotClipCitationRecordV1 {
    pub document_address: String,
    pub revision: String,
    pub authored_range: Range<usize>,
    pub authored_passage: String,
    pub provenance: serde_json::Value,
}

#[derive(Clone, Debug)]
pub struct ResolvedClipCitation {
    pub part_id: String,
    pub record: KnotClipCitationRecordV1,
    pub citation: KnotClipCitation,
    pub range: Option<Range<usize>>,
}

#[derive(Clone, Debug)]
pub struct KnotClipCitationIndex {
    root: PathBuf,
}

impl KnotClipCitationIndex {
    pub fn new(evidence_root: impl AsRef<Path>) -> Self {
        Self {
            root: evidence_root.as_ref().join("citation-context-v1"),
        }
    }

    fn directory(&self, address: &str) -> PathBuf {
        self.root
            .join(blake3::hash(address.as_bytes()).to_hex().as_str())
    }

    /// # Errors
    /// Refuse an unreadable store or a conflicting content-addressed record.
    pub fn record(&self, record: &KnotClipCitationRecordV1) -> Result<(), String> {
        let bytes = serde_json::to_vec(record).map_err(|error| error.to_string())?;
        let directory = self.directory(&record.document_address);
        Self::store(&directory, &bytes)
    }

    fn store(directory: &Path, bytes: &[u8]) -> Result<(), String> {
        fs::create_dir_all(directory).map_err(|error| error.to_string())?;
        let id = blake3::hash(bytes).to_hex();
        let path = directory.join(format!("{id}.json"));
        if path.exists() {
            return verify_record(&path, bytes);
        }
        let temporary = directory.join(format!(
            ".{id}.{}.{}.tmp",
            std::process::id(),
            NEXT_TEMPORARY.fetch_add(1, Ordering::Relaxed)
        ));
        if let Err(error) = write_new(&temporary, bytes) {
            let _ = fs::remove_file(&temporary);
            return Err(error.to_string());
        }
        match fs::rename(&temporary, &path) {
            Ok(()) => Ok(()),
            Err(error) => {
                let _ = fs::remove_file(&temporary);
                if path.exists() {
                    verify_record(&path, bytes)
                } else {
                    Err(error.to_string())
                }
            },
        }
    }

    /// # Errors
    /// Refuse unreadable, malformed or mismatched citation evidence.
    pub fn citations(
        &self,
        address: &str,
        source: &str,
    ) -> Result<Vec<ResolvedClipCitation>, String> {
        let files = match fs::read_dir(self.directory(address)) {
            Ok(files) => files,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error.to_string()),
        };
        let actual_revision = blake3::hash(source.as_bytes()).to_hex();
        let tracked = self.locations(address, actual_revision.as_str(), source)?;
        let mut resolved = Vec::new();
        for entry in files {
            let entry = entry.map_err(|error| error.to_string())?;
            let path = entry.path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("json") {
                continue;
            }
            let bytes = fs::read(&path).map_err(|error| error.to_string())?;
            if path.file_stem().and_then(|stem| stem.to_str())
                != Some(blake3::hash(&bytes).to_hex().as_str())
            {
                return Err("Citation record does not match its content identity".into());
            }
            let record: KnotClipCitationRecordV1 =
                serde_json::from_slice(&bytes).map_err(|error| error.to_string())?;
            if record.document_address != address {
                return Err("Citation record belongs to another document".into());
            }
            let id = blake3::hash(&bytes).to_hex().to_string();
            let range = if record.revision == actual_revision.as_str() {
                Some(record.authored_range.clone())
            } else {
                tracked.get(&id).map(|entry| entry.range.clone())
            }
            .filter(|range| source.get(range.clone()) == Some(record.authored_passage.as_str()));
            let citation = serde_json::from_value(record.provenance.clone())
                .map_err(|error| error.to_string())?;
            resolved.push(ResolvedClipCitation {
                part_id: id,
                record,
                citation,
                range,
            });
        }
        resolved.sort_by(|left, right| {
            left.range
                .as_ref()
                .map(|r| r.start)
                .cmp(&right.range.as_ref().map(|r| r.start))
                .then_with(|| left.record.revision.cmp(&right.record.revision))
                .then_with(|| {
                    left.record
                        .authored_range
                        .start
                        .cmp(&right.record.authored_range.start)
                })
        });
        Ok(resolved)
    }
}

fn verify_record(path: &Path, expected: &[u8]) -> Result<(), String> {
    let existing = fs::read(path).map_err(|error| error.to_string())?;
    if existing == expected {
        Ok(())
    } else {
        Err("Citation record digest conflicts with stored bytes".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn citations_reopen_offline_and_never_choose_an_ambiguous_moved_quote() {
        let root = tempfile::tempdir().unwrap();
        let address = "file:///notes/field.djot";
        let source = "# Field\n\nA preserved passage.\n";
        let record = KnotClipCitationRecordV1 {
            document_address: address.into(),
            revision: blake3::hash(source.as_bytes()).to_hex().to_string(),
            authored_range: 9..29,
            authored_passage: "A preserved passage.".into(),
            provenance: serde_json::json!({"source_url": "urn:offline:test", "evidence": []}),
        };
        let index = KnotClipCitationIndex::new(root.path());
        index.record(&record).unwrap();
        let reopened = KnotClipCitationIndex::new(root.path());
        assert_eq!(
            reopened.citations(address, source).unwrap()[0].range,
            Some(9..29)
        );
        let moved = "# Moved field\n\nEarlier prose\n\nA preserved passage.\n";
        let resolved = reopened.citations(address, moved).unwrap();
        // A unique surviving quote might be a copy, not the original.
        assert_eq!(resolved[0].range, None);
        let duplicate = format!("{moved}\nA preserved passage.\n");
        assert_eq!(
            reopened.citations(address, &duplicate).unwrap()[0].range,
            None
        );
        let id = &resolved[0].part_id;
        let end = duplicate.len() - 1;
        let chosen = end - record.authored_passage.len()..end;
        assert!(reopened.reattach(address, &duplicate, id, 0..4, "manual:1").is_err());
        assert!(reopened.reattach(address, &duplicate, id, chosen.clone(), "").is_err());
        reopened.reattach(address, &duplicate, id, chosen.clone(), "manual:1").unwrap();
        let current = index.citations(address, &duplicate).unwrap();
        assert_eq!(current[0].range, Some(chosen.clone()));
        assert_eq!(current[0].record.authored_range, 9..29);
        assert_eq!(current[0].record.revision, record.revision);
        assert!(index.reattach(address, &duplicate, id, chosen, "manual:2").is_err());
        assert_eq!(index.passages(address, &duplicate).unwrap()[0].continuity_evidence.as_deref(), Some("manual:1"));

        assert!(
            reopened
                .citations("file:///notes/copy.djot", source)
                .unwrap()
                .is_empty()
        );
    }
}
