use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KnotCheckpointEffectsV1 {
    pub resolved: Option<Result<KnotCheckpointInterpretationV1, String>>,
    pub computed: Option<Result<KnotCheckpointInterpretationV1, String>>,
    /// Lookups the person asked to keep with this version, by output name.
    pub lexical: BTreeMap<String, KnotCheckpointInterpretationV1>,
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
