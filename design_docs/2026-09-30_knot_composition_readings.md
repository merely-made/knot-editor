# Composition readings: lexical connections, sound, and collected material

**Retention correction:** [Knot's own mere](archive_docs/2026-11-02/2026-09-30_composition_mere_retention.md)
is now the collection authority. The plaintext-store description and native
receipts below record the first prototype, not the corrected storage route.
The sidecar is retained only as an explicit legacy import source.

Status: first implementation slice, with model/integration checks and a scoped
native sound-and-collection capture. This is not a complete third-party plugin
system or acceptance of every reference workflow and viewport.

## Personal relation reading (2026-10-16)

**Status: bounded consumer qualified, 2026-10-16.** Mere's link-model P3
supplier is published at `2ecc0f27840`. Knot starts at `93b16da3574`; its root lock
advances that supplier while preserving the qualified Genet, Dramatis and
Netrender revisions. The phase contract lives in
`mere/design_docs/mere_docs/technical_architecture/2026-10-15_link_model.md`.

The existing authenticated personal-vault startup path now lends its validated
relation projection to Readings before handing the owner to resident composition.
This is a read-only snapshot, separate from extracted document hyperlinks and
remote Mere overlay relationships. Only valid history visible through admitted
documents is adapted, preserving full signed operation, signer and space IDs,
direction, predicate, qualification/evidence and optional source clocks. Knot
does not yet expose an immutable public projection revision; the shared view
reports that absence explicitly.

Readings uses the same link-scoped Cambium List/Timeline component as Graphshell,
with held/history and transient layout controls. It offers no source mutation
actions and does not initialize a store when no personal authority is attached.
The qualification receipt (`Code/testing/knot-editor/receipts/2026-10-16_opened_link/checks.json`)
records source `485afc17e6e`, signed fixture operations and a real checkpoint/reopen.
The six-member root workspace passed 694 tests (four existing ignores) on
`f17c3e808f8`; the final presentation source passed the focused signed-history
scenario and desktop example build. Native seed and a separate native process
both passed 37 frames and two captures at 1100 × 900 logical pixels. All four
captures were reviewed. They show held/withdrawn authored spans, an undated
reverse assertion, full assertion/signer/space handles, qualification/evidence
and truthful source availability. The exact IDs survive the separate process.
Host detail wrapping was corrected after image review; Timeline labels remain
compact so they do not overlap the compiled row geometry.

**Historical storage finding (2026-10-16):** At that qualified revision,
`sync.rs::save_checkpoint_with_cipher` wrote the complete projection checkpoint
as JSON to `RedbBackend`.
The fixture database contains its qualification text in plaintext. The vault
and signed operation path do not establish checkpoint confidentiality; this
receipt qualifies signed history and encrypted-vault reopening only. A separate
storage change was required to seal personal checkpoints and define existing
checkpoint handling before full at-rest confidentiality could be claimed.
Opening the store can also change database bytes without changing assertion
identities.

At that qualification, automatic relation refresh after startup, authoring UI,
checkpoint sealing, renderer release, physical-peer acceptance and the excluded
`knot-document`/`knot-site` standalone workspace gates remained separate work.

### Checkpoint confidentiality repair (2026-10-22)

**Qualified for local storage and windowless receiving on macOS:** source
`16a4b482defc00bd79862303b00d281749c4bef8` passes the root workspace gate
(755 passed, six ignored) and the separately enabled resident-retention target
(one passed). The checkpoint confidentiality receipt (`Code/testing/knot-editor/receipts/2026-10-22_checkpoint_confidentiality/qualification.json`)
records exact source hashes, failure controls, process reopening and independent
review. Consumer repins and native/physical-peer acceptance remain separate.
The user selected both personal and communal storage protection, including
existing plaintext checkpoints and persisted communal keys, and regeneration
from authenticated signed history rather than adopting a legacy snapshot as
authority.

Both profiles seal checkpoints under a separate local-purpose key derived from
the owning unlocked `KnotVault`; persisted communal keyrings use that local
authority too. Replicated group
epochs decrypt signed communal events; they do not protect the local checkpoint
or persisted keyring. Callers borrow the vault for each storage operation, and
the sync store retains no independent storage-key copy. Authenticated envelopes
bind their version, space, profile and record kind. The domain checkpoint stays
V1: its canonical plaintext BLAKE3 identity and tail receipts remain independent
of randomized storage nonces.

Ordinary reads refuse plaintext. After legitimate custody release, authorized
startup or an explicit closed-file repair regenerates the checkpoint by strict
signed-history replay, validating body commitments, causal completeness and
index accounting. Its receipt reports the previous and regenerated checkpoint
digests; a stale checkpoint can advance to the current retained frontier.
Opaque retained values and signed operation, document and assertion identities
are preserved. Legacy communal repair requires independently authorized group
keys matching all persisted keyring state, including retention chronology and
timestamps, independent of secret-set serialization order. Repair seals the
independently supplied state after that comparison.
Missing epochs or history, damaged indexes and unowned spaces require recovery
instead of an empty replacement or promotion of plaintext snapshot contents.

A database without the authenticated clean-storage marker is copied into a
verified fresh active file even when its live checkpoint is absent, excluding
obsolete plaintext pages left by earlier overwrites or deletes. Replacement
refuses live handles and filesystem aliases. Legacy replacement is supported
on Unix; other platforms return a typed refusal while fresh sealed reads and
writes remain portable. The containing directory and marker are within the
trusted owner's control: an older writer or direct raw-backend mutation bypasses
this storage contract, and the marker does not attest to their later actions.

The fresh active file is not secure erasure of old files, backups, filesystem
snapshots or device remnants. Likewise, sealing a reduced communal keyring
establishes protected current custody; it does not prove physical erasure of
earlier encrypted copies of retired epoch keys. Native UI and physical-peer
qualification remain separate from this storage repair.

## Lexical source homes (2026-11-04)

Mora, its CMUdict provider and the local Reference Data pack contracts now live
in Knot as separate crates. Mora retains its own independent workspace and
no_std/MSRV gate; the providers are ordinary Knot workspace members. The engine
still has zero dependencies and its existing `alloc`/`english` feature controls.
A future second editor can motivate broader packaging without changing this cut.

Rust source and fixtures retain their donor Git blobs. CMUdict and its notices
use canonical Git bytes, pinned against checkout line-ending conversion. The
corpus SHA-256 remains
`e975bd6570354ac852c636e5837c9e3ec27a1b6ccfe992930610e8bc4f0797ae`.
The provider keeps its separately licensed corpus and no trust/download policy
moves into the phonology engine. Reference Data remains opt-in validated data;
importing a pack never enables it automatically.

The source-home work belongs to the foundation promotion F3 and its current
map in `mere/design_docs/mere_docs/technical_architecture/2026-10-28_source_homes_map.md`.
Required gates are exact source/corpus/notice comparisons, the 37/2/23 native
library test inventories, Mora's allocation-free Rust 1.97.1 library check,
actual Readings/Rosette consumers and locked workspace receiving. The existing
Reference Data test-size exception moves with its file. Retained evidence is in
`Code/testing/subsystem-extractions-20261104`, sharing the aggregate 100 MB cap.
Donors retire only after the receiving source is public and qualified. Mora's
original repository ancestry is retained as a parent of the receiving commit;
`source-import.json` records the Mere-owned provider and fixture provenance.

## Ownership and opt-in behavior

The three reading surfaces share a selection but do not share authority:

| Concern | Owner | Retention |
| --- | --- | --- |
| Reference editions, source choices, lexical entries and connections | Knot `reference-data` (moved from Mere 2026-11-04, see Lexical source homes) | Local, versioned data packs and enabled-source choices |
| Sound analysis and scripted readings | `knot-readings`, using Mora and CMUdict | Derived results; retained only by explicit collection |
| Personally selected passages, senses and analysis notes | `knot-composition` | A separate authored collection, independent of open tabs and reference installation |

The desktop composes these in Readings. No document text is transmitted. Opening
the surface does not run analysis or enable sources. Startup does not create a
composition store. Explicit lookup, collection or source-management actions
initialize its local storage. Open English WordNet is an inert suggestion in
the source panel, not a reserved manifest that could conflict with a selected
edition or subset. Imports start disabled. The bundled CMUdict
provider must be enabled explicitly each launch. Each sound layer starts off.

## Connected lexical reading

Choose **Sources**, import a normalized local pack with its expected entries
BLAKE3 digest, then explicitly enable it. **Lexical** supports typed lookup or
the exact selected word/phrase, definitions, examples, pronunciations, typed
connections, traversal history and collecting a particular sense. Lookup is
exact and case-sensitive in this slice: it does not infer a lemma, translate,
disambiguate a sense or tokenize a selected passage into separate queries.

Reference identities retain source, version and entry. Sense-targeted
connections retain the target sense, and WordNet concepts retain their synset
identity. The app shows at most 32 query entries; traversal history is bounded
to 64 steps. Changing the document or selection marks earlier selection-derived
results as such; it does not silently reinterpret them.

Registry packs are data, not scripts. Their schema and manifest carry language,
features, edition, license, attribution and an optional upstream address.
An expected digest verifies the selected content; it does **not** authenticate
its publisher or establish license compatibility. Review provenance and terms
before importing a pack. Registry validation rejects unsafe identifiers,
duplicate identities, broken targets and configured resource-limit violations.
An installed edition does not get silently replaced by another edition.

### Offline WordNet conversion

The companion `knot-wordnet-import` command converts a bounded subset of a local,
uncompressed WN-LMF XML file into the normalized pack format. It does not fetch
data. Supply the source/version matching the XML lexicon and explicit lemmas;
the converter includes their one-hop connections and reports omitted relation
types. Example (check the input's lexicon/version before substituting values):

```sh
cargo run -p knot-composition --bin knot-wordnet-import -- \
  --input /absolute/path/english-wordnet.xml \
  --output /absolute/path/my-wordnet-subset.json \
  --source oewn --version 2025 --lemma tide --lemma estuary
```

Use the printed entries digest in the desktop import field. Output is a new
file, not an overwrite. A full WordNet distribution is not a promised runtime
import size: this first adapter deliberately builds selected subsets. Consult
the command's usage for the supported relation and resource bounds.
Choose the desired lemmas together before installation: two different subsets
under the same source/version are conflicting immutable packs, not additive
updates. Expanding an installed subset needs an explicit future replacement or
distinct-pack workflow; the importer does not silently merge them.

## Sound-pattern reading

Enable bundled CMUdict, choose layers, select source text and use **Read selected
sounds**. Perfect rhyme, slant rhyme, assonance, alliteration and candidate meter
are independent switches. Changing a layer invalidates the old result rather
than automatically rerunning it. Alternative pronunciations remain selectable;
the first pronunciation is explicitly identified when used as a default.

Unknown words remain unresolved. Incomplete pronunciation coverage suppresses
whole-selection meter. Meter is a candidate lexical-stress reading, not an
assertion about the author's intended performance. The first slice analyzes
the selection as a whole, not a separate scansion for each poetic line.

The analyzer rejects invalid UTF-8 boundaries and excessive selections (16 KiB,
128 tokens, and 4,096 candidate pairs). The panel shows at most 256 connections
and discloses that limit. Collected sound notes retain the selected quotation,
document hash, byte range, layer choices, alternatives and CMUdict/Mora provenance.

These are selectable result layers. Source-editor color overlays and an Illume
legend/priority compositor are **not yet implemented**. They need one shared
range-mapping and conflict policy rather than independently coloring source
text from each analyzer. Plain text labels remain necessary alongside color.

## Durable collection

> **Superseded storage (noted 2026-12-04).** This section describes the first
> prototype. The desktop's active collection is now retained in Knot's own mere
> as signed, sealed `RetainCompositionV1` operations through
> `CompositionRetainPort` (see the retention correction at the top and
> [composition in Knot's mere](2026-11-02_composition_mere_retention_plan.md)).
> `collection.json` survives only as a legacy import source. The anchor and
> Return-to-source rules below still describe current behaviour; the storage
> paragraphs do not.

The collection lives beside desktop preferences under
`composition/collection.json`; reference data lives separately under
`composition/references`. It is local plaintext, not encrypted or synchronized.
The collection retains copies, so disabling or removing access to a source does
not erase previously collected text. The schema supports kinds, named
collections, ordering, tags, author notes and source references; the current
desktop exposes collection and review, not a full organization editor.

Document anchors retain the exact quotation, UTF-8 byte range, original address
and full-source BLAKE3 hash. **Return to source** requires the original document
to be open and unchanged. It never guesses a nearby location after edits.
Scratch quotations remain useful copies but cannot be returned to by an
ambiguous scratch address; save the document before collecting a navigable
anchor. Sense provenance records `entry#sense` within an exact pack edition.

Writes use a same-directory temporary file, synchronization, atomic publication,
and concurrency checks. Malformed stores are reported rather than replaced by
empty collections. Keep normal backups: atomic publication is not a backup.

## Scripting and further extension

`ReadingBackend` passes typed copied input and owned output independently of
runtime value types. The existing Rhai reading evaluator is the first adapter;
its operation budget remains enforced. A backend descriptor identifies its
implementation and whether budgeting is native, externally isolated or absent.
Implementing this Rust trait is not itself sandboxing untrusted code.

Genet's existing engine interface also owns DOM realms, callbacks and jobs.
Lexical and sound workers need not implement that interface merely to analyze
text. Python is worth evaluating as an optional, separately isolated analysis
worker, particularly for linguistic libraries; it is not introduced as a new
Genet DOM runtime here. Boa, Piccolo, Vano/Rune and Python adapters require their
own authority and budget tests before being exposed as user-selectable backends.

Next slices are source-overlay composition, collection organization, additional
language/source adapters, and trusted lifecycle management for third-party
modules. Neither a network catalog installer nor a recommendation/default-source
policy is part of this local, explicit first slice.

## Verification

Shared Mere is pinned to `c7199781094ec8cb4397e743f93573069e0a8aad`; Genet remains
`f499efe4698ba4b1c02c8bccd7c1f3a78b4638a8`. No relative shared-crate path override
remains in the committed manifest. That shared revision is now published and
merged into Mere's main branch.

- Shared registry owner reported 24 tests, all-target strict Clippy and a wasm32
  compile check passing on its committed source.
- Final `cargo test --locked --offline --workspace`: **539 passed, 0 failed,
  2 ignored**. The ignored cases are the existing long-outline timing probe
  and the opt-in real-upstream pack test; the latter was run separately and
  passed against the final generated pack.
- Desktop composition checks cover exact sense traversal and provenance,
  stale/cross-document selections, scratch-address refusal, malformed stores,
  lazy startup and durable collection without source mutation.
- The offline importer was exercised against the actual 85 MiB OEWN 2025 XML:
  135,969 input entries yielded a 34-entry `tide` subset. Explicit disabled,
  enabled, lookup and reopened lookup checks passed. Original sense/concept IDs
  and paired OEWN/Princeton notices were retained. The data was a temporary test
  artifact, not installed into the user's normal profile or bundled with Knot.
- Strict library Clippy passes for desktop, readings and composition. The
  readings and composition crates also pass all-target strict Clippy. The
  desktop's all-target strict invocation still finds pre-existing test-only
  lints in `scroll_site.rs` and `workspace.rs`; it is not represented as green.

Native evidence lives under
`/Users/markik/Code/testing/knot-editor/composition-20260930/receipts`.
The verified optional sample pack and its acceptance receipt are retained under
the sibling `upstream` directory; they are not installed or enabled in the user's
normal profile.
The `composition-v3-*` run returned `RESULT ok`, 180 frames, five nonblank
captures with distinct digests, all visually reviewed. At a 1280-by-900 logical
viewport it showed the lexical empty state, all-off sound opt-in state, a
`Night ↔ light` perfect-rhyme result, readable collected quotation/analysis and
the source-import panel. The scenario also activated Return to source and
kept the source clean. Its source fixture and scenario are checked in under
`scenarios/fixtures/composition` and `scenarios/composition.scn`; the headless
scenario test additionally reopens the resulting collection.

The initial native attempt used generic text selection but reached analysis
with an empty source selection and failed its assertions. Its failed receipt
and captures are retained. Subsequent runs used the existing preview-heading
selection action and passed; this does not qualify the generic pointer-selection
path. Auto-exiting native runs also do not establish external Accessibility
interaction acceptance. Native populated lexical results, source import,
restart, narrow viewport and zoom acceptance remain separate follow-ups.

Pure model tests, desktop integration tests and native visual acceptance are
reported separately; a passing model suite is not evidence that a panel renders
well at every size.


## Authored metre alignment (2026-10-17)

Add a native metrical scene to Sound readings over the same portable
BackdropSurface used by Graphshell and Woodshed. Capture a complete current
CMUdict reading explicitly; retain its source ranges, selected pronunciation,
candidate stress and rhyme evidence. Edits author only position spans. Pointer
move/start/end gestures snap to metrical positions, preview until release and
cancel on Escape or stale source; keyboard equivalents and explicit retention
reopen a copied scene independently of the original document.

Prove the consumer first, then extract only the revision-qualified span-edit
intents demonstrated by this consumer and Woodshed. Domain acceptance,
retention and source authority stay with the two products. Graphshell is the
first shared host for local copied-scene editing, with portable import/export.
Done conditions include actual native/copy-reopen interaction, stale/forged
intent refusal, exact source/evidence preservation and both consumers using
the shared intents. Source document mutation and inferred intended performance
are outside this slice.

Landed and qualified on macOS: the active alignment leads Sound while open,
with a stable scene surface, explicit horizontal scroll, body/start/end preview,
Escape, keyboard edits, undo/redo, typed sealed collection and exact fresh-process
reopening. Five owner/host-route, six adapter/model, 52 composition and nine sealed
retention cases pass on canonical Mere `9a29d570f3b`; the locked desktop build and
two final native processes pass with six reviewed captures and 237 presented
frames. The pronunciation reading is revision-bound; edits preserve the portable
source/stress/rhyme facts. The source document remains byte-identical. See the
receipt (`Code/testing/knot-editor/receipts/2026-10-17_metre_editing/README.md`) for source binding,
superseded layout failures and platform limits. Woodshed's published shared-intent
adoption is `e7731303dd9`; domain validation and persistence remain product-owned.
