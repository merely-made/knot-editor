#![cfg(feature = "mere-retention")]

use knot_document::KnotDocumentSession;
use knot_editor::{KnotClipAppend, KnotClipCitationIndex, KnotClipCitationRecordV1};
use std::{fs, path::Path, process::Command};

#[test]
#[ignore = "native window and Graphshell's line-endings guest in AUTHORING_COMPONENT"]
fn manual_location_survives_typing_and_a_refreshed_component_edit() {
    let tool = std::env::var_os("AUTHORING_COMPONENT").expect("set AUTHORING_COMPONENT");
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let note = root.join("note.djot");
    let original = KnotClipAppend::new(
        "# Alternate\n\n".into(),
        "# Compost\n\nMind the bins\n\n[Source](https://example.org/source)",
    );
    let disk = format!("Outside edit.\r\n\r\n{}", original.source);
    fs::write(&note, &disk).unwrap();
    let address = KnotDocumentSession::open(&note)
        .unwrap()
        .source_stamp()
        .document;
    let evidence = root.join("evidence");
    let index = KnotClipCitationIndex::new(evidence.clone());
    let record = KnotClipCitationRecordV1 {
        document_address: address.clone(),
        revision: original.revision(),
        authored_range: original.range.clone(),
        authored_passage: original.source[original.range.clone()].into(),
        provenance: serde_json::json!({"source_url":"https://example.org/source","evidence":[]}),
    };
    index.record(&record).unwrap();
    let before = index.citations(&address, &disk).unwrap();
    assert_eq!(before.len(), 1);
    assert!(before[0].range.is_none());

    let receipt = root.join("scenario.done");
    let scenario = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scenarios/reattach_clip.scn");
    let output = Command::new(env!("CARGO_BIN_EXE_knot"))
        .arg(&note)
        .env("APPDATA", root.join("profile"))
        .env("AUTHORING_COMPONENT", tool)
        .env("KNOT_EVIDENCE_ROOT", evidence)
        .env("KNOT_CAPTURE_DIR", root)
        .env("KNOT_SCENARIO", scenario)
        .env("KNOT_RECEIPT", &receipt)
        .env("KNOT_TEST_WIDTH", "1400")
        .env("KNOT_TEST_HEIGHT", "1000")
        .output()
        .unwrap();
    let report = fs::read_to_string(receipt).unwrap_or_default();
    assert!(
        output.status.success() && report.lines().any(|line| line == "RESULT ok"),
        "{report}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );

    // An editor edit has not saved the note. Check the actual location evidence
    // for the chosen occurrence and for the independently constructed after-image.
    assert_eq!(fs::read_to_string(note).unwrap(), disk);
    let edited = disk.replace("\r\n", "\n") + "added";
    for (source, prefix) in [
        (&disk, "Outside edit.\r\n\r\n"),
        (&edited, "Outside edit.\n\n"),
    ] {
        let rows = index.citations(&address, source).unwrap();
        assert_eq!(rows.len(), 1);
        let row = &rows[0];
        assert_eq!(row.part_id, before[0].part_id);
        assert_eq!(row.record.revision, record.revision);
        assert_eq!(row.record.authored_range, record.authored_range);
        let start = original.range.start + prefix.len();
        assert_eq!(row.range, Some(start..start + original.range.len()));
        assert_eq!(source[row.range.clone().unwrap()], record.authored_passage);
    }
}
