use std::{cell::RefCell, path::Path, rc::Rc};

#[cfg(feature = "highlight")]
use cambium::{Key, KeyEvent, Modifiers};
use genet_scripted_dom::ScriptedDom;
use layout_dom_api::LayoutDom;

use super::*;
use crate::KnotDocumentCheckpointSourceV1;

#[test]
fn guarded_save_stages_the_exact_source_before_the_native_write() {
    use crate::KnotDocumentCheckpointBaselineV1;

    struct SaveProbe {
        path: std::path::PathBuf,
        initial: Vec<u8>,
        working: Vec<u8>,
        stage: std::sync::Mutex<Vec<&'static str>>,
    }

    impl DocumentCheckpointHooks for SaveProbe {
        fn prepare_save(
            &self,
            path: &Path,
            source: KnotDocumentCheckpointSourceV1,
        ) -> Result<String, String> {
            assert_eq!(path, self.path.canonicalize().unwrap());
            assert_eq!(std::fs::read(path).unwrap(), self.initial);
            assert_eq!(source.working, self.working);
            assert_eq!(
                source.baseline,
                KnotDocumentCheckpointBaselineV1::Distinct(self.initial.clone())
            );
            self.stage.lock().unwrap().push("prepared");
            Ok("capture-ticket".into())
        }

        fn finish_save(&self, ticket: &str, written: bool) -> Result<String, String> {
            assert_eq!(ticket, "capture-ticket");
            assert!(written);
            assert_eq!(std::fs::read(&self.path).unwrap(), self.working);
            self.stage.lock().unwrap().push("acknowledged");
            Ok("Saved, keeping version".into())
        }

        fn keep(
            &self,
            _path: &Path,
            _source: KnotDocumentCheckpointSourceV1,
            _reason: &str,
        ) -> Result<String, String> {
            panic!("the distinct manual Keep hook is not part of save")
        }
    }

    let temporary = tempfile::tempdir().unwrap();
    let path = temporary.path().join("note.md");
    let initial = b"# Author note\r\n".to_vec();
    std::fs::write(&path, &initial).unwrap();
    let mut session = KnotDocumentSession::open(&path).unwrap();
    let dirty = session
        .apply(KnotDocumentIntentV1::Edit(cambium::TextCommand::Insert(
            "draft\n".into(),
        )))
        .unwrap();
    let probe = Arc::new(SaveProbe {
        path,
        initial,
        working: dirty.text.into_bytes(),
        stage: Default::default(),
    });
    let mut surface = KnotDocumentSurfaceState::new(session).with_checkpoint_hooks(probe.clone());
    assert!(!surface.apply(KnotDocumentIntentV1::Save).unwrap().dirty);
    assert_eq!(*probe.stage.lock().unwrap(), ["prepared", "acknowledged"]);
}

fn editable_field(
    dom: &ScriptedDom,
    node: genet_scripted_dom::NodeId,
) -> Option<genet_scripted_dom::NodeId> {
    if dom
        .attributes(node)
        .any(|attribute| &*attribute.name.local == "data-cambium-text-value")
    {
        return Some(node);
    }
    dom.dom_children(node)
        .find_map(|child| editable_field(dom, child))
}

#[cfg(feature = "highlight")]
fn descendant_text(dom: &ScriptedDom, node: genet_scripted_dom::NodeId) -> String {
    dom.text(node).unwrap_or_default().to_owned()
        + &dom
            .dom_children(node)
            .map(|child| descendant_text(dom, child))
            .collect::<String>()
}
#[test]
fn state_uses_the_session_input_as_the_component_buffer() {
    let mut state =
        KnotDocumentSurfaceState::new(KnotDocumentSession::scratch("memory:test", "hello"));
    let first = state.session().input() as *const TextInput;
    let second = state.input_mut_for_editable_view() as *mut TextInput;
    assert_eq!(first, second.cast_const());
}

#[test]
fn note_highlighting_is_limited_to_djot() {
    assert!(uses_note_highlighting(true, DocumentFormat::Djot));
    assert!(!uses_note_highlighting(true, DocumentFormat::Markdown));
    assert!(!uses_note_highlighting(true, DocumentFormat::Json));
    assert!(!uses_note_highlighting(false, DocumentFormat::Djot));
}

