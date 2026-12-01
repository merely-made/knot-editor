# Small-web sites

Moved from `README.md` on 2026-11-30. The text is unchanged apart from link paths.

## Scroll sites

Choose **Site**, select **Scroll**, enter a new folder path, and select **Create site**.
The parent folder must exist. Knot creates `site.json`, `index.scroll`,
`about.scroll`, `notes.scroll`, and an empty `assets/` directory. The three pages
link to one another. **Open site** opens an existing folder; the same folder can
be passed at launch: `cargo run -p knot-desktop -- path/to/site`.

Select a page or follow one of its local preview links to edit native Scrolltext.
The preview uses Mere's Nematic Scroll engine and the committed source buffer.
**Save** retains the source's exact UTF-8 text, including existing line endings.
Save As accepts another `.scroll` filename and refuses implicit conversion to
Djot/Knot. External source changes retain the usual Compare/Reload safeguards.
Scroll syntax highlighting and a source-addressed outline remain unavailable.

**Metadata** edits the selected page's author, BCP47 language, UDC class (0–9,
default 4), UTC dates, and native Scrolltext abstract. Dates may be blank; Knot
does not invent a publication date. The supported date entry is RFC3339 with
a `Z` suffix. **Save metadata** updates `site.json` with an external-change check.
Metadata edits must be saved or discarded before changing pages or closing.
These values are separate from the body: author and dates occupy Scroll's
header lines, language is a MIME parameter, and UDC chooses status 20–29.
An abstract request (`+` before the language list) returns the abstract instead
of the body, with the resource's same metadata.

**Publish locally** captures saved pages and metadata into a process-local
snapshot and serves it at the displayed `scroll://localhost:PORT/` address.
Saving later drafts does not update it. Publish locally again to replace it;
**Stop serving** or closing Knot releases it. Choose the port before starting
(5699 by default; 0 chooses a free port). Changing the port requires stopping
and publishing again. Only IPv4 loopback is bound. A new self-signed localhost
certificate is generated per serving session, so an independent client may
require accepting a new local identity after restarting.

This is the Scroll small-web protocol and `text/scroll`, not scroll.pub. It
requires neither Turnstone nor Moot membership nor a vendor service. This initial slice
serves only the manifest's `.scroll` pages, with one language per page and a
16 MiB total snapshot limit (1 MiB per body or abstract). Assets, nested page
paths, automatic language variants, persistent releases and external hosting
remain separate native-listener work. The saved-site build controls below add
cross-format output. Preview links navigate plain local
page paths; external links and section jumps are displayed but not followed.
The engine reports its input-link rendering limitation in the preview.

Validation and the independent-client receipt are recorded in the
[Scroll site plan](../design_docs/archive_docs/2026-11-02/2026-09-11_scroll_site_authoring_plan.md).
With the sibling Gemot checkout available, run the reusable site's focused tests with
`cargo test --manifest-path ../gemot/crates/site-host/Cargo.toml`.

## Gemini, Spartan and Micron files

Choose **Gemini** or **Spartan** before creating a site. Both create native
Gemtext `index.gmi`, `about.gmi` and `notes.gmi` files. Their previews use the
shared native renderer. **Publish locally** serves exact saved bytes through
the corresponding shared protocol server (Gemini TLS on port 1965 by default,
Spartan TCP on port 300; use 0 for an available port). Static Spartan sites
refuse uploads and never execute page files. The same explicit snapshot,
replacement, loopback and Stop boundaries apply as for Scroll.
Spartan site previews recognize native `=:` prompts and open the submission
composer; following a prompt does not send its body.

Knot also opens `.gmi`/`.gemini` and `.mu`/`.micron` ordinary files. Micron
editing and exact saves preserve the native source. Preview uses Nematic's
source preserving native projection for qualified headings, inline emphasis,
ordinary native links and tables; unsupported controls and styles stay visible
with diagnostics. The embedded NomadNet server and remote Micron request client
are optional: build with `cargo run -p knot-desktop --features retinue` to enable
them. Without that feature, Micron authoring, local form review and snapshots
remain available; embedded serving and sending requests report that the backend
is unavailable.
Gemtext, Micron and Scrolltext cannot be converted by renaming a Save As target.

