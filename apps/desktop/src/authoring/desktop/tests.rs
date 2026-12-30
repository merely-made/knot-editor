use super::*;
use cambium::TextCommand;
use knot_document::{KnotDocumentIntentV1, KnotDocumentSession};

fn desktop(root: &Path) -> DesktopState {
    let mut state = DesktopState::new(
        KnotDocumentSession::scratch("memory:tool", "one\r\ntwo\r\n"),
        cambium_genet_winit_host::WindowCommands::new(),
    );
    state.set_command_packs_root(Some(root.to_owned()));
    state
}

#[test]
#[ignore = "requires AUTHORING_COMPONENT"]
fn install_review_refresh_update_and_revoke() {
    let temp = tempfile::tempdir().unwrap();
    let file = temp.path().join("lines.wasm");
    fs::copy(std::env::var_os("AUTHORING_COMPONENT").unwrap(), &file).unwrap();
    let mut s = desktop(temp.path());
    s.editing.install(&file).unwrap();
    let row = s.editing.installs[0].clone();
    assert!(s.propose_tool(&row, Access::Selection).is_err());
    s.propose_tool(&row, Access::Document).unwrap();
    s.finish_tool(false).unwrap();
    assert_eq!(s.document().session().input().text(), "one\r\ntwo\r\n");
    s.propose_tool(&row, Access::Document).unwrap();
    s.document_mut()
        .apply(KnotDocumentIntentV1::Edit(TextCommand::Insert(
            "extra".into(),
        )))
        .unwrap();
    assert!(s.finish_tool(true).is_err());
    s.refresh_tool().unwrap();
    let review = s.editing.pending.as_ref().unwrap();
    assert_ne!(
        review.original.review().before(),
        review.refreshed.as_ref().unwrap().review().before()
    );
    s.finish_tool(true).unwrap();
    assert_eq!(s.document().session().input().text(), "one\ntwo\nextra");
    s.editing.change(&row, Some(Access::Document)).unwrap();
    let mut other = desktop(temp.path());
    let granted = other.editing.installs[0].clone();
    assert!(!granted.allows(Access::Selection));
    other.propose_tool(&granted, Access::Document).unwrap();
    assert!(other.editing.pending.is_none());
    assert_eq!(other.document().session().input().text(), "one\ntwo\n");
    other.editing.install(&file).unwrap();
    assert!(!other.editing.installs[0].allows(Access::Document));
    assert!(s.editing.authorized(&granted).is_err());
    let current = other.editing.installs[0].clone();
    fs::write(
        current.path(other.editing.root().unwrap()).unwrap(),
        b"substituted",
    )
    .unwrap();
    assert!(other.editing.authorized(&current).is_err());
}

#[test]
fn invalid_file_gets_no_admission() {
    let temp = tempfile::tempdir().unwrap();
    let file = temp.path().join("tool.wasm");
    fs::write(&file, b"not a component").unwrap();
    let mut s = desktop(temp.path());
    assert!(s.editing.install(&file).is_err());
    fs::write(&file, b"\0asm\x0d\0\x01\0").unwrap();
    assert!(s.editing.install(&file).is_err());
    assert!(s.editing.list().unwrap().is_empty());
}

#[cfg(feature = "mere-retention")]
#[test]
fn typing_in_a_local_note_carries_evidence_to_the_installed_edition() {
    use knot_editor::{KnotClipCitationIndex, KnotClipCitationRecordV1};
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("Field note.djot");
    let text = "Any quote.\n";
    fs::write(&path, text).unwrap();
    let mut s = DesktopState::new(
        KnotDocumentSession::open(&path).unwrap(),
        cambium_genet_winit_host::WindowCommands::new(),
    );
    s.set_command_packs_root(Some(root.path().to_owned()));
    let address = s.document().session().source_stamp().document;
    let index = KnotClipCitationIndex::new(root.path().join("knot-evidence"));
    index
        .record(&KnotClipCitationRecordV1 {
            document_address: address.clone(),
            revision: blake3::hash(text.as_bytes()).to_hex().to_string(),
            authored_range: 0..10,
            authored_passage: "Any quote.".into(),
            provenance: serde_json::json!({"source_url":"urn:original","evidence":[]}),
        })
        .unwrap();
    s.document_mut()
        .apply(KnotDocumentIntentV1::Edit(TextCommand::Insert(
            "new".into(),
        )))
        .unwrap();
    s.document_mut().apply(KnotDocumentIntentV1::Save).unwrap();
    let installed = fs::read_to_string(path).unwrap();
    assert_eq!(installed, "Any quote.\nnew");
    assert_eq!(
        index.citations(&address, &installed).unwrap()[0].range,
        Some(0..10)
    );
}
