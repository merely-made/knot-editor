use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use cambium::{CommandItem, TextCommand};
use cambium_genet_winit_host::WindowCommands;
use knot_document::{DocumentCheckpointHooks, KnotDocumentIntentV1, KnotDocumentSession};

use super::*;

const SOURCE: &str = "She said \"hi\" and \"bye\" and \"so\".\n";
const CURLY: &str = "She said \u{201c}hi\u{201d} and \u{201c}bye\u{201d} and \u{201c}so\u{201d}.\n";
const EDIT: &str = "knot.source.edit";

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/command-packs")
}

fn copy_fixture(name: &str, to: &Path) -> PathBuf {
    let root = to.join(name);
    fs::create_dir_all(&root).unwrap();
    for entry in fs::read_dir(fixtures().join(name)).unwrap().flatten() {
        fs::copy(entry.path(), root.join(entry.file_name())).unwrap();
    }
    root
}

fn write_pack(to: &Path, id: &str, grants: &str, lua: &str) -> PathBuf {
    let root = to.join(id);
    fs::create_dir_all(&root).unwrap();
    fs::write(
        root.join("mod.toml"),
        format!(
            "abi = 1\nmod_id = \"{id}\"\nmod_type = \"lua\"\n[grants]\n{grants}\n\
             [[contributes]]\nkind = \"command\"\nid = \"{id}:run\"\nlabel = \"Run {id}\"\n\
             effect = \"DomainTruth\"\nsource = \"run.lua\"\ntargets = [\"knot\"]\n"
        ),
    )
    .unwrap();
    fs::write(root.join("run.lua"), lua).unwrap();
    root
}

struct Fixture {
    dir: tempfile::TempDir,
    path: PathBuf,
    state: DesktopState,
}

fn fixture() -> Fixture {
    fixture_with(KnotDocumentSession::open)
}

fn fixture_with(open: fn(PathBuf) -> Result<KnotDocumentSession, String>) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("quotes.djot");
    fs::write(&path, SOURCE).unwrap();
    let mut state = DesktopState::new(open(path.clone()).unwrap(), WindowCommands::new());
    state.set_command_packs_root(Some(dir.path().join("data")));
    Fixture { dir, path, state }
}

impl Fixture {
    fn install(&mut self, root: &Path, level: Level) {
        self.state.install_command_pack_from(root, level);
        let message = self.state.message.clone().unwrap_or_default();
        assert!(message.starts_with("Installed"), "{message}");
    }

    fn text(&self) -> String {
        self.state.document().session().input().text().to_owned()
    }

    fn message(&self) -> String {
        self.state.message.clone().unwrap_or_default()
    }

    fn packs_group(&self) -> Option<CommandItem> {
        crate::workspace::commands::groups(&self.state)
            .into_iter()
            .find(|group| group.id == "group.packs")
    }
}

#[test]
fn a_granted_pack_edits_three_ranges_as_one_undo_step() {
    let mut f = fixture();
    let root = copy_fixture("typographer", f.dir.path());
    f.install(&root, Level::Conformant);
    let group = f.packs_group().expect("a Packs group");
    assert_eq!(group.children[0].id, "typographer:quotes");
    assert_eq!(group.children[0].label, "Typographer: curly quotes");
    assert!(!group.children[0].disabled);

    f.state.activate_command("typographer:quotes");
    assert_eq!(f.text(), CURLY);
    assert_eq!(
        f.message(),
        "Typographer · Typographer: curly quotes: 6 edits. Undo reverts them."
    );
    assert_eq!(fs::read_to_string(&f.path).unwrap(), SOURCE);

    f.state.activate_command("edit.undo");
    assert_eq!(f.text().as_bytes(), SOURCE.as_bytes());
    assert_eq!(fs::read_to_string(&f.path).unwrap(), SOURCE);
    f.state.activate_command("edit.redo");
    assert_eq!(f.text(), CURLY);
    f.state.activate_command("file.save");
    assert_eq!(fs::read_to_string(&f.path).unwrap(), CURLY);
}

