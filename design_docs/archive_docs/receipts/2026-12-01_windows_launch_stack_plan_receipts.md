# Windows launch stack: receipts

## 2026-12-01, W1

Host: Windows 11 x86_64 MSVC, rustc 1.100.0, dev profile with
`CARGO_PROFILE_DEV_DEBUG=0`, isolated target directory.

Before, at `bdb2694`:

- `cargo build -p knot-desktop --bin knot`: finished in 4m 11s.
- `knot.exe` with no arguments: exit `-1073741571` (`0xC00000FD`), stderr
  "thread 'main' has overflowed its stack". The same with
  `scenarios/fixtures/field_notes.djot`, and with `RUST_MIN_STACK=16777216`.
- PE optional header, SizeOfStackReserve: 1048576.

After, with `apps/desktop/build.rs`:

- `cargo build -p knot-desktop --bin knot`: finished in 1m 16s.
- PE optional header, SizeOfStackReserve: 16777216.
- `KNOT_SCENARIO=scenarios/readme_screenshots.scn`, `KNOT_TEST_WIDTH=1280`,
  `KNOT_TEST_HEIGHT=752`, launched with `scenarios/fixtures/field_notes.djot`:
  `RESULT ok`, three captures, exit 0.
- The same scenario at the default window size: `RESULT fail`, three
  `selector click refused` lines (title-row actions folded into the compact
  menu). The binary stayed up and exited 0.
- `cargo test -p knot-desktop --test scenario_lane` with the scenario file
  unchanged: see the commit's hook and test output.
