// Copyright 2026 Mark Alan Boykin
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
// SPDX-License-Identifier: MPL-2.0

use super::*;

#[test]
fn checkpoint_reads_the_owned_baseline_not_todays_path() {
    let root = tempfile::tempdir().unwrap();
    for extension in ["djot", "md"] {
        let path = root.path().join(format!("draft.{extension}"));
        let baseline = b"# Caf\xc3\xa9\r\n";
        fs::write(&path, baseline).unwrap();
        let mut session = crate::KnotDocumentSession::open(&path).unwrap();
        let clean = session.checkpoint_source();
        assert_eq!(
            clean.baseline,
            crate::KnotDocumentCheckpointBaselineV1::SameAsWorking
        );
        let dirty = session
            .apply(crate::KnotDocumentIntentV1::Edit(TextCommand::Insert(
                "more\n".into(),
            )))
            .unwrap();
        fs::write(&path, b"external replacement").unwrap();
        let capture = session.checkpoint_source();
        assert_eq!(capture.working, dirty.text.into_bytes());
        assert_eq!(
            capture.baseline,
            crate::KnotDocumentCheckpointBaselineV1::Distinct(baseline.to_vec())
        );
        assert_eq!(fs::read(path).unwrap(), b"external replacement");
    }
}

#[test]
fn markdown_save_preserves_author_metadata_and_refuses_retired_targets() {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("field.md");
    let old = root.path().join("retired.KNOT");
    let baseline = "---\r\ntitle: Author metadata\r\n---\r\n\r\n# Note\r\n";
    fs::write(&source, baseline).unwrap();
    fs::write(&old, b"old document stays untouched").unwrap();
    let mut editor = KnotEditor::open(&source).unwrap();
    assert_eq!(editor.format(), DocumentFormat::Markdown);
    assert_eq!(editor.source(), baseline);
    editor.apply(TextCommand::Insert("Changed\r\n".into()));
    let working = editor.source().as_bytes().to_vec();
    assert!(
        working
            .windows(baseline.len())
            .any(|bytes| bytes == baseline.as_bytes())
    );
    assert_eq!(editor.save_guarded().unwrap(), SaveOutcome::Written);
    assert_eq!(fs::read(&source).unwrap(), working);
    assert!(
        matches!(editor.save_as(&old), Err(KnotEditorSaveError::Failed(ref reason)) if reason == crate::RETIRED_KNOT_FORMAT)
    );
    assert!(
        matches!(KnotEditor::open(&old), Err(ref reason) if reason == crate::RETIRED_KNOT_FORMAT)
    );
    assert_eq!(fs::read(&old).unwrap(), b"old document stays untouched");
}
