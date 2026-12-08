# Knot headed workspace receipts

These scenarios use Knot's existing Mesquite/Taproot lane. They do not have a
second runner. Each scenario asserts the workspace arrangement before asking
the native host for a whole-frame PNG.

Build the desktop once:

```sh
cargo build -p knot-desktop --bin knot
```

Use a fresh output directory for each scenario. `focused_writing.scn` and
`source_beside_preview.scn` launch with
`scenarios/fixtures/field_notes.djot`. `research_with_references.scn` also
expects `references.lua` under the launch settings root's `Knot/readings`
directory; the checked-in source is
`scenarios/fixtures/readings/references.lua`.

`last_tab_graph.scn` launches the same document with an explicit catalog:

```sh
KNOT_SCENARIO=scenarios/last_tab_graph.scn \
KNOT_CAPTURE_DIR=/tmp/knot-step9-graph \
KNOT_RECEIPT=/tmp/knot-step9-graph/scenario.done \
target/debug/knot \
  --catalog-root scenarios/fixtures \
  --catalog /tmp/knot-step9-graph/catalog.redb \
  scenarios/fixtures/field_notes.djot
```

That receipt closes the only document and asserts the shared Mere graph's
catalog-reading state before capture. It does not substitute a Knot-local
graph.

The two-site receipt launches both checked-in site folders:

```sh
KNOT_SCENARIO=scenarios/two_sites.scn \
KNOT_CAPTURE_DIR=/tmp/knot-step9-two-sites \
KNOT_RECEIPT=/tmp/knot-step9-two-sites/scenario.done \
target/debug/knot \
  scenarios/fixtures/site-one \
  scenarios/fixtures/site-two
```

It selects each site tile, publishes that site's saved snapshot, asserts two
independent serving owners, and captures the resulting whole frame.

The integration test in `apps/desktop/tests/scenario_lane.rs` runs scenario
action/assertion streams against the real retained desktop controls.
It removes only `capture` lines because the windowless harness has no native
swapchain. The headed invocation remains the authority for PNG receipts.

The focused-writing receipt clicks the source textbox and asserts its
host-owned keyboard focus without dirtying the document. Preview receipts
assert a successfully rendered Preview and its heading count rather than
matching source text on the global surface. Research asserts both the reading
result row count and exact labels emitted by `references.lua`. Open-reading
snapshot flags count pinned and following tiles alike, and `wait` includes
graph, publication, retention, and pending capture work.

`context_navigation.scn` opens `fixtures/context_navigation.djot` and drives the
shared Back, Forward, Up, Down, and breadcrumb controls through a nested outline.
It asserts the containing heading on Up, history restoration, and the full
document-to-section trail. The source remains byte-identical. Run it headed with
the fixture path as the launch document; choose a fresh capture directory as
for the other scenarios.

`context_scroll.scn` opens `fixtures/context_scroll.djot`, records a manually
scrolled Source position, then a rendered Preview text byte inside a long
heading-free paragraph, and restores each with Back. It asserts the Preview
byte is deep in the rendered text. `context_scroll_reopen.scn` asserts the
Preview view and text byte persisted into a new process. For the restart pair,
use the same isolated application settings directory and the fixture as launch
document for both runs. Keep the fixture unchanged; choose a fresh capture
directory per process.

`relationship_recipe_compact.scn` launches
`scenarios/fixtures/composition/selection.djot` with isolated settings. It uses
the compact View menu, binds actual opt-in sound results, edits spacing, selects
the second spatial occurrence, explains the rhyme, checks the original-source
action, and refuses stale rebind and retention without authority. Paragraph
clicks deliberately reveal non-interactive explanation/anchor/notice text for
capture; they do not invoke a mutation. The headless regression runs at 420×900
and at 1280×900 with 400% UI zoom. Native receipts still require foreground
capture review at both settings; matching hidden text is not visual acceptance.

`collection_organization.scn` and `collection_organization_reopen.scn` run with
the `collection_acceptance` desktop example, not ordinary personal-wallet
startup. Initialize with `--initialize-test-fixture /absolute/empty/test/root`,
then use `--reopen-test-fixture` on that same marked disposable root in a new
process. The instrument uses public test keys and must never hold personal data.
The scenarios exercise the visible details editor, archive/restore, encrypted
fresh-process reopen and original-source navigation. Worker/store tests cover
edited metadata, stale revision and authority refusal; the scenario's unchanged
details save alone does not prove typing into every field.
The `_compact` and `_compact_reopen` variants use the compact View menu at 420px;
the wide scenarios' direct Readings toolbar button is not a compact selector.

