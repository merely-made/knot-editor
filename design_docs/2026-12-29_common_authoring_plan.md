# Common authoring in Knot

**Status: in progress, 2026-12-30.** Native owner, named review and apply,
verified refresh and passage records implemented. The product policies
below remain open.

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

## Phases and done-conditions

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

## Open product decisions

- Whether every new component requires interactive review or the host can
  grant immediate apply for a particular tool and command. The component
  entry point returns a comparison. It has no authority to commit it.
- Whether to offer unverified quote matches for manual recovery after a
  history gap. The historical pin remains intact in either case.
