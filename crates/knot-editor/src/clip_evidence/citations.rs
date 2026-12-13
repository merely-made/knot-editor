// Copyright 2026 Mark Alan Boykin
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
// SPDX-License-Identifier: MPL-2.0

//! Citation context stays in Knot's evidence custody, outside native files.

use std::fs;
use std::io;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

use serde::{Deserialize, Serialize};

use super::{KnotClipCitation, NEXT_TEMPORARY, write_new};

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
    pub record: KnotClipCitationRecordV1,
    pub citation: KnotClipCitation,
    /// Empty when the passage disappeared or now occurs in multiple places.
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

    pub fn record(&self, record: &KnotClipCitationRecordV1) -> Result<(), String> {
        let bytes = serde_json::to_vec(record).map_err(|error| error.to_string())?;
        let directory = self.directory(&record.document_address);
        fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
        let id = blake3::hash(&bytes).to_hex();
        let path = directory.join(format!("{id}.json"));
        if path.exists() {
            return verify_record(&path, &bytes);
        }
        let temporary = directory.join(format!(
            ".{id}.{}.{}.tmp",
            std::process::id(),
            NEXT_TEMPORARY.fetch_add(1, Ordering::Relaxed)
        ));
        if let Err(error) = write_new(&temporary, &bytes) {
            let _ = fs::remove_file(&temporary);
            return Err(error.to_string());
        }
        match fs::rename(&temporary, &path) {
            Ok(()) => Ok(()),
            Err(error) => {
                let _ = fs::remove_file(&temporary);
                if path.exists() {
                    verify_record(&path, &bytes)
                } else {
                    Err(error.to_string())
                }
            },
        }
    }

    /// Resolve citation anchors in the supplied revision, with no origin read.
    /// A changed document needs a unique occurrence of the exact authored text.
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
            let range = locate(&record, actual_revision.as_str(), source);
            let citation = serde_json::from_value(record.provenance.clone())
                .map_err(|error| error.to_string())?;
            resolved.push(ResolvedClipCitation {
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

fn locate(record: &KnotClipCitationRecordV1, revision: &str, source: &str) -> Option<Range<usize>> {
    if record.revision == revision {
        return (source.get(record.authored_range.clone())? == record.authored_passage)
            .then(|| record.authored_range.clone());
    }
    if record.authored_passage.is_empty() {
        return None;
    }
    let mut matches = source
        .match_indices(&record.authored_passage)
        .filter_map(|(start, text)| {
            let end = start + text.len();
            (source[..start].ends_with('\n') || start == 0)
                .then_some(start..end)
                .filter(|_| source[end..].starts_with('\n') || end == source.len())
        });
    let found = matches.next()?;
    matches.next().is_none().then_some(found)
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
        assert_eq!(
            &moved[resolved[0].range.clone().unwrap()],
            "A preserved passage."
        );
        let duplicate = format!("{moved}\nA preserved passage.\n");
        assert_eq!(
            reopened.citations(address, &duplicate).unwrap()[0].range,
            None
        );
        assert!(
            reopened
                .citations("file:///notes/copy.djot", source)
                .unwrap()
                .is_empty()
        );
    }
}
