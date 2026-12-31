use std::{
    cell::RefCell,
    fs,
    path::Path,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicU8, Ordering},
    },
};

use cambium::{DomHandle, GenetAppRunner, Key, KeyEvent, Modifiers, PointerClick, TextCommand};
use genet_scripted_dom::ScriptedDom;
use layout_dom_api::LayoutDom;

use super::*;
use crate::{
    DocumentCheckpointHooks, KnotDocumentCheckpointBaselineV1, KnotDocumentCheckpointSourceV1,
    KnotDocumentIntentErrorV1, KnotDocumentIntentV1, KnotDocumentRefusalV1,
    KnotDocumentSaveOutcomeV1, KnotDocumentSession, knot_document_view,
};

const LIVE: &str = "# Live draft\r\n";
const KEPT: &str = "# Kept 🍂\n";

#[derive(Default)]
struct Host {
    lock: AtomicU8,
    completion: AtomicU8,
    initial: Option<Vec<u8>>,
}

impl DocumentCheckpointHooks for Host {
    fn initial_draft_facets(&self, _: &Path) -> Result<Option<Vec<u8>>, String> {
        Ok(self.initial.clone())
    }

    fn prepare_save(
        &self,
        _: &Path,
        source: KnotDocumentCheckpointSourceV1,
    ) -> Result<String, String> {
        assert_eq!(source.draft_facets, Some(vec![42]));
        assert_eq!(source.saved_facets, self.initial);
        assert!(source.draft_facets_dirty);
        Ok("save-ticket".into())
    }

    fn finish_save(&self, _: &str, written: bool) -> Result<String, String> {
        assert!(written);
        Ok(if self.history_available() {
            "Saved, keeping version"
        } else {
            "Saved, version not kept"
        }
        .into())
    }

    fn saved_draft_facets(&self, _: &str) -> Option<bool> {
        match self.completion.load(Ordering::SeqCst) {
            0 => None,
            1 => Some(true),
            _ => Some(false),
        }
    }

    fn keep(
        &self,
        _: &Path,
        _: KnotDocumentCheckpointSourceV1,
        reason: &str,
    ) -> Result<String, String> {
        assert_eq!(reason, "dirty-close");
        Ok("Keeping version".into())
    }

    fn versions(&self, _: &Path) -> Result<Vec<(String, String)>, String> {
        Ok(vec![("id".into(), "Kept revision".into())])
    }

    fn open_version(&self, id: &str) -> Result<(Vec<u8>, String), String> {
        assert_eq!(id, "id");
        Ok((KEPT.as_bytes().to_vec(), "Owned context".into()))
    }

    fn review_version(
        &self,
        id: &str,
        _: &Path,
        source: KnotDocumentCheckpointSourceV1,
    ) -> Result<(String, Option<String>), String> {
        assert_eq!(id, "id");
        assert_eq!(source.working, LIVE.as_bytes());
        assert_eq!(
            source.baseline,
            KnotDocumentCheckpointBaselineV1::SameAsWorking
        );
        Ok((
            "Source and owned facets will change".into(),
            Some("guard".into()),
        ))
    }

    fn restore_version(
        &self,
        id: &str,
        _: &Path,
        source: KnotDocumentCheckpointSourceV1,
        guard: &str,
    ) -> Result<(String, Option<Vec<u8>>), String> {
        assert_eq!(id, "id");
        assert_eq!(guard, "guard");
        assert_eq!(source.working, LIVE.as_bytes());
        if self.lock.load(Ordering::SeqCst) == 2 {
            self.lock.store(3, Ordering::SeqCst);
        }
        Ok((KEPT.into(), Some(vec![42])))
    }

    fn history_generation(&self) -> u64 {
        u64::from(self.lock.load(Ordering::SeqCst))
    }

    fn history_available(&self) -> bool {
        self.history_generation() % 2 == 0
    }
}

fn file_surface(path: &Path, host: Arc<Host>) -> KnotDocumentSurfaceState {
    fs::write(path, LIVE).unwrap();
    KnotDocumentSurfaceState::new(KnotDocumentSession::open(path).unwrap())
        .with_checkpoint_hooks(host)
}

