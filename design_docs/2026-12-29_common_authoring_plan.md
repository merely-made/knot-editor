# Common authoring in Knot

**Status: 2027-01-01.** Desktop and endpoint verified. Turnstone owns the receiving command. Reviewed notebook imports are implemented by the sealed owner.

## Decisions

Applies Eidetic's authoring D1 to D8, recorded in
`repos/eidetic/design_docs/eidetic_docs/implementation_strategy/2026-12-29_authoring_plan.md`.
Knot owns the document session, write posture, composition, checkpoint,
selection, undo and eventual save. A tool proposes edits, even when the
host lets a trusted pack run without a separate review screen.

The portable contract is in
`repos/graphshell/design_docs/graphshell_docs/implementation_strategy/2026-12-29_common_authoring_plan.md`.
The host binds the grant to a specific tool and source, and keeps the
request, preview and outcomes outside the granted text windows.

- **D1. Scoped immediate application (Mark, 2026-12-30).** Refines eidetic:authoring D4. “Also let users grant immediate apply to a specific tool version, command and scope. Revoke on update.”

  Links: area Authoring · draws on eidetic:authoring D4 · plans common-authoring · summary Review by default and bind any exception to exact bytes, operation and scope.

- **D2. Reattachment (Mark, 2026-12-30).** Refines eidetic:authoring D3. “Offer matching passages for manual reattachment. Record the user’s choice as new evidence and preserve the historical citation. (Recommended)”

  Links: area Authoring · draws on eidetic:authoring D3, eidetic:authoring D6 · plans common-authoring · summary A match is only a candidate until the user attests a location.

- **D3. Evidence home (Mark, 2026-12-30).** Applies eidetic:authoring D3. “Use one shared local evidence store per user for the same notes, respect explicit profile overrides, retain existing evidence. (Recommended)”

  Links: area Authoring · draws on eidetic:authoring D3 · plans common-authoring · summary Share the default private index while respecting profile boundaries.

- **D4. Notebook owners (Mark, 2027-01-01).** Applies graphshell:personal-meres D2 and D19. “Keep each open draft and clip destination bound to its original Mere. Let people open another notebook alongside it through its owning provider.”

  Links: area Authoring · draws on graphshell:personal-meres D2, graphshell:personal-meres D19 · plans common-authoring · summary Resolve composition and notebook operations against one home. Never retarget a file Save.

- **D5. One use draft (Mark, 2027-01-01).** Applies graphshell:personal-meres D8 and D16. “Have the receiving app offer a bounded view of its current draft, confirm the exact proposed edits there and use normal undo. Save stays explicit.”

  Links: area Authoring · draws on graphshell:personal-meres D8, graphshell:personal-meres D16 · plans common-authoring · summary A local owner confirms the comparison and may revoke an offer.

- **D6. Import a saved note (Mark, 2027-01-01).** Applies graphshell:personal-meres D27–D29 and D33. “Copy the saved title and source exactly, including embedded addresses. Keep signed relations and evidence with the original. Offer verified common-graph links separately.”

  Links: area Authoring · draws on graphshell:personal-meres D18, graphshell:personal-meres D27, graphshell:personal-meres D29, graphshell:personal-meres D33 · plans common-authoring · summary Ask the sealed owner for a fresh note at a reviewed source head.

## Phases and done-conditions

- **Desktop.** Admit local components by content, explicitly scope each run,
  compare, cancel, apply, revoke and refresh against the recorded history.
  A changed component must not inherit immediate application.
- **Continuity.** Two appends to one note retain two current locations after reopening.
  Recheck a manual choice against the current document. Never infer an edit
  from matching text after a gap. Track ordinary editor operations and
  verified batches with the same committed-edit evidence.
- **Owner.** Desktop pack runs retain their explicit whole-source context and
  run provenance. Lower their commands to one typed request. A stale or
  invalid submission leaves input, undo and checkpoints alone. Apply
  through the existing pre-macro path exactly once.
- **Portable access.** A selected-text grant exposes only granted material.
  Bind a reply to the captured source. Recheck access and composition at
  application. Refresh is separate and leaves the original preview intact.
- **Command handoff.** Bind the tool and exact target to a private offer.
  Exercise the compiled guest through a named command, carry its call
  identity through review and check cancellation, stale context, revoked
  access and owner receipts. Retain the original comparison on refresh.
