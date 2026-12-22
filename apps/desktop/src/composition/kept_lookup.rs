//! Keeps the shown dictionary results with a version, only when asked.
use std::collections::BTreeMap;

use super::*;
use knot_document::{
    KnotCheckpointEffectPartV1 as Part, KnotCheckpointEffectsV1,
    KnotCheckpointInterpretationV1 as Interpretation,
};

pub(super) const OUTPUT: &str = "lexical/lookup";

fn json(schema: &str, value: &impl serde::Serialize) -> Result<Part, String> {
    Ok(Part {
        schema: schema.into(),
        bytes: serde_json::to_vec(value).map_err(|error| error.to_string())?,
    })
}

/// The shown entries, the question that produced them and each source with its licence.
fn record(state: &DesktopState, key: DocKey) -> Result<Interpretation, String> {
    let composition = &state.composition;
    let asked = composition.asked.as_ref().ok_or("Look up a word first.")?;
    if composition.entries.is_empty() {
        return Err("There are no dictionary results to keep.".into());
    }
    let selection = composition
        .selection
        .as_ref()
        .filter(|selection| selection.key == key && selection.current(state))
        .map(|selection| [selection.start, selection.end]);
    let mut inputs = BTreeMap::from([(
        "query".to_owned(),
        json(
            "knot.lexical-query/v1",
            &serde_json::json!({
                "lemma": asked.lemma, "language": asked.language, "selection": selection,
                "followed": (!composition.history.is_empty())
                    .then(|| composition.entries.iter().map(|entry| &entry.id).collect::<Vec<_>>()),
            }),
        )?,
    )]);
    let shown: std::collections::BTreeSet<_> =
        composition.entries.iter().map(|entry| entry.id.source_key()).collect();
    let registry = composition.registry.as_ref().ok_or("Reference registry unavailable.")?;
    for source in registry.list() {
        if shown.contains(&source.manifest.source_key()) {
            inputs.insert(
                format!("source/{}", inputs.len() - 1),
                json("knot.reference-source/v1", &source.manifest)?,
            );
        }
    }
    if inputs.len() != shown.len() + 1 {
        return Err("A dictionary changed since this lookup. Look the word up again.".into());
    }
    Ok(Interpretation {
        extractor: "knot.reference-lookup".into(),
        version: env!("CARGO_PKG_VERSION").into(),
        settings: serde_json::to_vec(&serde_json::json!({
            "sources": asked.sources, "limit": LOOKUP_LIMIT,
        }))
        .map_err(|error| error.to_string())?,
        inputs,
        output: json("knot.lexical-entries/v1", &composition.entries)?,
    })
}

pub(super) fn keep(state: &mut DesktopState, key: DocKey) {
    let kept = record(state, key).and_then(|record| {
        let effects = KnotCheckpointEffectsV1 {
            lexical: BTreeMap::from([(OUTPUT.to_owned(), record)]),
            ..Default::default()
        };
        state.keep_version(key, effects)
    });
    state.composition.notice = Some(match kept {
        Ok(_) => "Keeping a version with these dictionary results.".into(),
        Err(error) => error,
    });
}
