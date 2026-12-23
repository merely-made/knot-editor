# Desktop application

Moved from `README.md` on 2026-11-30. The text is unchanged apart from link paths.

The standalone application keeps multiple documents open as tiles in a
Workbench tree, with stacks and collapsing. Readings follow the focused
document or stay pinned to one; opening an already open file activates its
existing copy. Each document supports source editing, New, Open, Save,
Save As, Reload, Compare, and an unsaved-change prompt. Each embedded
`knot-document` surface presents one document. Enter a `.djot` or `.md` path in the toolbar for Open or Save As; Save As requires a new target.
Saving checks the opened file's identity and bytes for external changes.
Compare displays read-only snapshots of your buffer and the disk text. Refresh
comparison rereads the disk; it does not reload the document or authorize an
overwrite. A buffer edited after comparison is labelled stale.
The optional Outline lists headings from the current source. Selecting a
heading selects its source range and, in editable documents, returns keyboard
focus to the editor. Uncommitted IME text is excluded from the reading.
Djot and legacy Knot documents also offer an optional live preview beside the
source. It is read-only, identifies the source it represents, and displays
renderer diagnostics. Selecting a rendered heading selects that heading's
exact source syntax and returns focus to the editor. Other rendered blocks do
not yet expose source ranges. The optional **Show folds** view is a read-only
projection of the same committed source. It preserves each collapsed
container's opening line, replaces the remainder with a labelled marker, and
offers Collapse/Expand controls. Choose **Edit source** to return explicitly
to the ordinary styled textarea; fold state never changes source, dirty state,
undo history, or saves. Folding is available for Djot and legacy Knot only.
Appearance keeps Knot's existing Tinct colors as its default and offers saved
Tabard themes in light, dark, high contrast light, and high contrast dark modes.
Choose **Appearance → Edit themes…** to open the shared Tabard workshop in the
same window. Save a user copy to the library, then choose **Apply to Knot** to
persist that theme and mode in Knot's preferences. Previewing or saving a theme
does not apply it to your document. **Back to Knot** asks about pending theme
edits; closing the application also retains Knot's unsaved-document confirmation.
Authored mode CSS is appended after Knot's semantic rules. Graph nodes use the
selected derived palette, or the clearly labelled Knot fallback when arbitrary
CSS supplies no typed graph colors.

The shared authored library is `mere/tabard/themes.json` under the operating
system's local data directory. `KNOT_THEME_LIBRARY` overrides that path for an
isolated profile or native acceptance run. An unreadable library leaves the
saved app choice intact, shows an error, and disables authoring until **Reload
theme library** succeeds; it is never replaced with an empty library. Failed
saved-theme preference writes leave the selected appearance unchanged.

Source highlighting, 12–24 px type, IBM Plex Mono or system monospace, compact
or relaxed spacing, and narrow through full writing measures remain separate
writing preferences. Their values persist in Knot's existing preferences file
and survive theme selection and document changes. Highlighting decorates editable Djot and legacy Knot source through
Cambium's existing text input; read-only, Markdown, and JSON views remain plain.
Embedded hosts opt into the `highlight` feature and
`knot_document_view_with_highlighting`, and supply their own syntax stylesheet.
Ctrl/Cmd+N creates a document, Ctrl/Cmd+O opens the entered path, Ctrl/Cmd+S
saves, and Ctrl/Cmd+Shift+S saves to the entered path.
The broader editor library has capabilities that this surface
does not yet present. The [application workspace plan](../design_docs/2026-11-02_application_workspace_plan.md)
connects those capabilities to writing, typed document relationships, saved
graph questions, coordinated presentations, evidence, review, and sharing UI,
using Cambium's reusable components. Its phases are planned work, not a list of
features already available in the standalone application.

The library's first connected-writing model retains signed assertions between
captured vault document revisions, including optional source passages, predicates,
and author-only retraction history. Assertion and retraction projections retain
their optional author-signed record times; missing times stay unknown. These
records remain separate from document
replacement and from graph presentation. Hosts must supply admitted document ids
for filtered relation reads. The desktop does not yet expose link authoring.
A catalog graph view (documents as nodes, extracted links as edges) fills the centre when
no document is open; other graph views remain planned work.

Hosts can opt into durable ordinary-file identities with `KnotFileCatalog` and
`DirectorySource::with_catalog`, then serve that source through
`KnotEndpoint::from_directory_source`. The host selects a local catalog outside
the scanned root. Registered paths retain their ids across saves and restart;
copies get distinct ids, and moved files require explicit rebind before their
new paths are registered. The default desktop and directory discovery do not
automatically create catalogs.

