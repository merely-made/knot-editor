# Knot Editor

Knot Editor is a files-in-place, local-first native-source editor for Djot,
Markdown, Scrolltext and Gemtext. It can run as a
standalone desktop application or contribute the same retained document
surface to hosts such as Turnstone.

<p align="center">
  <img src="assets/screenshots/source-beside-preview.png" alt="Knot Editor with field_notes.djot open: Djot source with highlighted headings on the left and its rendered live preview on the right" width="900"><br>
  <sub>A Djot document and its live preview, side by side.</sub>
</p>

Knot owns document authority: opening, editing, saving, revisions, evidence,
vaults, peer replication, and publishing.
[Mere](https://github.com/merely-made/mere) supplies the graph.
[Graphshell](https://github.com/merely-made/graphshell) supplies the host
toolkit: Cambium and its desktop host.
[Genet](https://github.com/merely-made/genet) lays out and paints the
document. Dramatis supplies identity and custody, Eidetic durable storage,
Murm transport and live sync, and Distillery model execution.

## Native writing files

Open a `.djot` or `.md` file directly. Save writes the edited source rather than
recreating it from the preview, so author-supplied metadata and constructs the
preview does not understand stay in the file. Save As makes a separate file.
In the catalog, that file gets its own identity and records the original
document and exact working revision as its parent.
The retired `.knot` format is refused; Knot leaves those files untouched.

With a file catalog configured, the first accepted edit enrolls the file.
Knot follows a move when it can verify continuity. For uncertain moves, open
the new file and check the Catalog panel for possible previous bindings. Use
**Link history from** only for the binding you intend to carry over.

For an include, put `{include="https://example.org/part.md"}` before an
unlabelled Djot code fence, or use `include https://example.org/part.md` as the
Markdown fence info. The fence body is the fallback. For a computation, put
`{eval="true"}` before a `lua` fence in Djot, or use `lua eval` in Markdown.
Use `{guest="true"}` or `lua guest` for guest intent. A plain `lua` fence is an
example. Resolve and Run operate only when the host grants those actions;
copying the file to another editor does not carry that authorization.

In a host with version retention, **Keep version** captures the current working
text without saving it to the file. **Version history** opens kept text and its
context read-only. Choose **Compare with live** to review the changes. If the
host offers **Restore to draft**, it changes the working text and its owned
facets in one undoable edit. It leaves the file and relationship changes alone.
Use **Save** separately to write the file and publish owned facets through the
document owner, even when automatic history is off. If custody is locked, the
file can still save, but restored facets stay unsaved. To export, review an
exact native source, TriG, N-Quads, or context export, or a reduced portable
selection. Check the private identifiers or omissions shown in the review.
Enter a new destination, then choose **Export reviewed version**. Exporting
does not bind the destination to the document's history.

Hosted Knot can supply an already-produced Resolve or Run result and its exact
inputs to the host's evidence profile. The record is tied to the authored
revision. Keeping a version does not fetch or run anything, and a plain
native export does not carry that evidence or grant.

## What runs today

The desktop app keeps several documents open as tiles in a Workbench tree.
Each document has source editing with New, Open, Save, Save As, Reload and
Compare, an optional Outline, a read-only live preview beside the source, and
a read-only fold view. Djot and Markdown have native previews; folds cover
Djot. The app
also opens Scrolltext, Gemtext and Micron files. It creates Scroll, Gemini and
Spartan sites, previews them, and serves a saved snapshot on loopback.
Appearance takes saved Tabard themes in light, dark and high-contrast modes.

The broader editor library has capabilities this surface does not yet
present. The
[application workspace plan](design_docs/2026-11-02_application_workspace_plan.md)
connects them; its phases are planned work.

## Workspace

- `crates/knot-document`: the narrow one-document model and reusable Cambium
  surface.
- `gemot-site-host`: shared native site folders, checked snapshots, history,
  serving and format generation, supplied by Gemot. Knot owns the authoring
  controls and `knot_site` client; the donor `crates/knot-site` is retired.
- `crates/knot-file-catalog`: durable file identities without the editor's
  preview, publishing, or replication dependencies.
- `crates/knot-versions`: kept versions of Djot and Markdown documents, shared by
  the desktop and Turnstone.
- `crates/knot-capture`: lightweight host-issued retention targets and receipts.
- `crates/knot-composition`: selected-material schema, host-issued collection
  capability and offline WordNet conversion. Desktop collection
  records live in Knot's signed, sealed mere, not a separate plaintext store.
- `crates/knot-readings`: the sandboxed Lua reading lane over typed document
  snapshots, the Mora sound reading and the portable metre scene exporter
  (below).
- `crates/knot-editor`: file, vault, evidence, sync, publishing, and
  Graphshell-facing authority.
- `apps/desktop`: the standalone native host for `knot-document`.
- `crates/knot-sync`: Knot's sync grammar, fold and operation store over
  Stickleback, with no graph or host crate.
- `crates/mora`: a prosody engine (syllabification, syllable weight in morae,
  meter, rhyme and other sound kinship). `no_std`, and excluded from the root
  workspace like `knot-document`.
- `crates/mora-cmudict`: an offline CMUdict pronunciation provider for `mora`.
- `crates/reference-data`: opt-in, validated local lexical reference packs.

## Build

The workspace builds on stable Rust (`rust-toolchain.toml`) with MSRV 1.97.1,
and takes Mere, Graphshell and Genet from git on their `main` branches.

```sh
cargo test --manifest-path crates/knot-document/Cargo.toml
cargo test -p knot-editor --lib
cargo test -p knot-desktop
```

Launch an untitled document with `cargo run -p knot-desktop`, or append
`-- path/to/document.djot` to open a file at startup.

The embedded NomadNet server and remote Micron requests are optional:
`cargo run -p knot-desktop --features retinue`.

The Git note at `refs/notes/resolved` records the lockfiles used for the
application and library builds. After fetching that notes ref, run
`house resolved show HEAD --write` to restore them. `knot-document` is an excluded nested workspace
so a surface-only consumer can resolve it without paying for the sync and
publishing graph.

## Embedding

Hosts mount the `knot.document.v1` surface through Genet's generic retained
surface contract. The host owns placement, focus, windowing, and shell policy.
Knot continues to own the document and rechecks every requested effect.

## Guides

- [Desktop application](docs/desktop_application.md): documents, compare,
  folds, themes, file catalogs, saved-revision review and retention.
- [Small-web sites](docs/small_web_sites.md): Scroll, Gemini, Spartan and
  Micron authoring, local publishing, site history and exports.
- [Readings and metre](docs/readings_and_metre.md): reading vocabularies,
  lenses and the portable metre exporter.

## History

The source history was extracted from Mere with path-preserving Git history.
The earlier plans remain under [`design_docs`](design_docs), archived ones in
`design_docs/archive_docs/`; three older receipts remain in
[`crates/knot-editor/docs`](crates/knot-editor/docs). Run receipts live outside the repository, in
`Code/testing/knot-editor/` (see [`design_docs/DOC_POLICY.md`](design_docs/DOC_POLICY.md)).

The 2026-11-03 Distillery source cutover is coordinated in
`mere/design_docs/mere_docs/implementation_strategy/2026-10-31_distillery_extraction_plan.md`.
The `esp` crate keeps its name in the renamed supplier repository; locked native
checks and selected-source audits are recorded separately from headed acceptance.

Live sessions use `murm-sync`; Stickleback 0.4 supplies local storage and
admission. Knot enables the network crate only with `peers`. The coordinated
receiving scope is Murm's transport consolidation plan, T7.

## License

Knot Editor is licensed under MPL-2.0.

## Local checks

Enable the commit checks with `prek install --allow-missing-config`; run
`prek run --all-files` alongside the existing local gates. Check definitions
live in `.pre-commit-config.yaml`, with source-size exclusions and exceptions
in `line-ceiling.toml`. Shared house style and rollout: `mere/design_docs/mere_docs/implementation_strategy/2026-10-30_house_style_plan.md`.