#[test]
fn read_only_posture_has_explicit_visible_labels() {
    let snapshot = KnotDocumentSession::read_only("memory:test", "hello").snapshot();
    assert_eq!(
        knot_document_posture_label(snapshot.write_posture),
        "read-only"
    );
    assert_eq!(
        save_outcome_label(&KnotDocumentSnapshotV1 {
            refusal: Some(crate::KnotDocumentRefusalV1::ReadOnly),
            last_save_outcome: Some(crate::KnotDocumentSaveOutcomeV1::Refused),
            ..snapshot
        }),
        "Save: refused: this document is read-only"
    );
}

#[test]
fn read_only_view_has_no_editable_textbox_or_save_button() {
    let dom: DomHandle = Rc::new(RefCell::new(ScriptedDom::new()));
    let state =
        KnotDocumentSurfaceState::new(KnotDocumentSession::read_only("memory:field", "# Field\n"));
    let runner = GenetAppRunner::new(dom.clone(), knot_document_view, state);
    let rendered = dom.borrow();
    let body = rendered
        .all_with_class(rendered.document(), "knot-document-read-only")
        .into_iter()
        .next()
        .expect("read-only body");
    assert_eq!(
        rendered
            .element_name(body)
            .map(|name| name.local.to_string()),
        Some("div".to_owned())
    );
    assert!(
        editable_field(&rendered, runner.root()).is_none(),
        "a read-only document must not retain an editable text control"
    );
    assert!(
        rendered
            .all_with_class(rendered.document(), "knot-document-save")
            .is_empty(),
        "a read-only document must not render a save button"
    );
}

#[test]
fn the_name_of_the_text_is_on_the_field_that_takes_the_keys() {
    let dom: DomHandle = Rc::new(RefCell::new(ScriptedDom::new()));
    let state = KnotDocumentSurfaceState::new(KnotDocumentSession::scratch("memory:name", "Text"));
    let runner = GenetAppRunner::new(dom.clone(), knot_document_view, state);
    let rendered = dom.borrow();
    let field = editable_field(&rendered, runner.root()).expect("the text");
    let said = |node, name| {
        let mut attributes = rendered.attributes(node);
        let attribute = attributes.find(|attribute| &*attribute.name.local == name);
        attribute.map(|attribute| attribute.value.to_owned())
    };
    assert_eq!(said(field, "role").as_deref(), Some("textbox"));
    assert_eq!(said(field, "aria-label").as_deref(), Some("Document text"));
    assert!(runner.focusables().contains(&field));
    let around = rendered.parent(field).expect("the body");
    assert_eq!(
        said(around, "role"),
        None,
        "one text field, and not one in another"
    );
}

#[test]
fn host_owned_status_leaves_the_row_and_save_to_the_host() {
    for (status, shown) in [
        (KnotDocumentStatus::Embedded, true),
        (KnotDocumentStatus::HostOwned, false),
    ] {
        let dom: DomHandle = Rc::new(RefCell::new(ScriptedDom::new()));
        let state = KnotDocumentSurfaceState::new(KnotDocumentSession::scratch(
            "memory:status",
            "# Status\n",
        ));
        let runner = GenetAppRunner::new(
            dom.clone(),
            move |state: &KnotDocumentSurfaceState| {
                knot_document_view_with_status(state, false, status)
            },
            state,
        );
        let rendered = dom.borrow();
        let count = |class: &str| rendered.all_with_class(rendered.document(), class).len();
        assert_eq!(
            count("knot-document-status") == 1,
            shown,
            "{status:?}: status row"
        );
        assert_eq!(count("knot-document-save") == 1, shown, "{status:?}: Save");
        assert!(
            editable_field(&rendered, runner.root()).is_some(),
            "{status:?}: the text stays editable"
        );
    }
}

