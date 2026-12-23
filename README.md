# Knot Editor

Knot Editor is an experimental files-in-place, local-first source editor for
Djot, Markdown, Scrolltext, Gemtext, and Micron. It runs as a standalone
desktop app and mounts the same retained document surface inside hosts such as
[Turnstone](https://github.com/merely-made/turnstone).

<p align="center">
  <img src="assets/screenshots/source-beside-preview.png" alt="Knot Editor with field_notes.djot open: Djot source with highlighted headings on the left and its rendered live preview on the right" width="900"><br>
  <sub>A Djot document and its live preview, side by side.</sub>
</p>

Knot owns document operations: opening, editing, saving, revision capture,
evidence bindings, vaults, peer sync, and small-web site authoring.
[Mere](https://github.com/merely-made/mere) holds the linked-data graph,
[Graphshell](https://github.com/merely-made/graphshell) and
[Cambium](https://github.com/merely-made/cambium) supply the host contract and
GUI toolkit, [Genet](https://github.com/merely-made/genet) lays out and paints
documents, Dramatis handles identity and custody, Eidetic handles storage, Murm
handles live sync, Gemot supplies `gemot-site-host`, and Distillery supplies
optional model execution.

## Status

Working desktop and embeddable prototype.

- Opens multiple documents as tiles in a Workbench tree with New, Open, Save,
  Save As, Reload, Compare, Outline, read-only live preview (Djot and
  Markdown), read-only structural folds (Djot), and Tabard themes. The retired
  `.knot` format is refused.
- Authors, previews, and locally serves Scroll, Gemini, and Spartan site
  snapshots through Gemot's `gemot-site-host`, with optional NomadNet / Micron
  support behind `--features retinue`.
- Hosts mount the `knot.document.v1` surface through Genet's retained surface
  contract while Knot retains document authority.
- Broader connected-writing, link-authoring, and workspace surfaces are tracked
  in [`design_docs/2026-11-02_application_workspace_plan.md`](design_docs/2026-11-02_application_workspace_plan.md)
  and [`design_docs/README.md`](design_docs/README.md).

## Workspace

| Path | Package | Role |
| --- | --- | --- |
| `apps/desktop` | `knot-desktop` | Standalone native desktop host |
| `crates/knot-document` | `knot-document` | Nested workspace: single-document model and reusable Cambium surface |
| `crates/knot-editor` | `knot-editor` | File, vault, evidence, sync, publishing, and Graphshell-facing authority |
| `crates/knot-file-catalog` | `knot-catalog` | Durable file identities independent of preview or sync dependencies |
| `crates/knot-capture` | `knot-capture` | Host-issued file revision capture targets and signed operation receipts |
| `crates/knot-composition` | `knot-composition` | Selected-material schema, host collection grants, and offline WordNet import |
| `crates/knot-readings` | `knot-readings` | Sandboxed Lua readings, Mora prosody readings, and portable metre scenes |
| `crates/knot-sync` | `knot-sync` | Sync grammar, fold, and operation store over Eidetic's Stickleback |
| `crates/mora` | `mora` | `no_std` prosody engine (nested workspace: syllables, morae, metre, rhyme) |
| `crates/mora-cmudict` | `mora-cmudict` | Offline CMUdict pronunciation provider for `mora` |
| `crates/reference-data` | `reference-data` | Validated local lexical reference packs |

## Build and run

Builds on stable Rust (`rust-toolchain.toml`, MSRV 1.97.1), resolving family
dependencies from git on `main`. `Cargo.lock` is untracked; restore a commit's
recorded lockfiles (including nested workspaces) from git notes with
`house resolved show HEAD --write`.

```sh
cargo run -p knot-desktop                            # untitled document
cargo run -p knot-desktop -- path/to/document.djot   # open a file
cargo run -p knot-desktop --features retinue         # enable NomadNet / remote Micron

cargo test --manifest-path crates/knot-document/Cargo.toml
cargo test -p knot-editor --lib
cargo test -p knot-desktop
```

Enable commit hooks with `prek install` and run `prek run --all-files`.

## Guides

- [Desktop application](docs/desktop_application.md): Workbench editing,
  compare, folds, themes, file catalogs, native includes/eval fences, and kept
  versions.
- [Small-web sites](docs/small_web_sites.md): Scroll, Gemini, Spartan, and
  Micron authoring, local publishing, site history, and exports.
- [Readings and metre](docs/readings_and_metre.md): reading vocabularies,
  lenses, and the portable metre scene exporter.

## License

MPL-2.0 ([`LICENSE`](LICENSE)).

---

*This readme is periodically refreshed with an automated workflow. I edit as needed but take it with a grain of salt!*
