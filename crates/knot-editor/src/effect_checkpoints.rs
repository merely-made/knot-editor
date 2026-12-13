// Copyright 2026 Mark Alan Boykin
// SPDX-License-Identifier: MPL-2.0

//! In-process handoff from an accepted native effect to its exact source capture.
//! The endpoint does not write a second retained copy outside checkpoint custody.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

use inker::{EngineDocument, EvalOutput};
use knot_document::{
    KnotCheckpointEffectPartV1, KnotCheckpointEffectsV1, KnotCheckpointInterpretationV1,
};
use serde_json::Value;

const MAX_EFFECT_BYTES: usize = 8 * 1024 * 1024;
const MAX_LIVE_EFFECT_BYTES: usize = 32 * 1024 * 1024;
type Revision = blake3::Hash;
type EffectTable = BTreeMap<String, (Revision, KnotCheckpointEffectsV1)>;

/// Shared only by the hosts of an in-process native endpoint. Reads never
/// fetch inputs, evaluate code, or reuse observations from another revision.
#[derive(Clone, Default)]
pub struct KnotEffectCheckpointIndex(Arc<Mutex<EffectTable>>);

#[derive(Clone, Copy)]
pub(super) enum Kind {
    Resolve,
    Run,
}

impl KnotEffectCheckpointIndex {
    pub(super) fn clear(&self) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
    }

    pub fn snapshot(&self, address: &str, source: &[u8]) -> KnotCheckpointEffectsV1 {
        let digest = blake3::hash(source);
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(address)
            .filter(|(revision, _)| revision == &digest)
            .map(|(_, effects)| effects.clone())
            .unwrap_or_default()
    }

    pub(super) fn record(
        &self,
        address: String,
        source: &[u8],
        kind: Kind,
        result: Result<KnotCheckpointInterpretationV1, String>,
    ) {
        let digest = blake3::hash(source);
        let mut table = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let mut current = table
            .remove(&address)
            .filter(|(revision, _)| revision == &digest)
            .map(|(_, effects)| effects)
            .unwrap_or_default();
        let slot = match kind {
            Kind::Resolve => &mut current.resolved,
            Kind::Run => &mut current.computed,
        };
        *slot = Some(result);
        let used = table
            .values()
            .map(|(_, effects)| bytes(effects))
            .sum::<usize>();
        if used.saturating_add(bytes(&current)) > MAX_LIVE_EFFECT_BYTES {
            let slot = match kind {
                Kind::Resolve => &mut current.resolved,
                Kind::Run => &mut current.computed,
            };
            *slot = Some(Err(
                "Live Knot effect evidence exceeds its memory limit".into()
            ));
        }
        table.insert(address, (digest, current));
    }
}

fn bytes(effects: &KnotCheckpointEffectsV1) -> usize {
    [&effects.resolved, &effects.computed]
        .into_iter()
        .filter_map(|effect| effect.as_ref()?.as_ref().ok())
        .map(interpretation_bytes)
        .sum()
}

fn interpretation_bytes(observation: &KnotCheckpointInterpretationV1) -> usize {
    observation.settings.len()
        + observation.output.bytes.len()
        + observation
            .inputs
            .values()
            .map(|part| part.bytes.len())
            .sum::<usize>()
}

#[derive(Default)]
pub(super) struct Observation {
    size: usize,
    overflowed: bool,
    inputs: BTreeMap<String, KnotCheckpointEffectPartV1>,
    observations: Vec<Value>,
}

impl Observation {
    fn admit(&mut self, bytes: usize) -> bool {
        self.size = self.size.saturating_add(bytes);
        self.overflowed |= self.size > MAX_EFFECT_BYTES;
        !self.overflowed
    }

    pub(super) fn include(
        &mut self,
        address: &str,
        media_type: Option<&str>,
        body: &str,
        rendered: &EngineDocument,
    ) {
        if !self.admit(address.len() + body.len()) {
            return;
        }
        let key = format!("input/{}", self.inputs.len());
        self.observations.push(serde_json::json!({
            "input": key, "address": address, "media_type": media_type,
            "blocks": rendered.blocks, "provenance": rendered.provenance,
        }));
        self.inputs.insert(
            key,
            KnotCheckpointEffectPartV1 {
                schema: media_type.unwrap_or("text/plain").into(),
                bytes: body.as_bytes().to_vec(),
            },
        );
    }

    pub(super) fn evaluate(&mut self, language: &str, source: &str, output: &EvalOutput) {
        if !self.admit(language.len() + source.len() + output.text.len()) {
            return;
        }
        let key = format!("input/{}", self.inputs.len());
        self.observations.push(serde_json::json!({
            "input": key, "language": language, "format": output.format, "result": output.text,
        }));
        self.inputs.insert(
            key,
            KnotCheckpointEffectPartV1 {
                schema: "knot.script-source/v1".into(),
                bytes: source.as_bytes().to_vec(),
            },
        );
    }

    pub(super) fn finish(
        self,
        kind: Kind,
        summary: &str,
        settings: Value,
    ) -> Result<KnotCheckpointInterpretationV1, String> {
        if self.overflowed || self.inputs.is_empty() {
            return Err("Knot could not retain every input for the produced effect".into());
        }
        let (extractor, schema) = match kind {
            Kind::Resolve => ("knot.native-include", "knot.include-result/v1"),
            Kind::Run => ("knot.native-evaluation", "knot.evaluation-result/v1"),
        };
        let observation = KnotCheckpointInterpretationV1 {
            extractor: extractor.into(),
            version: env!("CARGO_PKG_VERSION").into(),
            settings: serde_json::to_vec(&settings).map_err(|error| error.to_string())?,
            inputs: self.inputs,
            output: KnotCheckpointEffectPartV1 {
                schema: schema.into(),
                bytes: serde_json::to_vec(&serde_json::json!({
                    "summary": summary, "observations": self.observations,
                }))
                .map_err(|error| error.to_string())?,
            },
        };
        if interpretation_bytes(&observation) > MAX_EFFECT_BYTES {
            return Err("Knot effect evidence exceeds its per-result size limit".into());
        }
        Ok(observation)
    }
}
