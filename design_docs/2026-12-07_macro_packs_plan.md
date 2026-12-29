# Macro packs plan: Knot hosts Lua command packs

**Date:** 2026-12-07
**Status (2026-12-29):** landed. MP0–MP3 shipped on December 8. Command packs now use
the configurable pre-macro checkpoint in [the application workspace plan](2026-11-02_application_workspace_plan.md#native-authoring-and-checkpoints-2026-12-13-open).

**For:** writer-invoked macros in Knot. A Lua command pack installs at runtime, its commands
show in Knot's palette, and a command the writer runs returns a source-edit proposal that Knot
rechecks and applies as one undo step. This is the "invoked-macro proof" in the
[writer ergonomics brief](2026-10-29_knot_writer_ergonomics_brief.md) (sidequest 3), under the
edit-profile rules of [writing workspace and mesh](2026-10-29_knot_writing_workspace_and_mesh.md)
("Separate edit profile").

**Not here:** watched scripts and servitors (their edits are petitions, a later plan), edits
across several documents or a project, document-carried packs, offering Knot's other catalog
commands to packs, the wasm32 build.

**Grounded against:** Knot `0123495`, Graphshell `3430c070f`, Inker `d1bf93f`, Turnstone
`58c556eb`.

Receipts from this plan's runs go to `Code/testing/knot-editor/receipts/` with a pointer in
`archive_docs/receipts/2026-12-07_macro_packs_plan_receipts.md` (DOC_POLICY addendum), never
into this plan.

## Starting point (2026-12-07)

- **Graphshell's command packs** (`repos/graphshell/design_docs/graphshell_docs/implementation_strategy/2026-11-24_command_packs_plan.md`,
  landed). A pack is a directory with `mod.toml` (`abi = 1`, `mod_type = "lua"`, `[grants]
  classes/commands`, `[[contributes]] kind = "command"` with `id`, `label`, `effect`, `source`,
  optional `targets`). Admission is in `document-host`'s `mod_loader` (`lua_pack::admit`), the
  runner is the `command-packs` crate (`host/crates/script/command-packs`): `PackRunner::run(id,
  &CommandContext)` returns hest `Invocation`s, each checked against the pack's grants by the
  host's declared effect class; a refusal voids the batch. Conformant packs run the sources they
  were admitted with; dev-mode packs read files live. Reload is explicit.
- **The Lua lane.** `script-didge`'s `collect_invocations_with_context` binds a read-only
  `context` global and a `command(id, arguments)` function; `arguments` is a Lua string carried
  as exact bytes, its schema the host's. Batch size and argument bytes are capped by hest's
  `CommandLimits` (`max_invocations`, `max_argument_bytes`). Knot already takes `script-didge`
  (`crates/knot-readings`) and `hest` (via Cambium), and already links wasmtime 51, so
  `document-host` adds no new engine.
- **Turnstone, the first host.** `repos/turnstone/src/command_packs.rs` (`PackHost`: install,
  reload, unload, level, `commands_for`, `offer`, `run`, refusal and status history,
  `installed.json` under `<data_root>/command-packs/`) and
  `src/settings_pane/command_pack_controls.rs`. Receipt scenario `scenarios/command_packs_cp4.scn`.
- **Knot's source-edit adapter**, `crates/knot-document/src/source_edit.rs`:
  `source_snapshot()`, `propose_selection_edit`, `apply_source_proposal` (one captured-selection
  replacement through the ordinary undo journal; multi-range refused). Authority checks:
  read-only posture, read-only file, active IME composition, stale stamp or bytes. The proposal
  type (`Proposal`, `TextEdit`, `SourceSnapshot::propose`) already accepts several
  non-overlapping edits and refuses overlap and same-start insertions.
- **Knot's command catalog**, `apps/desktop/src/workspace_commands.rs`: `groups(state)` builds a
  `CommandItem` tree, `palette_items` flattens it, `activate_command(id)` rechecks against a
  fresh tree. Knot's catalog is not a hest `CommandSet`.

