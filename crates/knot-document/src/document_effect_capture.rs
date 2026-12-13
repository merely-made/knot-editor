// Copyright 2026 Mark Alan Boykin
// SPDX-License-Identifier: MPL-2.0

use std::collections::BTreeMap;

/// Producer observations matched to the exact authored source being captured.
/// Missing records indicate an effect was not produced. An error indicates an
/// incomplete record and must not be omitted if that effect kind was selected.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KnotCheckpointEffectsV1 {
    pub resolved: Option<Result<KnotCheckpointInterpretationV1, String>>,
    pub computed: Option<Result<KnotCheckpointInterpretationV1, String>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KnotCheckpointInterpretationV1 {
    pub extractor: String,
    pub version: String,
    pub settings: Vec<u8>,
    pub inputs: BTreeMap<String, KnotCheckpointEffectPartV1>,
    pub output: KnotCheckpointEffectPartV1,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KnotCheckpointEffectPartV1 {
    pub schema: String,
    pub bytes: Vec<u8>,
}
