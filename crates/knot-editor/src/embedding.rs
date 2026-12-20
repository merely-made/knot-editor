use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use esp::embed::{
    EmbedError, EmbeddingProvider, LexicalEmbeddingProvider, SimilarityMetric, SparseVector,
};
use serde::{Deserialize, Serialize};

use crate::search::KnotSearchError;

pub const KNOT_INDEX_IDENTITY_VERSION: u32 = 1;

pub const KNOT_LEXICAL_MODEL: &str = "esp-lexical-hashing";

pub const KNOT_BERT_ARTIFACTS: [&str; 3] = ["config.json", "tokenizer.json", "model.safetensors"];

const KNOT_WEIGHTS_DIGEST_CONTEXT: &str = "mere.knot.embedding-weights-digest.v1";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum KnotEmbeddingProvider {
    #[default]
    Lexical,
    BertCpu,
    BertWgpu,
}

impl KnotEmbeddingProvider {
    pub fn needs_weights(self) -> bool {
        !matches!(self, Self::Lexical)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Lexical => "lexical",
            Self::BertCpu => "bert-cpu",
            Self::BertWgpu => "bert-wgpu",
        }
    }

    pub fn required_feature(self) -> Option<&'static str> {
        match self {
            Self::Lexical => None,
            Self::BertCpu => Some("embed-bert"),
            Self::BertWgpu => Some("embed-bert-wgpu"),
        }
    }
}

impl fmt::Display for KnotEmbeddingProvider {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.label())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct KnotModelWeights {
    pub path: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub digest: Option<String>,
}

