// Copyright 2026 Mark Alan Boykin
// SPDX-License-Identifier: MPL-2.0

//! Headless macro-pack tests (macro packs MP2): packs written to a scratch
//! folder, installed into a desktop state over a real file, run from the
//! catalog.

use std::fs;
use std::path::{Path, PathBuf};

use cambium::{CommandItem, TextCommand};
use cambium_genet_winit_host::WindowCommands;
use knot_document::{KnotDocumentIntentV1, KnotDocumentSession};

use super::*;

const SOURCE: &str = "She said \"hi\" and \"bye\" and \"so\".\n";
const CURLY: &str = "She said \u{201c}hi\u{201d} and \u{201c}bye\u{201d} and \u{201c}so\u{201d}.\n";
const EDIT: &str = "knot.source.edit";

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/command-packs")
}

/// Copy fixture pack `name` under `to`.
fn copy_fixture(name: &str, to: &Path) -> PathBuf {
    let root = to.join(name);
    fs::create_dir_all(&root).unwrap();
    for entry in fs::read_dir(fixtures().join(name)).unwrap().flatten() {
        fs::copy(entry.path(), root.join(entry.file_name())).unwrap();
    }
    root
}

/// Write pack `id` with one command `id:run` targeting Knot.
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
    // Nothing reaches the disk until the writer saves.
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
fn the_provenance_log_names_pack_command_script_level_and_document() {
    let mut f = fixture();
    let root = copy_fixture("typographer", f.dir.path());
    f.install(&root, Level::Conformant);
    let stamp = f.state.document().session().source_stamp();
    f.state.activate_command("typographer:quotes");
    let applied = f.state.packs.applications().next().unwrap().clone();
    assert_eq!(applied.pack, "typographer");
    assert_eq!(applied.command, "typographer:quotes");
    assert_eq!(applied.level, Level::Conformant);
    assert_eq!(applied.document, stamp.document);
    assert_eq!(applied.receipt.base, stamp);
    assert_eq!(applied.receipt.ranges.len(), 6);
    let script = fs::read(root.join("quotes.lua")).unwrap();
    use sha2_digest::hex;
    assert_eq!(applied.source_sha256, hex(&script));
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
    assert!(f.state.packs.applications().next().is_none());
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

    // Through a run, the document is untouched.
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
        f.state.packs.applications().next().unwrap().level,
        Level::Dev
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

impl DesktopState {
    /// A scratch document still edits with packs unavailable.
    fn session_edit_noop(&mut self) {
        self.document_mut()
            .apply(KnotDocumentIntentV1::Edit(TextCommand::Insert("!".into())))
            .unwrap();
    }
}

mod sha2_digest {
    /// Lowercase hex SHA-256, through the host's own helper path: hash the
    /// bytes with the same algorithm the pack host reports.
    pub(super) fn hex(bytes: &[u8]) -> String {
        use sha2::{Digest, Sha256};
        Sha256::digest(bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }
}