#[test]
fn embedded_history_buttons_restore_then_keyboard_undo_and_redo_without_writing() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("note.djot");
    let state = file_surface(&path, Arc::new(Host::default()));
    let dom: DomHandle = Rc::new(RefCell::new(ScriptedDom::new()));
    type Runner = GenetAppRunner<
        KnotDocumentSurfaceState,
        fn(&KnotDocumentSurfaceState) -> crate::KnotDocumentView,
        crate::KnotDocumentView,
    >;
    let mut runner: Runner = GenetAppRunner::new(dom.clone(), knot_document_view, state);

    fn click(runner: &mut Runner, dom: &DomHandle, class: &str) {
        let node = {
            let dom = dom.borrow();
            dom.all_with_class(dom.document(), class)[0]
        };
        runner.dispatch_click(node, PointerClick::at((1., 1.)));
    }

    click(&mut runner, &dom, "knot-document-versions");
    click(&mut runner, &dom, "knot-document-version");
    assert!(
        dom.borrow()
            .all_with_class(dom.borrow().document(), "knot-document-restore")
            .is_empty()
    );
    click(&mut runner, &dom, "knot-document-compare");
    click(&mut runner, &dom, "knot-document-restore");

    let restored = runner.state().session().checkpoint_source();
    assert_eq!(restored.working, KEPT.as_bytes());
    assert_eq!(restored.draft_facets, Some(vec![42]));
    assert_eq!(
        restored.baseline,
        KnotDocumentCheckpointBaselineV1::Distinct(LIVE.as_bytes().to_vec())
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), LIVE);

    let field = {
        fn editable_field(
            dom: &ScriptedDom,
            node: genet_scripted_dom::NodeId,
        ) -> Option<genet_scripted_dom::NodeId> {
            if dom
                .attributes(node)
                .any(|attr| &*attr.name.local == "data-cambium-text-value")
            {
                return Some(node);
            }
            dom.dom_children(node)
                .find_map(|child| editable_field(dom, child))
        }
        let dom = dom.borrow();
        let body = dom.all_with_class(dom.document(), "knot-document-body")[0];
        editable_field(&dom, body).unwrap()
    };
    runner.set_focus(Some(field));
    runner.dispatch_key(KeyEvent::with_mods(
        Key::Character("z".into()),
        Modifiers {
            ctrl: true,
            ..Modifiers::default()
        },
    ));
    assert_eq!(runner.state().session().input().text(), LIVE);
    assert_eq!(runner.state().session().draft_facets(), None);
    assert!(!runner.state().snapshot().dirty);
    runner.dispatch_key(KeyEvent::with_mods(
        Key::Character("y".into()),
        Modifiers {
            ctrl: true,
            ..Modifiers::default()
        },
    ));
    assert!(runner.state().snapshot().dirty);
    assert_eq!(runner.state().session().input().text(), KEPT);
    assert_eq!(runner.state().session().draft_facets(), Some(vec![42]));
    assert_eq!(fs::read_to_string(path).unwrap(), LIVE);

    let before = runner.state().session().source_stamp();
    runner.dispatch_key(KeyEvent::new(Key::Character("additional".into())));
    assert_eq!(runner.state().changes_since(&before).len(), 1);
    runner.dispatch_key(KeyEvent::with_mods(
        Key::Character("z".into()),
        Modifiers {
            ctrl: true,
            ..Modifiers::default()
        },
    ));
    assert_eq!(runner.state().session().input().text(), KEPT);
    assert_eq!(runner.state().session().draft_facets(), Some(vec![42]));
}

fn opened(state: &mut KnotDocumentSurfaceState, generation: u64) {
    state.history.generation = Some(generation);
    state.history.source_path = state.session().source_path().map(Path::to_owned);
    state.history.document_instance = Some(state.session().source_version.instance());
    state.history.opened = Some(OpenedVersion {
        id: "id".into(),
        label: "Kept revision".into(),
        source: KEPT.as_bytes().to_vec(),
        context: "Owned context".into(),
        comparison: None,
        review: None,
    });
    compare_opened(state);
}

#[test]
fn stale_review_and_a_lock_during_restore_never_apply_the_draft() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("note.md");
    let host = Arc::new(Host::default());
    let mut state = file_surface(&path, host.clone());

    opened(&mut state, 0);
    state
        .apply(KnotDocumentIntentV1::Edit(TextCommand::Insert("!".into())))
        .unwrap();
    assert!(
        restore_opened(&mut state)
            .unwrap_err()
            .contains("draft changed")
    );
    assert!(state.history.opened.as_ref().unwrap().review.is_none());
    state
        .apply(KnotDocumentIntentV1::Edit(TextCommand::Undo))
        .unwrap();

    opened(&mut state, 0);
    state
        .session_mut()
        .input_mut()
        .unwrap()
        .set_preedit("unfinished");
    assert!(
        restore_opened(&mut state)
            .unwrap_err()
            .contains("composition")
    );
    assert!(state.session().input().composition().is_some());
    state.session_mut().input_mut().unwrap().clear_preedit();

    host.lock.store(2, Ordering::SeqCst);
    opened(&mut state, 2);
    assert!(
        restore_opened(&mut state)
            .unwrap_err()
            .contains("unavailable")
    );
    assert_eq!(state.session().input().text(), LIVE);
    assert_eq!(state.session().draft_facets(), None);
    assert!(!state.history.is_open());
    assert_eq!(fs::read_to_string(path).unwrap(), LIVE);
}