- **Clip completion.** Force citation storage to fail after a successful
  note write. Preserve the saved revision and distinguish the failed
  citation from a refused edit. Verify against Turnstone's receiver in
  `repos/turnstone/design_docs/2026-12-30_authoring_commands_plan.md`.
- **Retained passages.** An exact citation can reopen offline. Its original
  edition and span stay fixed. Verified continuations are distinct from
  possible matches after external edits. Copying and rewriting cannot
  silently transfer an existing citation. Keep the source free of IDs.

### Reviewed notebook import

The trusted Mere window requests a catalog and review, with a separate
approval for the destination audience. Knot reopens both requested
histories with that persona’s custody, rechecks the saving head, paired
devices, destination state and authority, then authors an independent
note. Verify the new head, exact saved bytes, media type and title after
reopening. Reject conflicting, incomplete or stale versions, an unknown
destination audience, and attempts to substitute a different notebook.
Keep the source, signed relation assertions, passage evidence and unsaved
edits in place. Only separately confirmed graph endpoints can participate
in link copying. A sealed note does not expose a graph endpoint by title.

## Desktop and notebook provider

Editing Tools → Browse Meres selects the composition notebook and its relation
view. The original persona vault, space, writer configuration and note addresses
still identify the default. Additional vault paths, spaces and resident logs
include the chosen home. A remembered open must not create an empty substitute.
The two explicit launch options `--mere-root` and `--mere-persona` still work.

With the `door-custody` feature, run
`knot_endpoint notebook-provider <root> <persona UUID> <additional Mere UUID> <source byte limit>`
for each extra history to serve alongside the default provider. Djinn must
admit that provider for `knot/<persona UUID>/<additional Mere UUID>`.
The route and source address include both identifiers. Launching the provider
does not widen policy, enable sync or import writers from the personal default.

Offer selected text once shares only the chosen span after a read request.
Review and Apply recheck the working revision and write posture. A changed
selection, refusal or closed connection ends the offer. The owner retains
the rest of the document, file path, evidence, undo history and Save.
The cross-application contract lives in
`repos/graphshell/design_docs/graphshell_docs/implementation_strategy/2027-01-01_personal_meres_plan.md`.

## Findings

- 2026-12-30. In `crates/knot-editor/src/endpoint.rs`,
  `append_clip_to_current` saves the text before calling the citation
  index. A failed index update does not undo the save. On the existing V2
  endpoint the diagnostic is only a signal to re-read the original note.
  Compare the exact post-edit revision and changed base before reporting
  partial completion. A lost reply is not a refusal or a reason to resend.

- 2026-12-29. `apps/desktop/src/command_packs.rs` decodes a complete run
  before `KnotDocumentSurfaceState::apply_macro_batch`. This is the
  application boundary, distinct from recording the run or saving a file.
- 2026-12-29. The previous `clip_evidence/citations.rs` resolver accepted
  a sole surviving whole-line quote in another revision. A copy can
  satisfy that test when the original was rewritten. A quote cannot
  establish identity.

## Progress

- 2027-01-01. Both Windows shared-history tests passed with a real resident:
  the original vault still served two Knot clients and an additional notebook
  reopened on its own history. Eight focused startup and draft checks passed.

- 2026-12-29. Traced the two owner paths and the citation ambiguity.
- 2026-12-29. Command packs submit a typed request carrying the pack
  digest. Source changes use the macro checkpoint and existing undo
  boundary. Selection grants disclose relative UTF-8 windows. TextReview
  retains both views, refreshes into a separate request on verified history
  and asks the caller to recheck the grant at application.
- 2026-12-29. Retained passages use private versioned sidecars, keyed by
  document and edition. The legacy citation digest names a referenced
  part. A verified move records its predecessor, copies derive new IDs,
  and an unknown change detaches. Ordinary selections do not write
  evidence. The versions hook records installed batches where the
  citations feature and a private evidence root are present. Turnstone
  configures both. Standalone desktop versions do not configure that
  store. A file observed without an edit history is not silently remapped.
- 2026-12-29. A full replacement can continue a retained part only when
  the owner names a continuity decision, identifies the prior occurrence
  and proves the installed replacement matches the entire prior span.
  A changed quotation does not replace the historical citation.
- 2026-12-29. Desktop `authoring::propose` binds a Wasm invocation to
  the SHA-256 identity of its exact bytes, requested scope and source
  stamp. A host callback authorizes disclosure. The result is a private
  TextReview, not a command-pack invocation or a file write.