## Constraints (from the edit-profile rules)

- The edit runtime gets copied inputs and returns proposals. No live buffer, file writer, vault
  writer or signing key reaches Lua.
- One invocation authorizes one run. Installing a pack is not write consent for anything but a
  writer's explicit command; nothing in this plan runs a pack on a timer, on save or from a model.
- Immediately before application Knot rechecks: the pack is still installed and the command
  granted (the runner does this), script identity, write posture, IME composition, and the
  source stamp and bytes against the snapshot captured at invocation.
- Accepted edits enter ordinary undo with provenance (pack id, command id, script hash).
- A macro never saves. Saving stays the host's command with its external-change checks.
- Track main, no pins: Graphshell changes land on Graphshell main first and Knot takes them by
  its existing `branch = "main"` git dependencies (see `Code/AGENTS.md`).
- Every Cargo build, test, check and clippy goes through
  `python3 /Users/markik/Code/tools/build_storage.py build --lane knot-macro-packs --cwd <checkout> -- <cargo args>`
  (lane `graphshell-macro-packs` for MP0 in Graphshell).

## Phases

### MP0. Shared pack host in Graphshell (D4)

Lift Turnstone's `PackHost` and its row types (`Level`, `PackRow`, `PackListing`) into the
`command-packs` crate as a host-neutral module, parameterised by the data root and the
invocation schema string. Keep the install list (`installed.json`), levels, refusal and status
history, `commands_for(target)`, `offer(&CommandSet)` and `run`. Turnstone then uses it, its
module shrinking to the app wiring (action catalog, `App::update` dispatch, settings rows).
Move `PackHost`'s three tests with it; Turnstone keeps tests for its wiring only.

- Done when: `command-packs` tests cover install, run, refusal, reload to changed behaviour, a
  failed reload keeping the last good version, and the list surviving a restart with levels
  changed in place; Turnstone's tests pass against the shared host with no behaviour change;
  Graphshell's `command_packs_plan.md` gains a Findings line and a Progress line naming the
  commit. Turnstone's headed CP4 receipt need not be re-run.

### MP1. Batched source edits in knot-document (D2)

Add `KnotDocumentSession::apply_source_batch(&mut self, proposal: &Proposal) -> Result<EditReceipt, String>`
beside `apply_source_proposal`. It runs `check_proposal_authority`, refuses an empty proposal,
checks `proposal.application(&self.source_stamp(), source)`, then applies the whole batch as one
undo step.

