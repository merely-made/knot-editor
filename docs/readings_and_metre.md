# Readings and metre

Moved from `README.md` on 2026-11-30. The text is unchanged apart from link paths.

## Reading vocabularies

Knot's outgoing-links and personal-relation readings show the CiTO equivalent
or broader predicate for a typed link when Mere declares that alignment.
The sound reading names the OntoPoetry classes for a detected rhyme match
or a candidate metrical foot.
Both are annotations on the reading. The document keeps the relationship its
author supplied.

In Personal relation assertions, select a vocabulary predicate to compare
captured passages across documents. The count follows your choice of Held or
Retained history. Each row shows the original direction and signed predicate,
the vocabulary correspondence, and any qualification or evidence. Choose
All relationships to return to the opened links.

To choose vocabularies, copy [the bundled lens](../crates/knot-readings/ontology/lens.toml)
to `lens.toml` in a local directory and launch Knot with `KNOT_ONTOLOGY_DIR`
set to that directory. Edit `lens.select` to keep either subject, both, or
neither. To extend the lens, place a vocabulary pack TOML alongside it and add
the pack's ID and version to `select`. A local pack with the same ID replaces
its bundled counterpart. The outgoing-links reading recognizes a selected
predicate by its full IRI in a link's `rel` attribute.

## Portable metre recipes

`knot_readings::metre_scene::metre_scene` adapts a current `SoundReading` and
an explicit `MetreTemplate` into the shared versioned `SceneInput`. It carries
exact source byte ranges, word labels with numbered later syllables, and
candidate lexical stress. Selected pronunciations participate in the revision
fingerprint and the stress/rhyme facts. Unresolved words and stale
readings are refused. This is a pronunciation-based reading, not intended
performance or authored scansion. Expected rhyme groups belong to the caller;
observed rhyme tails come from Mora.

The file exporter uses the same bounded reading API and requires explicit
dictionary opt-in. It reads at most 16 KiB and refuses an existing output file:

```sh
cargo run --features portable-scenes -p knot-readings --bin knot-metre-scene -- \
  poem.txt metre.scene.json 5 2 ABAB --cmudict
```

The arguments after the paths are feet, positions per foot, and the expected
group for each nonempty source line (`-` means no expected groups). Three
positions support ternary feet. The result imports into Graphshell's Portable
scenes or any host implementing the shared recipe. The native editor's existing
sound reading supplies the same `SoundReading`; no new native panel is implied.