For file relations, `DirectorySource::capture_file_revision(id, max_bytes)`
prepares a bounded snapshot of disk bytes under a catalog ID. A host can then
explicitly sign and seal `KnotSyncEvent::CaptureFileRevision` in an admitted space
and use its operation hash in a relation endpoint. Captures stay outside editable
vault documents and publication reads; `KnotSyncStore::file_revision` reads an
exact retained capture. Later disk edits leave earlier relation targets intact.
Preparation excludes unsaved editor changes and does not replicate anything.
The host must authorize storage and disclosure of captured bytes separately.
An existing `KnotResidentSource` can issue a `KnotFileCapturePort` with an explicit
`KnotCaptureGrant` of document IDs and a byte limit. `prepare` binds the reviewed
revision to its space and writer; `retain` rechecks authority and returns a signed
operation receipt. Exact same-writer retries reuse the retained operation,
including after reopening the resident. The port does not open a vault, migrate
documents, or select a persona. Host destination selection remains required.
Capture lookup and signing share an async store gate with ordinary Knot writes
and incoming replication. Run the blocking retention port on a worker; direct
writes through the underlying Muniment handle bypass this coordination.
Desktop signing/link controls remain open; older replicas need upgrading before
reading spaces containing the new capture event.

The desktop can explicitly enable a catalog at launch:

```sh
cargo run -p knot-desktop -- --catalog-root ./notes --catalog ./state/files.redb ./notes/essay.djot
```

The document path is optional; both catalog options are required together. The
root and catalog's parent directory must already exist, and the catalog must be
outside its root. The desktop displays the current document's ID, or why it is
not catalogued. Save As creates a distinct binding for a new path. Files outside
the catalog root can still be edited and saved; catalog status does not grant or
remove file-write authority. A catalog failure never undoes a successful save.
Use the displayed retry action for catalog errors. Directory navigation, catalog
configuration within the window, and rename/rebind controls remain future work.

With a catalog enabled, **Review saved revision** prepares the current file's
saved bytes for inspection. The panel shows the document ID, path, media type,
size, and source text. Unsaved editor changes are excluded. The reading stays
historical through editing and ordinary Save; **Refresh saved revision** reads
disk again, and **Discard saved revision** clears it. Successful New, Open,
Reload, or Save As also clears the reading. Read failures replace the old
reading with an error; non-UTF-8 files are refused by this text-review panel.

The default capture limit is 1,048,576 bytes. Add `--capture-max-bytes N` alongside
the catalog options to choose another limit, including zero for empty files
only. Review keeps bytes in memory and does not sign, persist, or share them.
An owning host can launch `knot_desktop::run_desktop_with_targets` with granted
`KnotRetainPort` capabilities. `KnotResidentRetainPort::new` binds a host-selected
persona display identity to an existing resident's `KnotFileCapturePort`.
Destination choices use short labels; the selected detail shows the full persona,
space, writer, and encryption identity before Retain.
Choose a destination, then **Retain reviewed revision** to store the exact reviewed
snapshot. Retention runs on a worker and rechecks current authorization. Its
receipt identifies the original document, destination, and signed operation;
switching documents does not redirect an in-flight write. Retry reuses an exact
same-writer capture. Retaining a revision does not save the editor buffer or
select a replication authority.

The default executable supplies no destinations. Persona bootstrap and resident
selection in that launcher remain open work. The `resident-retention-tests`
feature enables the real resident integration fixture; default desktop builds
keep the editor runtime dependency disabled.

## Collection retention

Collection retention requires explicitly attaching an existing personal mere
and choosing its destination in the Collection panel. Ordinary file-only launch
does not create or select an identity. See [attachment and legacy import](../design_docs/archive_docs/2026-11-02/2026-09-30_composition_mere_retention.md).
## Native writing files, includes, and version history

Open `.djot` or `.md` files directly. Save writes the edited source text rather
than serializing from the preview, preserving author metadata and syntax the
preview does not model. Save As creates a separate file with its own catalog
identity recording the parent document and working revision. The retired
`.knot` format is refused and left untouched.

With a file catalog configured, the first accepted edit enrolls the file. Knot
follows verified file moves automatically; for uncertain moves, open the moved
file and use **Link history from** in the Catalog panel to bind the intended
history.

- **Includes and evaluation fences:** place `{include="https://example.org/part.md"}`
  before an unlabelled Djot fence (or `include https://example.org/part.md` as
  Markdown fence info), using the fence body as fallback. Mark executable Lua
  fences with `{eval="true"}` / `lua eval`, or guest intent with `{guest="true"}`
  / `lua guest`; plain `lua` fences remain passive examples. Resolve and Run
  execute only when granted by the host, and hosted runs can attach the result
  and inputs to the authored revision's evidence profile.
- **Kept versions and export:** in hosts with version retention, **Keep
  version** snapshots working text without writing to disk, and **Version
  history** opens kept text and context read-only (**Compare with live** diffs
  against the buffer; **Restore to draft** restores working text and owned
  facets as one undoable edit while leaving the file on disk until **Save**).
  **Export reviewed version** writes reviewed native source, TriG, N-Quads,
  context, or reduced portable selections to a new path without binding the
  export to the document's history.