The submission controls prepare either a saved file for **Titan** or a typed
**Spartan** body. Review the target, MIME, byte count, digest and exact body,
then choose **Send reviewed bytes**. Preparation does not connect. A review
holds immutable bytes even if the file later changes. Sending consumes it;
redirects are returned as receipts and are not followed automatically. Titan
accepts an optional masked token, which is cleared on sending or cancellation.
It uses durable first-contact certificate pins; a changed certificate refuses
an upload. A timeout can leave the remote outcome unknown, so check the endpoint
before preparing a retry. This first Knot upload surface does not select client
certificates. A compatible endpoint may require one; Turnstone has a separate
identity-selection flow.
Reply status and metadata remain visible after sending. Nonempty response
bodies appear as inert text, limited to 8 KiB with a visible truncation notice.

The [native small-web plan](../design_docs/2026-11-02_small_web_authoring_plan.md)
records tests, independent client receipts, remaining Micron/Reticulum gates,
and the separate Djinn persistent-serving proposal. The site-library Gemini
implementation was browsed with Lagrange 1.21.1; ordinary readers need neither
Turnstone nor Moot membership.

## Publish Micron through an existing server

The site library can export a saved Micron site without the Retinue backend:

```sh
cargo run --manifest-path ../gemot/crates/site-host/Cargo.toml --no-default-features \
  --example export_nomadnet -- path/to/site path/to/new-export
```

The input can also be a saved `PublishedSnapshotV1` JSON file. The destination
must be new, with an existing parent. It contains `snapshot.json` and exact saved
bytes under `pages/`; exporting neither opens a listener nor changes a live node.
Later edits to the source site do not change this export. Make a new export for
each publication, and explicitly select it in the server you operate.

An existing NomadNet or MeshChatX node can host the exported page files. Keep them
non-executable and retain the node's own persistent identity. Knot does not need
to implement the reader's network stack to author those files. The export does
not convert other source formats into Micron or include arbitrary site assets.

For a Python-free runtime, the optional
[Go launcher](../tools/knot-nomadnet-go/README.md) validates an export and starts an
already-installed Reticulum-Go page server with a private copy of the saved
pages. You supply the server's config and persistent identity path explicitly.

The [backend independence plan](../design_docs/archive_docs/2026-11-02/2026-09-29_nomadnet_backend_independence.md)
separates local tests from independent-client and constrained-network acceptance.
Test the site library with both configurations:

```sh
cargo test --manifest-path ../gemot/crates/site-host/Cargo.toml --no-default-features
cargo test --manifest-path ../gemot/crates/site-host/Cargo.toml --no-default-features --features retinue
```

On a memory-constrained machine, use `CARGO_BUILD_JOBS=1` and
`CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0` for these focused checks.
The site crate is a separate workspace and does not build the desktop renderer.

## Saved-site history

Optional saved-site history is enabled with
`cargo run -p knot-desktop -- --site-history path/to/history path/to/site`.
Choose **Site → Checkpoint saved site** (or the site tile's button) after saving
source and metadata. The explicitly selected directory holds plaintext V1
snapshots and their checkpoint journal; ordinary launch attaches no history
store. Embedded hosts can supply another Muniment backend through
`DesktopLaunch::site_history`, with their own capacity and sealing policy.
Standalone capacity is configurable with `--site-history-revisions` and
`--site-history-journal-bytes` (defaults: 10,000 checkpoints per site and an
8 MiB journal). Capacity refusal retains all existing revisions.
Checkpoints include files edited by hand, never start serving, and never restore
over working files. Folder identity binds local history: moving the site starts
a separate history. Revision list/load APIs are available through
`knot_site::history`; a history browser and restore UI are subsequent work.

## Saved-site generation

Saved-site generation is available in the site tile. Select Gemtext, Scroll,
Markdown or HTML and a new export folder, then choose **Build artifact**.
Save source and metadata first. Conversion changes need explicit opt-in;
native byte preservation applies to the matching native output. Building
exports a checked artifact and does not start the local publisher. Micron
conversion is unsupported; its existing native publication remains available.