`relationship_scene.scn` and `relationship_scene_compact.scn` launch the same
selection fixture and exercise the opt-in static shared canvas, explicit
foreground/background roles, camera controls, and unchanged original-source
navigation. The windowless regression runs wide, 420px compact, and 400% zoom
streams. These scenarios do not attach retention authority; encrypted save and
fresh-process reopen require the marked `collection_acceptance` fixture and a
separate native receipt. Static graph drag is deliberately ignored; it is not
an advertised move or pin operation.

The `_retained` and `_retained_compact` scene variants use the marked
`collection_acceptance` fixture, promote light and demote Night, exclude the
perfect-rhyme background category while leaving the master background enabled,
author pan 0.10/0.00 and zoom 1.25, and explicitly retain version 2 presentation. Their
wide and compact `_reopen` counterparts assert those values in a separate
process before restoring all background categories and using Fit. Category controls
reopen collapsed; the scenarios expand them, assert the retained exclusion and
capture restored categories before collapsing them again. Canvas clicks are
interactive: a click over a relationship can select its explanation. They are
not equivalent to the non-interactive paragraph reveal clicks described above.

Camera refinement: Fit and Zoom remain available in a wrapping row. Pan buttons
are created only after `Show scene camera controls` and removed after `Hide
scene camera controls`. This disclosure is session-only, not saved presentation.
Retained scenarios capture the expanded controls and collapse them after authoring
pan; fresh-process reopen asserts the collapsed disclosure alongside the restored
camera. Foreground/background have both a canvas-matching color key and a textual
selected-role label. Reset remains available even when the overview is hidden.

Editorial continuation: retained scene scenarios first reveal declaration-driven
arrangement controls, reject columns 0 without replacing the recipe, apply columns
2, undo and redo, then retain the accepted options with the scene. Reopen asserts
columns 2 and a confirmed retained marker, removes the override through Use default,
and undoes to the retained position. Both widths capture expanded option controls.
Scene and arrangement disclosures reopen collapsed; session undo does not persist.
The October 11 authored-placement continuation extends retained save/reopen
scenarios with keyboard placement, undo/redo, authored-position/trace-step
assertions, and a placement-controls capture at each width. Presentation v3
retains a shared source-bound scene trace; full source bytes must still remain
unchanged. The October 11 consumer receipt (`Code/testing/knot-editor/receipts/2026-10-11_authored_scene/README.md`)
records six captures per wide/compact save/reopen process plus two focused
controls/history captures at each width: 28 inspected captures. The focused
`relationship_scene_placement_controls*.scn` replays use an already retained
marked fixture, make two unsaved moves, capture the complete directional bank,
and undo to the retained fingerprint without retaining another version. The
first occluded launch is preserved separately; qualified runs explicitly Raise
the isolated native window. This newer family evidence is separate from the
historical October 8 receipt below.

The October 8 committed-runtime native qualification covers five captures per
save/reopen process at each width (20 final captures); the composition retention
plan preserves the initial local receipts and layout-performance hold, then
records its closure on the published Genet boundary-lookup / coherent Mere
family. The new committed-runtime wide/compact save and fresh-process reopen
matrix also has 20 reviewed captures and byte-exact source fixtures. This remains
static-scene and marked synthetic-authority acceptance, not G4b live execution
or personal-wallet qualification.

`tabard_authoring.scn` uses `field_notes.djot` with fresh `APPDATA` and
`KNOT_THEME_LIBRARY` paths. It opens the shared editor, refuses unsaved Apply,
saves and explicitly applies a user copy, then returns to unchanged writing.
Captures cover the appearance picker, full workshop, saved copy and applied
writing. Theme application and source bytes are also covered by the mounted
`tabard_appearance` tests; PNG review remains the native visual authority.
The library path must be disposable: this scenario intentionally saves a theme.

For macOS, the shared LaunchServices launcher accepts the Knot binary and lane
without replacing the renderer. Supply a fresh output directory and both profile
overrides, for example from a Mere checkout containing that launcher:

```sh
python3 scripts/run_macos_scenario.py \
  --binary /absolute/knot/target/debug/knot --prefix KNOT \
  --scenario /absolute/knot/scenarios/tabard_authoring.scn \
  --output /tmp/knot-tabard-receipt \
  --env APPDATA=/tmp/knot-tabard-profile \
  --env KNOT_THEME_LIBRARY=/tmp/knot-tabard-profile/themes.json \
  -- /absolute/knot/scenarios/fixtures/field_notes.djot
```

