use std::cell::Cell;
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};

use cambium::TextCommand;
use cambium_genet_winit_host::{Harness, Init, WindowCommands};
use knot_document::{KnotDocumentIntentV1, KnotDocumentSession};
use taproot::Selector;

use super::*;
use crate::workspace::{CommandChrome, DesktopView, desktop_view};

type Window = Harness<DesktopState, fn(&DesktopState) -> DesktopView, DesktopView>;

fn window(state: DesktopState) -> Window {
    let mut host = Harness::with_hooks(
        Init {
            state,
            logic: desktop_view as fn(&DesktopState) -> DesktopView,
            sheet: crate::desktop_sheet(),
            fonts: crate::fonts::bundled_fonts(),
            images: Vec::new(),
        },
        crate::host_hooks(),
    );
    host.layout_at(1200.0, 800.0);
    host
}

fn state(path: &Path) -> DesktopState {
    let mut state =
        DesktopState::new(KnotDocumentSession::open(path).unwrap(), WindowCommands::new());
    state.set_command_chrome(CommandChrome::PlainRow);
    state
}

fn type_text(state: &mut DesktopState, text: &str) {
    state
        .document_mut()
        .apply(KnotDocumentIntentV1::Edit(TextCommand::Insert(text.into())))
        .unwrap();
}

fn settle(host: &mut Window, path: &Path, hooks: &dyn DocumentCheckpointHooks, versions: usize) {
    let started = Instant::now();
    while hooks.versions(path).unwrap().len() < versions
        || hooks.version_status(path).as_deref() != Some("Version kept")
    {
        assert!(started.elapsed() < Duration::from_secs(30), "the version did not settle");
        std::thread::sleep(Duration::from_millis(20));
    }
    host.update(DesktopState::poll_kept_versions);
}

#[test]
fn a_document_opened_before_the_profile_unlocks_can_keep_versions_after() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().canonicalize().unwrap().join("note.md");
    std::fs::write(&path, "one\n").unwrap();
    let hooks = Arc::new(knot_versions::fixture::connected_bridge(&dir.path().join("data")));
    let ready = Rc::new(Cell::new(false));
    let asked = ready.clone();
    let mut host = window(state(&path));
    host.update(|state| {
        state.set_kept_versions(Some(KeptVersions::new(hooks.clone(), move || {
            if asked.get() { Availability::Ready(1) } else { Availability::Waiting }
        })));
    });
    let keep = Selector::role("button").with_attr("class", "knot-document-keep");
    assert!(!host.click_on(&keep), "no control while the profile is locked");
    let key = host.state().docs.focused();
    assert!(host.state().keep_unavailable(key).is_some());
    host.update(|state| type_text(state, "early "));

    ready.set(true);
    assert!(host.state().kept_versions_due());
    host.update(DesktopState::poll_kept_versions);
    assert_eq!(host.state().keep_unavailable(key), None);
    host.layout_at(1200.0, 800.0);
    assert!(host.click_on(&keep), "Keep version is offered");
    settle(&mut host, &path, &*hooks, 1);
    let id = hooks.versions(&path).unwrap()[0].0.clone();
    let kept = String::from_utf8(hooks.open_version(&id).unwrap().0).unwrap();
    assert!(kept.contains("early"), "the unsaved draft is what is kept: {kept}");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "one\n", "the file is untouched");

    host.layout_at(1200.0, 800.0);
    assert!(host.click_on(&Selector::role("button").with_attr("class", "knot-document-versions")));
    host.layout_at(1200.0, 800.0);
    assert!(host.click_on(&Selector::role("button").with_attr("class", "knot-document-version")));
}

#[test]
fn saving_and_saving_a_copy_keep_their_histories() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().canonicalize().unwrap().join("note.md");
    let copy = dir.path().canonicalize().unwrap().join("copy.md");
    std::fs::write(&path, "one\n").unwrap();
    let hooks = Arc::new(knot_versions::fixture::connected_bridge(&dir.path().join("data")));
    let mut start = state(&path);
    start.set_kept_versions(Some(KeptVersions::new(hooks.clone(), || Availability::Ready(1))));
    let mut host = window(start);
    host.update(|state| {
        type_text(state, "two ");
        state.activate_command("file.save");
    });
    settle(&mut host, &path, &*hooks, 1);
    host.update(|state| {
        let key = state.docs.focused().unwrap();
        state.save_as_for_test(&copy);
        state.keep_version(key, Default::default()).unwrap();
    });
    settle(&mut host, &copy, &*hooks, 1);
    assert_eq!(hooks.versions(&path).unwrap().len(), 1, "the original keeps its own history");
}

#[test]
fn a_file_replaced_by_another_program_can_continue_its_history() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().canonicalize().unwrap().join("note.md");
    std::fs::write(&path, "one\n").unwrap();
    let hooks = Arc::new(knot_versions::fixture::connected_bridge(&dir.path().join("data")));
    let kept = || KeptVersions::new(hooks.clone(), || Availability::Ready(1));
    let mut start = state(&path);
    start.set_kept_versions(Some(kept()));
    let mut host = window(start);
    let button = |class| Selector::role("button").with_attr("class", class);
    assert!(host.click_on(&button("knot-document-keep")));
    settle(&mut host, &path, &*hooks, 1);
    drop(host);

    let next = path.with_file_name("next.md");
    std::fs::write(&next, "from elsewhere\n").unwrap();
    std::fs::rename(&next, &path).unwrap();
    let mut start = state(&path);
    start.set_kept_versions(Some(kept()));
    let mut host = window(start);
    assert!(host.click_on(&button("knot-document-keep")));
    assert!(hooks.versions(&path).is_err(), "a replaced file is not joined silently");
    host.layout_at(1200.0, 800.0);
    assert!(host.click_on(&button("knot-document-versions")));
    host.layout_at(1200.0, 800.0);
    assert!(host.click_on(&button("knot-document-continue")));
    assert_eq!(hooks.versions(&path).unwrap().len(), 1);
}

#[test]
fn a_failed_store_says_so_and_offers_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().canonicalize().unwrap().join("note.md");
    std::fs::write(&path, "one\n").unwrap();
    let hooks = Arc::new(knot_versions::Versions::default());
    let mut state = state(&path);
    state.set_kept_versions(Some(KeptVersions::new(hooks, || {
        Availability::Failed("already open".into())
    })));
    assert!(state.message.as_deref().is_some_and(|message| message.contains("already open")));
    let key = state.docs.focused().unwrap();
    assert!(state.keep_version(key, Default::default()).is_err());
}

#[cfg(feature = "mere-retention")]
#[test]
fn knot_declares_the_keys_that_sign_versions() {
    assert_eq!(
        knot_editor::declaration::VERSION_SIGNING_LABEL,
        knot_versions::SIGNING_LABEL
    );
    assert_eq!(
        knot_editor::declaration::VERSION_SIGNING_SALT,
        knot_versions::SIGNING_SALT
    );
}
