// Copyright 2026 Mark Alan Boykin
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
// SPDX-License-Identifier: MPL-2.0

use std::fs;

use cambium::{CaretAffinity, CaretPosition};
use tempfile::tempdir;

use super::*;

#[test]
fn scroll_save_preserves_native_source_and_rejects_implicit_conversion() {
    let temp = tempdir().unwrap();
    let path = temp.path().join("native.scroll");
    let source = "# Café\r\n=> /about.scroll About [+Citation]\r\n\r\n";
    fs::write(&path, source).unwrap();
    let mut editor = KnotEditor::open(&path).unwrap();
    assert_eq!(editor.format(), DocumentFormat::Scroll);
    assert_eq!(editor.source(), source);
    assert_eq!(editor.save().unwrap(), SaveOutcome::Unchanged);
    editor.apply(TextCommand::SelectAll);
    let edited = format!("{source}* Native _text_\r\n");
    editor.apply(TextCommand::Insert(edited.clone()));
    editor.save().unwrap();
    assert_eq!(fs::read(&path).unwrap(), edited.as_bytes());
    assert!(editor.save_as(temp.path().join("converted.djot")).is_err());
    assert!(!temp.path().join("converted.djot").exists());
    fs::write(&path, "external").unwrap();
    editor.apply(TextCommand::Insert("later".into()));
    assert_eq!(
        editor.save_guarded(),
        Err(KnotEditorSaveError::ExternalChange)
    );
}

#[test]
fn gemtext_and_micron_save_exact_source_and_refuse_conversion() {
    let temp = tempdir().unwrap();
    for (name, other, source, format) in [
        (
            "capsule.gmi",
            "converted.djot",
            "# Café\r\n=> /about About\r\n",
            DocumentFormat::Gemtext,
        ),
        (
            "page.mu",
            "converted.gmi",
            "# Micron\r\n[[/about|About]]\r\n",
            DocumentFormat::Micron,
        ),
    ] {
        let path = temp.path().join(name);
        fs::write(&path, source).unwrap();
        let mut editor = KnotEditor::open(&path).unwrap();
        assert_eq!(editor.format(), format);
        editor.apply(TextCommand::SelectAll);
        let edited = format!("{source}\r\nNative bytes stay source-first.\r\n");
        editor.apply(TextCommand::Insert(edited.clone()));
        assert_eq!(editor.save().unwrap(), SaveOutcome::Written);
        assert_eq!(fs::read(&path).unwrap(), edited.as_bytes());
        assert!(editor.save_as(temp.path().join(other)).is_err());
        assert!(!temp.path().join(other).exists());
    }
}

#[test]
fn djot_cannot_be_relabelled_as_a_native_protocol_file() {
    let temp = tempdir().unwrap();
    let path = temp.path().join("note.djot");
    let target = temp.path().join("capsule.gmi");
    fs::write(&path, "# Note\n").unwrap();
    let mut editor = KnotEditor::open(&path).unwrap();
    editor.apply(TextCommand::Insert("body\n".into()));
    assert!(editor.save_as(&target).is_err());
    assert!(!target.exists());
    assert_eq!(fs::read_to_string(&path).unwrap(), "# Note\n");
}

#[cfg(feature = "engine")]
#[test]
fn gemtext_preview_uses_the_native_engine_without_rewriting_source() {
    let temp = tempdir().unwrap();
    let path = temp.path().join("capsule.gmi");
    let source = "# Capsule\r\n\r\n=> /next Next\r\n";
    fs::write(&path, source).unwrap();
    let editor = KnotEditor::open(&path).unwrap();
    let preview = editor.preview().unwrap();
    assert_eq!(
        preview.provenance.source_kind.as_deref(),
        Some("nematic.gemtext")
    );
    assert_eq!(preview.outgoing_links(), vec!["/next"]);
    assert_eq!(fs::read(&path).unwrap(), source.as_bytes());
}