The authoring lane then selects Dark, High contrast light and High contrast
dark, capturing each writing presentation. Run `tabard_reopen.scn` in a fresh
process with the same isolated profile to verify the last saved mode returns.
For authored role sheets, copy `fixtures/tabard_role_library.json` into a new
profile's `KNOT_THEME_LIBRARY`, run `tabard_authored_roles.scn`, then
`tabard_authored_reopen.scn` against that profile. The role fixture changes the
writing surface to `#123456` and body text to `#f1f2f3` using shared Tabard
properties; the mounted regression checks resolved live product paints as well
as preserved CSS authority and a fresh host reopen.

At 420 × 900 logical pixels, run `tabard_authoring_narrow.scn` and
`tabard_reopen_narrow.scn` with `KNOT_TEST_WIDTH=420` and
`KNOT_TEST_HEIGHT=900`. These lanes follow the existing compact
Menu → View → Appearance path using stable command identities and retain
the wide authoring/reopen assertions. Use a fresh profile for authoring,
then that same profile in a fresh process for reopening.

The mere overmap scenarios (`overmap_live.scn`, `overmap_live_reopen.scn`,
`overmap_standalone.scn`) need a live Djinn resident: Mere's
`knot_overmap_live_host` example serves a disposable public-test-key fixture.
`Code/testing/knot-editor/receipts/2026-10-15_mere_overmap_live/run_overmap_live.sh` starts it,
runs the three scenarios in order (seed, fresh-process reopen, standalone
after the fixture stops) and stops every process it started. The script now lives outside
the repository (see `design_docs/DOC_POLICY.md`, "Archive and receipts"); it and the other moved
receipt scripts locate this repository from their own path (`parents[3]` or `$KNOT_SRC`), so run
them with the repository root supplied explicitly or copy them back into a `docs/receipts/<name>/`
folder first.


`workspace_forme.scn` and `workspace_forme_reopen.scn` exercise the shared Platen
session through the real menu. Run at 1100×800 with one isolated APPDATA profile,
the field-notes fixture, and a separate capture directory for each process. For
visible proportions, seed the profile with 12px source text, narrow measure and
follow-hard-wrap disabled; the normal writer-measure constraints can otherwise
override small authored ratio changes. The first run opens and pins Preview, drafts a
0.55 first-pane share, discards to 0.50 and applies 0.45. The second relies on
context navigation's already-restored pinned Preview and explicitly Unlocks to load
0.45, then Discards back to the ordinary live arrangement. It does not claim
automatic document reopening, pointer dragging or saved layout undo controls.
The Forme receipt runner (`Code/testing/knot-editor/receipts/2026-10-29_forme_workspace/run_native.py`)
creates the isolated profile and fixture, requires both successful process exit
and scenario completion, and adds a default-settings compact native check.

`macro_packs.scn` is the macro packs MP3 receipt
(`design_docs/2026-12-07_macro_packs_plan.md`). Launch it with a scratch copy of
`fixtures/macro_quotes.djot` (the scenario edits the buffer but never saves, and
asserts the file's bytes are unchanged throughout) and a fresh `APPDATA`, which
also holds the run's `Knot/command-packs`. `pack-install` copies
`fixtures/command-packs/typographer` and `overreach` from the repository root into
the capture directory's `packs/` before installing them, so set `KNOT_SRC` to the
repository root when the launcher does not start there (LaunchServices starts in
`/`):

```sh
cp scenarios/fixtures/macro_quotes.djot /tmp/knot-macro-packs-doc/
python3 scripts/run_macos_scenario.py \
  --binary /absolute/knot/target/debug/knot --prefix KNOT \
  --scenario /absolute/knot/scenarios/macro_packs.scn \
  --output /tmp/knot-macro-packs \
  --env APPDATA=/tmp/knot-macro-packs-profile \
  --env KNOT_SRC=/absolute/knot \
  --env KNOT_TEST_WIDTH=1200 --env KNOT_TEST_HEIGHT=800 \
  -- /tmp/knot-macro-packs-doc/macro_quotes.djot
```

It drives the title bar's View and Packs menus, which are top-level at 1200
logical pixels; below 1150 they collapse into the Menu.

It installs both packs and opens the Command packs panel (capture `installed`),
runs Typographer's curly-quotes command as eight edits in one undo step (`run`),
undoes it back to the original bytes (`undo`), refuses the Curation-only
`overreach` pack's source edit (`refusal`), then edits the scratch pack to single
quotes, reloads every pack and runs it again (`reload`). The windowless test
`macro_pack_scenario_edits_undoes_refuses_and_reloads` in
`apps/desktop/tests/scenario_lane.rs` runs the same file without captures.