#[test]
fn a_macro_keeps_the_unsaved_draft_once_before_the_batch_without_writing_the_file() {
    let mut f = fixture();
    let root = copy_fixture("typographer", f.dir.path());
    f.install(&root, Level::Conformant);
    let path = f.path.canonicalize().unwrap();
    let hooks = Arc::new(knot_versions::fixture::connected_bridge(
        &f.dir.path().join("history"),
    ));
    f.state
        .document_mut()
        .attach_checkpoint_hooks(hooks.clone());
    f.state
        .document_mut()
        .apply(KnotDocumentIntentV1::Edit(TextCommand::Insert(
            "Draft: ".into(),
        )))
        .unwrap();
    let draft = f.text();
    assert_ne!(draft, SOURCE);

    f.state.activate_command("typographer:quotes");
    assert_eq!(f.text(), draft.replace(SOURCE, CURLY));
    let start = Instant::now();
    while hooks.version_status(&path).as_deref() != Some("Version kept") {
        assert!(
            start.elapsed() < Duration::from_secs(30),
            "pre-macro version did not settle: {:?}",
            hooks.version_status(&path)
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    let versions = hooks.versions(&path).unwrap();
    assert_eq!(versions.len(), 1);
    assert!(versions[0].1.contains("BeforeMacro"), "{versions:?}");
    assert_eq!(
        hooks.open_version(&versions[0].0).unwrap().0,
        draft.as_bytes()
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), SOURCE);
    f.state.activate_command("edit.undo");
    assert_eq!(f.text(), draft);
    f.state.activate_command("edit.undo");
    assert_eq!(f.text(), SOURCE);
}

#[test]
fn only_an_admitted_text_change_requests_automatic_macro_history() {
    use knot_document::KnotDocumentCheckpointSourceV1 as Snapshot;
    use std::sync::Mutex;

    #[derive(Default)]
    struct Observer(Mutex<Vec<String>>);
    impl DocumentCheckpointHooks for Observer {
        fn prepare_save(&self, _: &Path, _: Snapshot) -> Result<String, String> {
            panic!("a macro must not save")
        }
        fn finish_save(&self, _: &str, _: bool) -> Result<String, String> {
            panic!("a macro must not save")
        }
        fn keep(&self, _: &Path, _: Snapshot, reason: &str) -> Result<String, String> {
            self.0.lock().unwrap().push(reason.into());
            Ok("Automatic capture disabled".into())
        }
        fn accepted_edit(&self, _: &Path) -> Result<(), String> {
            self.0.lock().unwrap().push("edit".into());
            Ok(())
        }
    }
    let mut f = fixture();
    let root = copy_fixture("typographer", f.dir.path());
    f.install(&root, Level::Conformant);
    let hooks = Arc::new(Observer::default());
    f.state
        .document_mut()
        .attach_checkpoint_hooks(hooks.clone());
    let same = write_pack(
        f.dir.path(),
        "same",
        "commands = [\"knot.source.edit\"]",
        "command(\"knot.source.edit\", \"0 3\\nShe\")",
    );
    f.install(&same, Level::Conformant);
    f.state.activate_command("same:run");
    assert!(f.message().contains("1 edit."), "{}", f.message());
    assert_eq!(f.text(), SOURCE);
    f.state
        .document_mut()
        .apply(KnotDocumentIntentV1::Edit(TextCommand::SetComposition {
            text: "未".into(),
            selection: None,
        }))
        .unwrap();
    f.state.activate_command("typographer:quotes");
    assert!(f.message().contains("composition"), "{}", f.message());
    assert!(hooks.0.lock().unwrap().is_empty());

    f.state
        .document_mut()
        .apply(KnotDocumentIntentV1::Edit(TextCommand::CancelComposition))
        .unwrap();
    f.state.activate_command("typographer:quotes");
    assert_eq!(f.text(), CURLY);
    f.state.activate_command("typographer:quotes");
    assert!(f.message().contains("made no changes"), "{}", f.message());
    assert_eq!(*hooks.0.lock().unwrap(), ["pre-macro", "edit"]);
    f.state.activate_command("edit.undo");
    assert_eq!(f.text(), SOURCE);
}

#[test]
fn the_provenance_log_names_pack_command_script_level_and_document() {
    let mut f = fixture();
    let root = copy_fixture("typographer", f.dir.path());
    f.install(&root, Level::Conformant);
    let stamp = f.state.document().session().source_stamp();
    f.state.activate_command("typographer:quotes");
    let applied = f.state.packs.applications().remove(0);
    assert_eq!(applied.name, "typographer");
    assert_eq!(applied.command, "typographer:quotes");
    assert_eq!(applied.level, Some(Level::Conformant));
    assert_eq!(applied.target.as_deref(), Some(stamp.document.as_str()));
    let receipt = applied.receipt.unwrap();
    assert_eq!(receipt["base"], serde_json::to_value(&stamp).unwrap());
    assert_eq!(receipt["ranges"].as_array().unwrap().len(), 6);
    let script = fs::read(root.join("quotes.lua")).unwrap();
    // Another session finds the edit, and the script that made it, after the
    // script on disk has changed.
    fs::write(root.join("quotes.lua"), "-- edited\n").unwrap();
    let again = PackState::open(&f.dir.path().join("data"));
    let found = again.applications().remove(0);
    assert_eq!(found.digest, applied.digest);
    let host = again.host().unwrap();
    assert_eq!(host.kept_pack(&found.digest).unwrap().files()["quotes.lua"], script);
    assert_eq!(host.listing().held.len(), 1);
    assert!(again.commands().is_empty());
}

#[test]
fn ungranted_and_curation_only_packs_are_refused_and_change_nothing() {
    let mut f = fixture();
    let nothing = write_pack(
        f.dir.path(),
        "nothing",
        "",
        "command(\"knot.source.edit\", \"0 1\\nX\")",
    );
    f.install(&nothing, Level::Conformant);
    f.state.activate_command("nothing:run");
    assert!(f.message().contains("not granted knot.source.edit"), "{}", f.message());
    assert_eq!(f.text(), SOURCE);

    let root = copy_fixture("overreach", f.dir.path());
    f.install(&root, Level::Conformant);
    f.state.activate_command("overreach:edit");
    let message = f.message();
    assert!(message.contains("not granted knot.source.edit"), "{message}");
    assert!(message.contains("DomainTruth"), "{message}");
    assert_eq!(f.text(), SOURCE);
    assert!(!f.state.document().session().input().can_undo());
    assert!(f.state.packs.applications().is_empty());
    let refusals = f.state.packs.host().unwrap().refusals();
    assert!(refusals[0].starts_with("overreach:edit refused"), "{refusals:?}");
}

#[test]
fn malformed_arguments_refuse_the_whole_run() {
    let source = "日本 text";
    let edit = |arguments: &[u8]| Invocation {
        id: EDIT.into(),
        schema_id: SCHEMA.into(),
        arguments: arguments.to_vec(),
        effect: EffectClass::DomainTruth,
    };
    let good = edit(b"0 3\nx");
    for (bad, reason) in [
        (edit(b"0 3"), "edit 2: no \"<start> <end>\" header line"),
        (edit(b"0\nx"), "edit 2: the header is not two decimal byte offsets"),
        (edit(b"-1 2\nx"), "edit 2: the header is not two decimal byte offsets"),
        (edit(b"0 x\nx"), "edit 2: the header is not two decimal byte offsets"),
        (edit(b"4 2\nx"), "edit 2: 4..2 is outside the 11-byte source"),
        (edit(b"0 12\nx"), "edit 2: 0..12 is outside the 11-byte source"),
        (edit(b"1 3\nx"), "edit 2: 1..3 splits a character"),
        (edit(b"6 7\n\xff"), "edit 2: the replacement is not UTF-8"),
    ] {
        assert_eq!(
            decode(&[good.clone(), bad], source).unwrap_err(),
            reason
        );
    }
    let mut other = edit(b"0 1\nx");
    other.id = "knot.save".into();
    assert!(decode(&[other], source).unwrap_err().contains("is not knot.source.edit"));
    let empty_replacement = decode(&[edit(b"7 11\n")], source).unwrap();
    assert_eq!(empty_replacement[0].text, "");

    let mut f = fixture();
    let root = write_pack(
        f.dir.path(),
        "bad",
        "commands = [\"knot.source.edit\"]",
        "command(\"knot.source.edit\", \"0 1\\nX\")\ncommand(\"knot.source.edit\", \"9999 10000\\nY\")",
    );
    f.install(&root, Level::Conformant);
    f.state.activate_command("bad:run");
    assert!(f.message().contains("edit 2:"), "{}", f.message());
    assert_eq!(f.text(), SOURCE);
}

#[test]
fn overlapping_edits_and_runner_limits_are_refused() {
    let mut f = fixture();
    let root = write_pack(
        f.dir.path(),
        "overlap",
        "commands = [\"knot.source.edit\"]",
        "command(\"knot.source.edit\", \"0 5\\nA\")\ncommand(\"knot.source.edit\", \"3 7\\nB\")",
    );
    f.install(&root, Level::Conformant);
    f.state.activate_command("overlap:run");
    assert!(f.message().contains("overlapping"), "{}", f.message());
    assert_eq!(f.text(), SOURCE);

    let flood = write_pack(
        f.dir.path(),
        "flood",
        "commands = [\"knot.source.edit\"]",
        "for i = 1, 300 do command(\"knot.source.edit\", \"0 0\\n\") end",
    );
    f.install(&flood, Level::Conformant);
    f.state.activate_command("flood:run");
    assert!(f.message().contains("at most 256 edits"), "{}", f.message());
    assert_eq!(f.text(), SOURCE);
}

#[test]
fn a_read_only_document_disables_pack_commands_and_refuses_a_forced_run() {
    let mut f = fixture_with(KnotDocumentSession::open_read_only);
    let root = copy_fixture("typographer", f.dir.path());
    f.install(&root, Level::Conformant);
    let group = f.packs_group().unwrap();
    assert!(group.children[0].disabled);
    assert_eq!(
        group.children[0].disabled_reason.as_deref(),
        Some("This document is read-only.")
    );
    f.state.activate_command("typographer:quotes");
    assert_eq!(f.message(), "This document is read-only.");
    f.state.run_pack_command("typographer:quotes");
    assert_eq!(f.message(), "This document is read-only.");
    assert_eq!(f.text(), SOURCE);
}

#[test]
fn dev_mode_reads_live_while_conformant_runs_the_admitted_text() {
    let mut f = fixture();
    let root = write_pack(
        f.dir.path(),
        "live",
        "commands = [\"knot.source.edit\"]",
        "command(\"knot.source.edit\", \"0 3\\nOne\")",
    );
    f.install(&root, Level::Conformant);
    fs::write(root.join("run.lua"), "command(\"knot.source.edit\", \"0 3\\nTwo\")").unwrap();
    f.state.activate_command("live:run");
    assert!(f.text().starts_with("One said"), "{}", f.text());
    f.state.activate_command("edit.undo");

    f.state.pack_action("live", PackAction::Level(Level::Dev));
    f.state.activate_command("live:run");
    assert!(f.text().starts_with("Two said"), "{}", f.text());
    assert_eq!(
        f.state.packs.applications()[0].level,
        Some(Level::Dev)
    );
}

#[test]
fn reload_changes_behaviour_and_unload_removes_the_palette_item() {
    let mut f = fixture();
    let root = copy_fixture("typographer", f.dir.path());
    f.install(&root, Level::Conformant);
    let lua = root.join("quotes.lua");
    let single = fs::read_to_string(&lua)
        .unwrap()
        .replace("\"\\226\\128\\156\", \"\\226\\128\\157\"", "\"\\226\\128\\152\", \"\\226\\128\\153\"");
    fs::write(&lua, single).unwrap();
    f.state.activate_command("packs.reload-all");
    assert_eq!(f.message(), "Command packs reloaded.");
    f.state.activate_command("typographer:quotes");
    assert_eq!(
        f.text(),
        "She said \u{2018}hi\u{2019} and \u{2018}bye\u{2019} and \u{2018}so\u{2019}.\n"
    );

    f.state.pack_action("typographer", PackAction::Unload);
    assert!(f.packs_group().is_none());
    f.state.activate_command("typographer:quotes");
    assert_eq!(f.message(), "Unknown command: typographer:quotes.");
}

#[test]
fn the_list_survives_a_restart_and_a_missing_data_folder_only_disables_packs() {
    let mut f = fixture();
    let root = copy_fixture("typographer", f.dir.path());
    f.install(&root, Level::Conformant);
    let data = f.dir.path().join("data");
    let mut again = DesktopState::new(
        KnotDocumentSession::open(&f.path).unwrap(),
        WindowCommands::new(),
    );
    again.set_command_packs_root(Some(data));
    assert_eq!(again.packs.commands().len(), 1);

    let mut none = DesktopState::new(
        KnotDocumentSession::scratch("scratch:none", SOURCE),
        WindowCommands::new(),
    );
    none.set_command_packs_root(None);
    assert!(none.packs.commands().is_empty());
    none.activate_command("packs.reload-all");
    assert_eq!(none.message.as_deref(), Some("Command packs are unavailable."));
    none.session_edit_noop();
}

#[test]
fn a_signed_update_that_asks_for_more_waits_for_the_update_button() {
    let mut f = fixture();
    let author = command_packs::Ed25519Keypair::from_seed([1; 32]);
    let publish = |root: &Path, minor, grants: &str, word: &str| {
        let lua = format!("command(\"knot.source.edit\", \"0 0\\n{word}\")\n");
        let root = write_pack(root, "signed", grants, &lua);
        let version = command_packs::Version::new(1, minor, 0);
        command_packs::sign_pack(&root, version, "MIT", &author).unwrap();
        root
    };
    let root = publish(f.dir.path(), 0, "classes = [\"DomainTruth\"]", "one ");
    f.install(&root, Level::Conformant);
    publish(f.dir.path(), 1, "classes = [\"DomainTruth\", \"ExternalEffect\"]", "two ");
    f.state.change_packs(|host| {
        host.check_updates();
        Ok(())
    });
    f.state.activate_command("signed:run");
    assert!(f.text().starts_with("one "), "{}: {}", f.message(), f.text());

    f.state.pack_action("signed", PackAction::Update);
    assert_eq!(f.message(), "Updated signed.");
    f.state.activate_command("signed:run");
    assert!(f.text().starts_with("two "), "{}: {}", f.message(), f.text());

    f.state.pack_action("signed", PackAction::GoBack);
    let row = f.state.packs.host().unwrap().rows().remove(0);
    assert_eq!(row.release.unwrap().version, command_packs::Version::new(1, 0, 0));
}

impl DesktopState {
    fn session_edit_noop(&mut self) {
        self.document_mut()
            .apply(KnotDocumentIntentV1::Edit(TextCommand::Insert("!".into())))
            .unwrap();
    }
}

#[test]
fn a_paused_pack_leaves_the_menu_until_it_is_resumed() {
    let mut f = fixture();
    let root = copy_fixture("typographer", f.dir.path());
    f.install(&root, Level::Conformant);
    f.state.pack_action("typographer", PackAction::Pause(true));
    assert_eq!(f.message(), "Paused typographer.");
    assert!(f.packs_group().is_none_or(|group| group.children.is_empty()));
    f.state.run_pack_command("typographer:quotes");
    assert!(f.message().contains("paused"), "{}", f.message());
    assert_eq!(f.text(), SOURCE);

    f.state.pack_action("typographer", PackAction::Pause(false));
    f.state.activate_command("typographer:quotes");
    assert_eq!(f.text(), CURLY);
}