#[cfg(feature = "engine")]
#[test]
fn micron_preview_uses_the_native_engine_without_rewriting_source() {
    let temp = tempdir().unwrap();
    let path = temp.path().join("page.mu");
    let source = ">Heading\n---\nplain\n`[Next`:/page/next.mu]\n";
    fs::write(&path, source).unwrap();
    let editor = KnotEditor::open(&path).unwrap();
    let preview = editor.preview().unwrap();
    assert_eq!(
        preview.provenance.source_kind.as_deref(),
        Some("nematic.micron")
    );
    assert!(preview.content_type.is_empty());
    assert_eq!(
        preview.outgoing_links(),
        vec![":/page/next.mu"],
        "the preview retains same-node aliases for the site authority"
    );
    assert!(preview.diagnostics.iter().any(|diagnostic| matches!(
        diagnostic,
        inker::DocumentDiagnostic::UnsupportedConstruct(_)
    )));
    assert_eq!(fs::read(&path).unwrap(), source.as_bytes());
}

#[cfg(feature = "engine")]
#[test]
fn scroll_preview_uses_native_engine_and_retains_relations() {
    let temp = tempdir().unwrap();
    let path = temp.path().join("native.scroll");
    fs::write(&path, "##### Deep\n=> /other.scroll Evidence [-Citation]\n").unwrap();
    let editor = KnotEditor::open(path).unwrap();
    let preview = editor.preview().unwrap();
    assert_eq!(
        preview.provenance.source_kind.as_deref(),
        Some("nematic.scroll")
    );
    assert!(matches!(
        preview.blocks[0],
        inker::Block::Heading { level: 5, .. }
    ));
    assert!(
        matches!(&preview.blocks[1], inker::Block::Paragraph { spans }
        if matches!(&spans[0], inker::InlineSpan::Link { predicate: Some(p), .. } if p == "-Citation"))
    );
}

#[cfg(feature = "engine")]
#[test]
fn commands_drive_the_one_source_used_by_every_readout() {
    let mut editor = KnotEditor::scratch("memory:note", "# One\n");
    assert_eq!(editor.outline().len(), 1);

    let outcome = editor.apply(TextCommand::Insert("\n## Two\n".into()));
    assert_eq!(
        outcome,
        EditOutcome {
            state_changed: true,
            source_changed: true,
        }
    );
    assert_eq!(editor.outline().len(), 2);
    assert!(!editor.highlights().is_empty());
    assert!(!editor.preview().unwrap().blocks.is_empty());

    editor.apply(TextCommand::Undo);
    assert_eq!(editor.source(), "# One\n");
    assert_eq!(editor.outline().len(), 1);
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

#[cfg(feature = "engine")]
#[test]
fn ime_preedit_is_not_committed_or_fed_to_the_readout() {
    let mut editor = KnotEditor::scratch("memory:note", "# One\n");
    let before = editor.preview().unwrap();
    let outcome = editor.apply(TextCommand::SetComposition {
        text: "仮".into(),
        selection: Some((3, 3)),
    });
    assert!(outcome.state_changed);
    assert!(!outcome.source_changed);
    assert_eq!(editor.source(), "# One\n");
    assert_eq!(editor.preview().unwrap(), before);
    assert_eq!(editor.input().render_text(), "# One\n仮");
}

#[test]
fn committed_commands_write_back_to_the_native_file() {
    let temp = tempdir().unwrap();
    let path = temp.path().join("note.djot");
    fs::write(&path, "# One\n").unwrap();
    let mut editor = KnotEditor::open(&path).unwrap();
    editor.apply(TextCommand::Insert("\n## Two\n".into()));
    assert!(editor.is_dirty());
    assert_eq!(editor.save().unwrap(), SaveOutcome::Written);
    assert_eq!(editor.save().unwrap(), SaveOutcome::Unchanged);
    assert_eq!(fs::read_to_string(path).unwrap(), "# One\n\n## Two\n");
}