#[cfg(feature = "highlight")]
#[test]
fn highlighted_read_only_view_remains_a_plain_immutable_projection() {
    let dom: DomHandle = Rc::new(RefCell::new(ScriptedDom::new()));
    let state = KnotDocumentSurfaceState::new(KnotDocumentSession::read_only(
        "memory:highlighted-read-only",
        "# Field\n",
    ));
    let runner = GenetAppRunner::new(
        dom.clone(),
        |state| knot_document_view_with_highlighting(state, true),
        state,
    );
    let rendered = dom.borrow();
    assert!(editable_field(&rendered, runner.root()).is_none());
    assert!(
        rendered
            .all_with_class(rendered.document(), "knot-document-save")
            .is_empty()
    );
    assert!(
        rendered
            .all_with_class(rendered.document(), "syntax-heading")
            .is_empty()
    );
}

#[cfg(feature = "highlight")]
#[test]
fn highlighted_djot_renders_syntax_spans_and_keeps_the_session_buffer_for_unicode_undo() {
    let dom: DomHandle = Rc::new(RefCell::new(ScriptedDom::new()));
    let state = KnotDocumentSurfaceState::new(KnotDocumentSession::scratch(
        "memory:highlighted-field",
        "# caf\u{e9}\n",
    ));
    let mut runner = GenetAppRunner::new(
        dom.clone(),
        |state| knot_document_view_with_highlighting(state, true),
        state,
    );

    let rendered = dom.borrow();
    let heading = rendered
        .all_with_class(rendered.document(), "syntax-heading")
        .into_iter()
        .next()
        .expect("highlighted Djot heading");
    assert!(!descendant_text(&rendered, heading).is_empty());
    let textarea = editable_field(&rendered, runner.root()).expect("highlighted editable textarea");
    assert_eq!(descendant_text(&rendered, textarea), "# caf\u{e9}\n");
    drop(rendered);

    let buffer = runner.state().session().input() as *const TextInput;
    runner.set_focus(Some(textarea));
    runner.dispatch_key(KeyEvent::new(Key::Character(
        "\u{1f469}\u{200d}\u{1f680}".into(),
    )));
    assert_eq!(
        runner.state().snapshot().text,
        "# caf\u{e9}\n\u{1f469}\u{200d}\u{1f680}"
    );
    runner.dispatch_key(KeyEvent::with_mods(
        Key::Character("z".into()),
        Modifiers {
            ctrl: true,
            ..Modifiers::default()
        },
    ));
    assert_eq!(runner.state().snapshot().text, "# caf\u{e9}\n");
    assert_eq!(buffer, runner.state().session().input() as *const TextInput);
}

#[cfg(feature = "highlight")]
#[test]
fn markdown_eval_fences_keep_lua_highlighting_without_interpreting_the_source() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("native.md");
    let source = "# Markdown\n\n```lua eval\nreturn 42\n```\n";
    std::fs::write(&path, source).unwrap();
    let dom: DomHandle = Rc::new(RefCell::new(ScriptedDom::new()));
    let state = KnotDocumentSurfaceState::new(KnotDocumentSession::open(&path).unwrap());
    let runner = GenetAppRunner::new(
        dom.clone(),
        |state| knot_document_view_with_highlighting(state, true),
        state,
    );
    let rendered = dom.borrow();
    let keyword = rendered
        .all_with_class(rendered.document(), "syntax-keyword")
        .into_iter()
        .next()
        .expect("Lua keyword in the native Markdown fence");
    assert_eq!(descendant_text(&rendered, keyword), "return");
    assert_eq!(runner.state().snapshot().text, source);
}

#[cfg(feature = "highlight")]
#[test]
fn disabled_highlighting_keeps_djot_as_plain_textarea() {
    let dom: DomHandle = Rc::new(RefCell::new(ScriptedDom::new()));
    let state = KnotDocumentSurfaceState::new(KnotDocumentSession::scratch(
        "memory:plain-field",
        "# Heading\n",
    ));
    let _runner = GenetAppRunner::new(
        dom.clone(),
        |state| knot_document_view_with_highlighting(state, false),
        state,
    );
    let rendered = dom.borrow();
    assert!(
        rendered
            .all_with_class(rendered.document(), "syntax-heading")
            .is_empty()
    );
}