impl KnotModelWeights {
    pub fn at(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            digest: None,
        }
    }

    pub fn pinned(path: impl Into<PathBuf>, digest: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            digest: Some(digest.into()),
        }
    }

    pub fn model_name(&self) -> String {
        self.path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| self.path.display().to_string())
    }

    pub fn digest_of(directory: &Path) -> Result<String, KnotSearchError> {
        if !directory.is_dir() {
            return Err(KnotSearchError::WeightsUnreadable {
                path: directory.display().to_string(),
                reason: "no such model directory".into(),
            });
        }
        let mut hasher = blake3::Hasher::new_derive_key(KNOT_WEIGHTS_DIGEST_CONTEXT);
        for artifact in KNOT_BERT_ARTIFACTS {
            let path = directory.join(artifact);
            let unreadable = |reason: String| KnotSearchError::WeightsUnreadable {
                path: path.display().to_string(),
                reason,
            };
            let mut file =
                std::fs::File::open(&path).map_err(|error| unreadable(error.to_string()))?;
            let length = file
                .metadata()
                .map_err(|error| unreadable(error.to_string()))?
                .len();
            hasher.update(&(artifact.len() as u64).to_le_bytes());
            hasher.update(artifact.as_bytes());
            hasher.update(&length.to_le_bytes());
            std::io::copy(&mut file, &mut hasher).map_err(|error| unreadable(error.to_string()))?;
        }
        Ok(hasher.finalize().to_hex().to_string())
    }

    fn verify(&self) -> Result<String, KnotSearchError> {
        let found = Self::digest_of(&self.path)?;
        if let Some(recorded) = self.digest.as_deref()
            && recorded != found
        {
            return Err(KnotSearchError::WeightsDigestMismatch {
                path: self.path.display().to_string(),
                recorded: recorded.to_owned(),
                found,
            });
        }
        Ok(found)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
pub struct KnotEmbeddingPreference {
    pub provider: KnotEmbeddingProvider,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub weights: Option<KnotModelWeights>,
}

impl KnotEmbeddingPreference {
    pub fn lexical() -> Self {
        Self::default()
    }

    pub fn bert_cpu(weights: KnotModelWeights) -> Self {
        Self {
            provider: KnotEmbeddingProvider::BertCpu,
            weights: Some(weights),
        }
    }

    pub fn bert_wgpu(weights: KnotModelWeights) -> Self {
        Self {
            provider: KnotEmbeddingProvider::BertWgpu,
            weights: Some(weights),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct KnotIndexIdentity {
    pub version: u32,
    pub provider: KnotEmbeddingProvider,
    pub model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weights_digest: Option<String>,
    pub dimensions: usize,
    pub metric: SimilarityMetric,
}

impl KnotIndexIdentity {
    pub fn lexical(dimensions: usize, metric: SimilarityMetric) -> Self {
        Self {
            version: KNOT_INDEX_IDENTITY_VERSION,
            provider: KnotEmbeddingProvider::Lexical,
            model: KNOT_LEXICAL_MODEL.to_owned(),
            weights_digest: None,
            dimensions,
            metric,
        }
    }

    pub fn answers(&self, requested: &Self) -> bool {
        self.is_same_model(requested)
    }

    pub fn is_same_model(&self, other: &Self) -> bool {
        let label_identifies = self.weights_digest.is_none();
        self.version == other.version
            && self.provider == other.provider
            && self.weights_digest == other.weights_digest
            && self.dimensions == other.dimensions
            && self.metric == other.metric
            && (!label_identifies || self.model == other.model)
    }
}

impl fmt::Display for KnotIndexIdentity {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "{} {:?} ({}d, {:?}, identity v{}",
            self.provider, self.model, self.dimensions, self.metric, self.version
        )?;
        if let Some(digest) = self.weights_digest.as_deref() {
            write!(formatter, ", weights {}", abbreviate(digest))?;
        }
        formatter.write_str(")")
    }
}

fn abbreviate(digest: &str) -> String {
    match digest.char_indices().nth(16) {
        Some((cut, _)) => format!("{}…", &digest[..cut]),
        None => digest.to_owned(),
    }
}

#[derive(Clone)]
pub(crate) struct SharedEmbeddings(Arc<dyn EmbeddingProvider>);

impl SharedEmbeddings {
    fn new(provider: impl EmbeddingProvider + 'static) -> Self {
        Self(Arc::new(provider))
    }

    fn from_boxed(provider: Box<dyn EmbeddingProvider>) -> Self {
        Self(Arc::from(provider))
    }
}

impl fmt::Debug for SharedEmbeddings {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SharedEmbeddings")
            .field("dimensions", &self.0.dimensions())
            .field("metric", &self.0.metric())
            .finish_non_exhaustive()
    }
}

impl EmbeddingProvider for SharedEmbeddings {
    fn dimensions(&self) -> usize {
        self.0.dimensions()
    }

    fn metric(&self) -> SimilarityMetric {
        self.0.metric()
    }

    fn embed(&self, texts: &[&str]) -> Result<Vec<Vec<f32>>, EmbedError> {
        self.0.embed(texts)
    }

    fn embed_one(&self, text: &str) -> Result<Vec<f32>, EmbedError> {
        self.0.embed_one(text)
    }

    fn embed_sparse(&self, texts: &[&str]) -> Option<Result<Vec<SparseVector>, EmbedError>> {
        self.0.embed_sparse(texts)
    }
}

pub(crate) fn resolve_embeddings(
    preference: &KnotEmbeddingPreference,
    lexical_dimensions: usize,
) -> Result<(SharedEmbeddings, KnotIndexIdentity), KnotSearchError> {
    let provider = preference.provider;
    if !provider.needs_weights() {
        let lexical = LexicalEmbeddingProvider::new(lexical_dimensions).map_err(|error| {
            KnotSearchError::Configuration(format!("invalid Knot search configuration: {error}"))
        })?;
        let identity = KnotIndexIdentity::lexical(lexical.dimensions(), lexical.metric());
        return Ok((SharedEmbeddings::new(lexical), identity));
    }

    let weights = preference
        .weights
        .as_ref()
        .ok_or(KnotSearchError::WeightsNotSupplied { provider })?;
    let digest = weights.verify()?;
    let loaded = load_model(provider, weights)?;
    let identity = KnotIndexIdentity {
        version: KNOT_INDEX_IDENTITY_VERSION,
        provider,
        model: weights.model_name(),
        weights_digest: Some(digest),
        dimensions: loaded.dimensions(),
        metric: loaded.metric(),
    };
    Ok((SharedEmbeddings::from_boxed(loaded), identity))
}

#[cfg_attr(not(feature = "embed-bert"), allow(unused_variables))]
fn load_model(
    provider: KnotEmbeddingProvider,
    weights: &KnotModelWeights,
) -> Result<Box<dyn EmbeddingProvider>, KnotSearchError> {
    match provider {
        #[cfg(feature = "embed-bert")]
        KnotEmbeddingProvider::BertCpu => esp::embed::bert::load_cpu(&weights.path)
            .map_err(|error| model_load(provider, weights, error)),
        #[cfg(feature = "embed-bert-wgpu")]
        KnotEmbeddingProvider::BertWgpu => esp::embed::bert::load_wgpu(
            &weights.path,
            esp::embed::bert::Device::wgpu(esp::embed::bert::DeviceKind::DiscreteGpu(0)),
        )
        .map_err(|error| model_load(provider, weights, error)),
        other => Err(match other.required_feature() {
            Some(feature) => KnotSearchError::ProviderUnavailable {
                provider: other,
                feature,
            },
            None => KnotSearchError::Configuration(format!("{other} loads no model")),
        }),
    }
}

#[cfg(feature = "embed-bert")]
fn model_load(
    provider: KnotEmbeddingProvider,
    weights: &KnotModelWeights,
    error: EmbedError,
) -> KnotSearchError {
    KnotSearchError::ModelLoad {
        provider,
        path: weights.path.display().to_string(),
        reason: error.to_string(),
    }
}

#[cfg(test)]
pub(crate) mod tests;