Suggested approach (illustrative, verify against Cambium's undo journal): collapse the sorted
edits into one replacement of the spanning range `[first.start, last.end)`, whose new text is
the matching slice of `application.text`; set the selection to that span and insert, exactly as
`apply_source_proposal` does, so the journal records one step. Afterwards map the pre-run
selection through the edits: a caret or selection outside every edit shifts by the preceding
length deltas; one that intersects an edit collapses to that edit's end. Advance
`source_version.revision` to the receipt's, as the existing method does. `debug_assert` the
buffer equals `application.text`.

`apply_source_proposal` stays as it is; the link workflow uses it.

- Done when: unit tests in `source_edit.rs` show a three-range batch applied, one Undo restoring
  the exact prior bytes and selection, Redo reapplying; refusals for read-only posture, active
  composition, stale stamp, forged bytes and an empty batch, each leaving the buffer unchanged;
  overlap refused by `propose` before reaching the session; selection mapping for a caret
  before, between, inside and after the edits; a multi-byte (CJK, emoji) case.

### MP2. Knot hosts packs (D1, D3, D5)

New module `apps/desktop/src/command_packs.rs` (or `command_packs/` if it passes the line
ceiling), native only. Dependencies: `command-packs` and `document-host` from Graphshell main.

1. **Host.** A `command_packs::PackHost` from MP0 opened at
   `directories::BaseDirs::data_local_dir()/Knot/command-packs/` (beside `Knot/window.json`),
   schema string `knot.pack/v1`, target name `"knot"`. Held on `DesktopState`; a missing data
   dir leaves packs unavailable with a status reason, never a panic.
2. **Offered set.** Knot registers exactly one host command in the `CommandSet` it offers packs:
   `knot.source.edit`, effect class `DomainTruth`. A pack must be granted that id or the
   `DomainTruth` class to edit. Other Knot commands are not offered in this plan.
3. **Argument schema `knot.pack/v1` for `knot.source.edit`** (one invocation per edit):
   `"<start> <end>\n<replacement>"`, ASCII decimal UTF-8 byte offsets into the source the
   context carried, then the replacement's raw bytes to the end of the argument. In Lua:
   `command("knot.source.edit", s .. " " .. e .. "\n" .. text)`. Malformed headers, offsets past
   the source, offsets off a char boundary, or a replacement that is not UTF-8 refuse the whole
   run with a reason naming the invocation's index. The number of edits per run and the bytes
   per edit are bounded by the runner's `CommandLimits`; say so in the refusal when hit.
4. **Context** (`CommandContext` version 1): `focus = ("knot.document", Some(<catalog file id,
   else the document address>))`; `selection` empty (it holds graph node ids); extensions
   `knot.source` (the source text, a copy), `knot.selection` (a table `{anchor = n, focus = n}`
   of byte offsets), `knot.format` (the format name, for example `"djot"`), `knot.address`.
   No arguments in this plan.
5. **Palette.** `groups(state)` gains a `Packs` group listing `commands_for("knot")`, each item's
   id the pack command id (`<mod_id>:<name>`) and label the manifest label. Items are disabled
   with Knot's usual reasons when no document is focused or it is read-only. The group is
   omitted when no pack command targets Knot. `activate_command` sends an id it finds under
   `Packs` to `run_pack_command`; the fresh-tree recheck already in `activate_command` applies.
   Add `packs.reload-all` ("Reload command packs") and `view.command-packs` ("Command packs…")
   to the catalog.
6. **Run (`run_pack_command`).** Capture `source_snapshot()` and the selection; build the
   context from that snapshot; `PackHost::run`. On refusal, show the reason in `self.message`
   and note it in the pack history; nothing changes. Decode every invocation (all are
   `knot.source.edit`, since nothing else is offered), build one `Proposal` with
   `snapshot.propose(edits)`, refuse overlap with its reason. Zero edits: message "<label> made
   no changes." Otherwise call `apply_source_batch` (MP1). The proposal applies at once with no
   preview (D3).
7. **Provenance.** Record each application in a bounded per-session log: pack id, command id,
   the SHA-256 of the source text run (conformant: the admitted text; dev mode: the bytes read
   for that run, so `PackHost::run` or the runner must expose them, add that in MP0 if needed),
   admission level, document identity, the `EditReceipt`. The status message reads
   "<pack label> · <command label>: <n> edits. Undo reverts them." The log shows in the
   Command packs panel's history. If Cambium's undo journal can carry a label, label the step
   with pack and command; if not, record that in Findings and do not add one.
8. **Command packs panel** (D5 default: Knot has no settings pane, so this sits beside the
   Appearance panel and toggles the same way). It lists `PackHost::rows()`: name, level,
   commands, grants, last failed reload, recent applications and refusals, with Install (a path
   popover like Open, `PathCommand` gains a variant), Reload, Unload and level buttons, matching
   Turnstone's section (graphshell command-packs D17). The install dialog states that a class
   grant covers later commands in that class (graphshell command-packs D3).

- Done when: desktop tests (headless, in `apps/desktop/src/tests.rs` or a new test module) cover
  a granted pack editing three ranges in one undo step; a pack granted nothing refused with the
  reason shown and the buffer unchanged; a pack granted only `Curation` refused for
  `knot.source.edit`; each malformed-argument refusal; overlapping edits refused; a run against
  a read-only document disabled in the palette and refused if forced; dev-mode live reading vs
  conformant pinned text; reload changing behaviour without restart; unload removing the
  palette item; the provenance log entry's fields; and that no file on disk changes after a
  macro until Save.

### MP3. Headed receipt

Fixture packs under `fixtures/command-packs/`:

- `typographer`: conformant, granted `knot.source.edit`; command `typographer:quotes`
  ("Typographer: curly quotes") replaces straight double quotes across the document with curly
  pairs, so one run makes several edits.
- `overreach`: conformant, granted the `Curation` class only; command `overreach:edit` tries
  `knot.source.edit` and must be refused.

Scenario `scenarios/macro_packs.scn`, modelled on Turnstone's `command_packs_cp4.scn` and
Knot's existing scenario verbs (add `pack-install` and the event asserts Knot lacks): open a
scratch Djot document with several quoted phrases; install both packs; run "Typographer: curly
quotes" from the palette and capture; Undo once and assert the original bytes; run
"Overreach" and assert the refusal text names `knot.source.edit` and its class; edit the
scratch copy of `typographer`'s Lua (for example to single quotes), Reload command packs, run
again and assert the changed result; assert the file on disk is unchanged throughout.

- Done when: the scenario ends `RESULT ok` headed on macOS, with captures at install and run,
  after undo, at the refusal and after reload; the receipt is filed per the addendum; this plan
  gains Findings and Progress lines; the ergonomics brief's sidequest 3 is marked landed with a
  link here.

## Decisions

- **macro_packs D1. A macro edits by calling a Knot host command (Mark, 2026-12-07):** Evidence:
  graphshell's runner returns hest `Invocation`s whose arguments are host-schema bytes, and
  checks each against grants by the host's declared class. Offered: a host command
  `knot.source.edit` whose arguments carry the edits, Knot building the proposal (recommended); a
  second return kind, proposals, in the runner. Answer: "recommendeds." What follows: no runner
  change; grants gate edits like any command. Outcome: new.

  Links: area The stack · draws on graphshell:command-packs D2 · plans macro_packs MP2 · summary A Knot macro edits source by requesting knot.source.edit, which the pack must be granted.

- **macro_packs D2. First reach is any ranges in the focused document, one undo step (Mark, 2026-12-07):**
  Evidence: the adapter applies one selection replacement and refuses batches; `Proposal`
  already holds several non-overlapping edits. Offered: the captured selection only; any ranges
  in the focused document as one undo step (recommended); several documents. Answer:
  "recommendeds." What follows: MP1's batch application; project-wide edits stay later work.
  Outcome: new.

  Links: area The stack · plans macro_packs MP1 · summary One macro run may edit any ranges of the focused document and undoes in one step.

- **macro_packs D3. No preview; apply as one labelled undo step (Mark, 2026-12-07):** Evidence:
  the writer invoked the command; the mesh doc says Knot "can preview" but requires only recheck,
  undo and provenance. Offered: apply at once (recommended); always confirm a diff; preview only
  outside the selection. Answer: "recommendeds." Outcome: new.

  Links: area The stack · plans macro_packs MP2 · summary A writer-invoked macro applies at once; undo and provenance are the safety.

- **macro_packs D4. Turnstone's pack host moves into Graphshell's command-packs (Mark, 2026-12-07):**
  Evidence: `PackHost` (install list, levels, history) is Turnstone app code Knot would otherwise
  copy. Offered: lift it (recommended); Knot writes its own. Answer: "recommendeds." What
  follows: MP0. Outcome: new.

  Links: area The stack · plans macro_packs MP0 · summary Knot and Turnstone share one pack host from Graphshell's command-packs crate.

- **macro_packs D5. Packs install per app (Mark, 2026-12-07):** Evidence: Turnstone keeps its list
  under its own data root; graphshell command-packs D14 lets a command name its targets. Offered:
  per app (recommended); one family-wide folder. Answer: "recommendeds." What follows: Knot's list
  lives under `Knot/command-packs/`; a pack targeting both apps is installed in each. Outcome:
  new.

  Links: area The stack · plans macro_packs MP2 · summary Each app keeps its own installed pack list; a shared pack is installed in each.

Defaults stated with the batch and not objected to: the context carries a source copy, selection
offsets, format and identity; a macro never saves; a Command packs panel and a "Reload command
packs" command.

## Open questions

- Whether a later plan offers Knot's own catalog commands (save, toggle readings) to packs, and
  under which classes.
- Whether Cambium's undo journal can carry a label (MP2 step 7 records the answer).

## Findings

- **Before a macro (2026-12-29, document-checkpoints D21).** The desktop pack runner
  called the session directly, bypassing history. `KnotDocumentSurfaceState::apply_macro_batch`
  in `crates/knot-document/src/source_edit.rs` checks the whole proposal before requesting
  `pre-macro` for a file with history hooks. A rejected, empty or byte-identical batch
  requests nothing. The history provider applies the trigger setting and reports capture
  errors separately. The batch remains one undo step and does not save the file.
- **Undo label (MP2 step 7):** Cambium's undo journal stores snapshots, not named steps, so it
  cannot carry a label. None was added; the pack and command live in the provenance log and the
  status message instead.
- **One undo step needed a Cambium primitive (MP1):** routing the batch through Knot's existing
  edit path restored the replaced span's selection on Undo rather than the writer's prior one.
  Cambium gained `TextInput::replace_range(range, text, selection)`, one journal step that
  restores the prior selection; `apply_source_batch` replaces the span from the first edit's
  start to the last edit's end with the proposal's result slice and maps the selection through
  the edits.
- **Install path (MP2 step 8):** the panel carries its own path field with Install and "Install
  in dev mode" buttons instead of a `PathCommand` popover variant, so installing needs no
  second surface. Folders already under `Knot/command-packs/` but not installed list with their
  own Install buttons, as in Turnstone.
- **The receipt drives menus, not the palette (MP3):** on macOS Knot draws a client title bar
  with top-level menus and no Commands button, so the scenario runs pack commands from the
  Packs menu and opens the panel and Reload from View. Both are built from the same command
  groups as the palette, so the same ids and the same recheck apply. Headed presentation stalled
  in four of five relaunches of the final binary with the screen unlocked; the receipt folder
  keeps those runs.
- **Headed launches start in `/` (MP3):** the macOS launcher goes through LaunchServices, so
  `pack-install` resolves a relative pack folder against `$KNOT_SRC` when it is set. A
  windowless run of the same scenario lives in `apps/desktop/tests/scenario_lane.rs`.

## Progress

- 2026-12-07: plan written; D1 to D5 ruled.
- 2026-12-08: MP0 met (graphshell `410f90d1d`, `2c908630e`; Turnstone re-exports the shared host).
  MP1 met: Cambium `TextInput::replace_range` (graphshell `610002b3c`) and
  `apply_source_batch` with six tests. MP2 met: `apps/desktop/src/command_packs.rs` with the
  panel, the Packs palette group, `packs.reload-all`, `view.command-packs` and nine headless tests.
  MP3 met: `scenarios/macro_packs.scn` ends `RESULT ok` headed on macOS with five captures and
  windowless (`macro_pack_scenario_edits_undoes_refuses_and_reloads`), against Graphshell
  `cff36856a` (receipts: `archive_docs/receipts/2026-12-07_macro_packs_plan_receipts.md`). The
  plan has landed.
- 2026-12-29: wired pre-macro history into the desktop command path. The command-pack
  tests reopen the prior unsaved draft and check that the file stays unchanged.