#[test]
fn read_only_document_rejects_even_a_facet_only_restore() {
    let mut session = KnotDocumentSession::read_only("test:read-only", LIVE);
    let before = session.snapshot();
    assert!(session.restore_draft(LIVE.into(), Some(vec![42])).is_err());
    assert_eq!(session.snapshot(), before);
    assert_eq!(session.draft_facets(), None);
}

#[test]
fn reopened_owner_facets_supply_the_save_guard_and_survive_a_stale_publication() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("note.md");
    let host = Arc::new(Host {
        initial: Some(vec![7]),
        ..Host::default()
    });
    let mut state = file_surface(&path, host.clone());
    let clean = state.session().checkpoint_source();
    assert_eq!(clean.saved_facets, Some(vec![7]));
    assert_eq!(clean.saved_facets, clean.draft_facets);
    assert!(!state.snapshot().dirty);
    assert!(!state.session().input().can_undo());

    state
        .session_mut()
        .restore_draft(LIVE.into(), Some(vec![42]))
        .unwrap();
    host.completion.store(2, Ordering::SeqCst);
    let saved = state.apply(KnotDocumentIntentV1::Save).unwrap();
    assert_eq!(
        saved.last_save_outcome,
        Some(KnotDocumentSaveOutcomeV1::Unchanged)
    );
    assert!(saved.dirty);
    assert_eq!(
        state.session().checkpoint_source().saved_facets,
        Some(vec![7])
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), LIVE);
    state
        .apply(KnotDocumentIntentV1::Edit(TextCommand::Undo))
        .unwrap();
    assert_eq!(state.session().draft_facets(), Some(vec![7]));
    assert!(!state.snapshot().dirty);
}

#[test]
fn save_accepts_only_the_submitted_facets_after_a_durable_response() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("note.md");
    let host = Arc::new(Host::default());
    let mut state = file_surface(&path, host.clone());
    state
        .session_mut()
        .restore_draft(KEPT.into(), Some(vec![42]))
        .unwrap();
    assert!(state.apply(KnotDocumentIntentV1::Save).unwrap().dirty);
    assert_eq!(fs::read_to_string(&path).unwrap(), KEPT);
    state
        .session_mut()
        .restore_draft(KEPT.into(), Some(vec![43]))
        .unwrap();

    host.completion.store(1, Ordering::SeqCst);
    state.poll_checkpoints();
    assert!(state.snapshot().dirty);
    assert_eq!(state.session().draft_facets(), Some(vec![43]));
    state
        .apply(KnotDocumentIntentV1::Edit(TextCommand::Undo))
        .unwrap();
    assert!(!state.snapshot().dirty);
    assert_eq!(state.session().draft_facets(), Some(vec![42]));
}

#[test]
fn locked_save_keeps_restored_facets_dirty_and_unchanged_text_still_checks_disk() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("note.md");
    let host = Arc::new(Host::default());
    let mut state = file_surface(&path, host.clone());
    state
        .session_mut()
        .restore_draft(KEPT.into(), Some(vec![42]))
        .unwrap();
    host.lock.store(1, Ordering::SeqCst);
    host.completion.store(2, Ordering::SeqCst);
    let saved = state.apply(KnotDocumentIntentV1::Save).unwrap();
    assert_eq!(
        saved.last_save_outcome,
        Some(KnotDocumentSaveOutcomeV1::Written)
    );
    assert!(saved.dirty);
    assert_eq!(fs::read_to_string(&path).unwrap(), KEPT);

    fs::write(&path, "external change").unwrap();
    assert_eq!(
        state.session_mut().apply(KnotDocumentIntentV1::Save),
        Err(KnotDocumentIntentErrorV1::Refused(
            KnotDocumentRefusalV1::ExternalChange
        ))
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), "external change");
}