- 2026-12-29. Verified the desktop handoff using Graphshell's compiled
  line-ending component. Denial prevents disclosure; the bounded reply
  leaves adjacent line endings untouched and review precedes application.

- 2026-12-30. [Desktop authoring commands](../apps/desktop/src/authoring/commands.rs)
  bind the admitted component and source to a single Hest offer. Incipit
  returns a ticket for review and another for applying the private
  comparison. A refreshed proposal has a fresh identity and requires
  reauthorization. Applying to the live document does not imply saving.
- 2026-12-30. [Clip append](../crates/knot-editor/src/clip_evidence/append.rs)
  gives the owner and its caller the same expected note bytes and range.
  The endpoint test blocks just the citation index and replays the old
  base to verify a single write.
- 2026-12-30. [Editing tools](../apps/desktop/src/authoring/desktop.rs)
  in View > Command packs checks the local text component, installs an
  immutable copy, and separates selection and whole-document grants.
  The immediate-apply exception is for one installed version, command and
  scope. Reinstallation removes it. A changed file or revoked installation
  cannot authorize an outstanding comparison. The [desktop scenario](../scenarios/portable_tools.scn)
  ran with a compiled tool: review, apply, disk unchanged, undo.
- 2026-12-30. [Editor history](../crates/knot-document/src/source_edit/history.rs)
  uses the observed field intent, the selection and a checked after-image.
  An opaque edit breaks the refresh chain. The desktop now writes file
  evidence independently of the version vault. The default home is the
  per-user data directory under `turnstone/knot-evidence`, the existing
  Turnstone store. An explicit `KNOT_EVIDENCE_ROOT` or isolated profile
  stays separate. [Reattachment](../apps/desktop/src/authoring/passages.rs)
  displays candidate occurrences; the user selects the exact range. A
  changed note invalidates the choice. Preserve the original citation.
- 2026-12-30. The [endpoint](../crates/knot-editor/src/endpoint.rs) now
  records an append against its known before-image for file and blob
  evidence. Even two identical clips retain separate locations. Chirograph
  V3 reports both post-save effects against the call and note revision.
  V2 clients retain their original action and diagnostic.
- 2026-12-30. With the compiled line-ending component and the peer endpoint,
  21 desktop and 14 editor checks passed. These included installation
  replacement, stale review and explicit refresh, typing in a file,
  overlapping quote choices, stale manual recovery, repeated appends and
  the previous clip action. Opaque history still requires manual recovery.
- 2026-12-30. The embedded restore check exposed an ownership conflict:
  Cambium's command log delegates undo to a host. The document view must
  observe key intent without turning on that log or consuming the edit or
  clipboard. The mounted history test now checks restore, undo, redo,
  ordinary typing, verified refresh history and undo of that typing.
- 2026-12-30. Rootstock's focused field moves the caret via a mutable
  slot. Using the general mutation escape hatch advanced the source
  revision on a click, breaking refresh. Use the layout-selection access
  for this slot and for restoring navigation selection. Retain the general
  mutation guard. After both fixes the 87 document tests and 35 focused
  editor/desktop checks passed. The native scenario verified undo and
  refresh across typed input. A separate headed run confirmed a detached
  citation and preserved its identity through typing and the reviewed edit.
  Read the scenario result, not the process exit code.
  The [native regression](../apps/desktop/tests/reattach_clip.rs) runs
  [reattach_clip.scn](../scenarios/reattach_clip.scn) in an isolated profile.
  Set `AUTHORING_COMPONENT` to the compiled `authoring_line_endings.wasm`
  and run `cargo test -p knot-desktop --test reattach_clip -- --ignored`.
  It checks the historical range, the chosen location and the location
  in the refreshed text against the same passage ID. The file on disk
  must still be the outside edit.
- 2027-01-01. [Knot’s import owner](../crates/knot-editor/src/imports.rs)
  serves the trusted Mere window from the desktop notebook, additional
  notebook provider and resident-backed sync host. It opens existing
  histories only. The [shared-history tests](../crates/knot-editor/tests/shared_history.rs)
  verify review through the admitted connection, a single confirmed
  installation, withdrawal, a stale source and a changed destination.
  Reopening preserves whitespace, line endings and an embedded address
  under a fresh note ID. A listed personal destination with an unknown
  device audience is refused, even if general access widening was approved.
