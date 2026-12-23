# Windows launch stack

**Status (2026-12-23):** W1 landed; W2's label is ruled and changed, its
default-size half is open.

The unoptimized `knot` binary could not start on Windows: its main thread
overflowed the 1 MiB stack Windows reserves by default. Found while taking
README screenshots on a Windows 11 x86_64 MSVC host.

## Phases and done-conditions

- **W1, reserve a larger main-thread stack on Windows.** Done when a dev-profile
  `knot.exe` carries a 16 MiB stack reserve in its PE header, launches with no
  document and stays up, and a headed scenario run over
  `scenarios/fixtures/field_notes.djot` ends `RESULT ok`. Landed 2026-12-01 as
  `apps/desktop/build.rs`, the same reserve and link arguments Ortet and
  Turnstone use.
- **W2, one preview scenario for both lanes.** Done when
  `scenarios/source_beside_preview.scn` ends `RESULT ok` in a headed Windows
  run at the default window size and in
  `every_step_9_scenario_passes_through_the_real_desktop_controls`. Mark
  ruled on 2026-12-23 that both controls are called "Show Preview". Open: at
  the default width the title row folds the toggle into the compact menu (see
  Findings).

## Findings

- 2026-12-01, `bdb2694`: dev-profile `knot.exe` exits `0xC00000FD` with
  "thread 'main' has overflowed its stack" within seconds of launch, with no
  document and no scenario. Its PE stack reserve was 1,048,576 bytes.
  `RUST_MIN_STACK` in `.cargo/config.toml` does not reach the main thread; it
  sizes spawned and test threads.
- 2026-12-01: `scenarios/source_beside_preview.scn` cannot pass a headed run.
  It clicks `role:button Show Preview`. The native title row labels that
  toggle "Show following Preview" (`apps/desktop/src/workspace.rs`, the
  title-row `reading_toggle`), and below `CollapsePreferences::menu_below`
  (1150) it folds the title-row actions into the compact menu; the default
  window is 1100 wide. The windowless lane still passes, because its harness
  presents the toolbar's "Show Preview". Renaming the click to "Show
  following Preview" passes headed at 1280 wide and fails the windowless
  test, so it was not landed. `composition.scn`, `font_roles_apply.scn` and
  the `relationship_*.scn` scenarios carry the same click; they were not run.
- 2026-12-01: `scenarios/readme_screenshots.scn` needs `KNOT_TEST_WIDTH=1280`
  for the same reason. Its header now says so.

## Progress

- 2026-12-01: W1 landed. Receipts in
  `archive_docs/receipts/2026-12-01_windows_launch_stack_plan_receipts.md`.
- 2026-12-23: the native title row's toggle reads "Show Preview" and "Hide
  Preview", as the toolbar's does, so the scenarios that click it can pass in
  a headed window of 1150 px or wider.
- 2026-12-23: `scenarios/source_beside_preview.scn` ends `RESULT ok` in a
  headed Linux window at 1200 by 800 (`KNOT_TEST_WIDTH=1200`, T-PC, Mutter
  without a screen), and the button then reads "Hide Preview". The default
  width and Windows were not run.
