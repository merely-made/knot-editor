use std::fs;

use esp::embed::{SemanticSearch, VectorIndex};
use serde::{Deserialize, Serialize};
use servitor::{AuthorityProvider, Cap, Mode, Subject};

use crate::embedding::{
    KnotEmbeddingPreference, KnotEmbeddingProvider, KnotIndexIdentity, SharedEmbeddings,
    resolve_embeddings,
};
use crate::vault::KnotSealedSearchIndex;
use crate::{DirectorySource, KnotVault};

const DISK_SCOPE: &str = "knot/search/disk";
const VAULT_SCOPE: &str = "knot/search/vault";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SearchLane {
    Disk,
    Vault,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SearchHit {
    pub id: String,
    pub lane: SearchLane,
    pub score: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SearchProgress {
    pub lane: SearchLane,
    pub visited: usize,
    pub indexed: usize,
    pub total: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchConfig {
    pub dimensions: usize,
    pub max_file_bytes: u64,
    pub embedding: KnotEmbeddingPreference,
}

impl Default for SearchConfig {
    fn default() -> Self {
        Self {
            dimensions: 512,
            max_file_bytes: 2 * 1024 * 1024,
            embedding: KnotEmbeddingPreference::default(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum KnotSearchError {
    #[error(
        "the sealed Knot vault index was built by {sealed}, but this search embeds with \
         {requested}; the index was neither used nor discarded — rebuild the vault index to \
         replace it"
    )]
    IdentityMismatch {
        sealed: Box<KnotIndexIdentity>,
        requested: Box<KnotIndexIdentity>,
    },
    #[error("{provider} embeddings need a writer-supplied model directory, and none is configured")]
    WeightsNotSupplied { provider: KnotEmbeddingProvider },
    #[error("model weights are not readable at {path}: {reason}")]
    WeightsUnreadable { path: String, reason: String },
    #[error("model weights at {path} hash to {found}, not the pinned {recorded}")]
    WeightsDigestMismatch {
        path: String,
        recorded: String,
        found: String,
    },
    #[error("{provider} embeddings are not compiled into this Knot build (feature `{feature}`)")]
    ProviderUnavailable {
        provider: KnotEmbeddingProvider,
        feature: &'static str,
    },
    #[error("could not load the {provider} model at {path}: {reason}")]
    ModelLoad {
        provider: KnotEmbeddingProvider,
        path: String,
        reason: String,
    },
    #[error("{0}")]
    Configuration(String),
    #[error("{0}")]
    Vault(String),
    #[error("{0}")]
    Index(String),
}

impl KnotSearchError {
    pub fn offers_rebuild(&self) -> bool {
        matches!(self, Self::IdentityMismatch { .. })
    }

    pub fn rebuild_identity(&self) -> Option<&KnotIndexIdentity> {
        match self {
            Self::IdentityMismatch { requested, .. } => Some(requested),
            _ => None,
        }
    }
}

pub struct KnotSearch {
    identity: KnotIndexIdentity,
    provider: SharedEmbeddings,
    disk: SemanticSearch<String, SharedEmbeddings>,
}

impl KnotSearch {
    pub fn build(
        directory: Option<&DirectorySource>,
        vault: Option<&KnotVault>,
        config: SearchConfig,
    ) -> Result<Self, KnotSearchError> {
        Self::build_reporting(directory, vault, config, |_| {})
    }

    pub fn build_reporting(
        directory: Option<&DirectorySource>,
        vault: Option<&KnotVault>,
        config: SearchConfig,
        mut progress: impl FnMut(SearchProgress),
    ) -> Result<Self, KnotSearchError> {
        if vault.is_some_and(KnotVault::is_locked) {
            return Err(KnotSearchError::Vault(
                "cannot build the Knot vault index while locked".into(),
            ));
        }
        let (provider, identity) = resolve_embeddings(&config.embedding, config.dimensions)?;

        if let Some(vault) = vault
            && let Some(sealed) = vault.load_search_index().map_err(KnotSearchError::Vault)?
        {
            admit(sealed, &identity)?;
        }

        let mut disk = SemanticSearch::new(provider.clone());
        if let Some(directory) = directory {
            let total = directory.documents().count();
            let mut report = LaneProgress::start(SearchLane::Disk, total, &mut progress);
            for document in directory.documents() {
                let body = (document.byte_size <= config.max_file_bytes)
                    .then(|| fs::read_to_string(&document.path).ok())
                    .flatten();
                let Some(body) = body else {
                    report.visited(false, &mut progress);
                    continue;
                };
                let text = format!("{}\n{body}", document.container.title);
                disk.ingest(document.id.clone(), &text).map_err(|error| {
                    KnotSearchError::Index(format!(
                        "could not index {}: {error}",
                        document.path.display()
                    ))
                })?;
                report.visited(true, &mut progress);
            }
        }

        let search = Self {
            identity,
            provider,
            disk,
        };
        if let Some(vault) = vault {
            search.seal_vault_index(vault, &mut progress)?;
        }
        Ok(search)
    }

    pub fn rebuild_vault_index(
        &self,
        vault: &KnotVault,
        mut progress: impl FnMut(SearchProgress),
    ) -> Result<(), KnotSearchError> {
        if vault.is_locked() {
            return Err(KnotSearchError::Vault(
                "cannot rebuild the Knot vault index while locked".into(),
            ));
        }
        self.seal_vault_index(vault, &mut progress)
    }

    pub fn identity(&self) -> &KnotIndexIdentity {
        &self.identity
    }

    pub fn query(
        &self,
        vault: Option<&KnotVault>,
        query: &str,
        k: usize,
        subject: Subject,
        authority: &impl AuthorityProvider,
    ) -> Result<Vec<SearchHit>, KnotSearchError> {
        if k == 0 {
            return Err(KnotSearchError::Configuration(
                "Knot search result count must be positive".into(),
            ));
        }
        let mut hits = Vec::new();
        if covers(authority, subject, DISK_SCOPE)? {
            hits.extend(
                self.disk
                    .search(query, k)
                    .map_err(|error| {
                        KnotSearchError::Index(format!("could not search Knot disk index: {error}"))
                    })?
                    .into_iter()
                    .map(|(id, score)| SearchHit {
                        id,
                        lane: SearchLane::Disk,
                        score,
                    }),
            );
        }

        if covers(authority, subject, VAULT_SCOPE)?
            && let Some(vault) = vault.filter(|vault| !vault.is_locked())
            && let Some(sealed) = vault.load_search_index().map_err(KnotSearchError::Vault)?
        {
            let index = admit(sealed, &self.identity)?;
            let search =
                SemanticSearch::with_index(self.provider.clone(), index).map_err(|error| {
                    KnotSearchError::Index(format!("could not open Knot vault index: {error}"))
                })?;
            hits.extend(
                search
                    .search(query, k)
                    .map_err(|error| {
                        KnotSearchError::Index(format!(
                            "could not search Knot vault index: {error}"
                        ))
                    })?
                    .into_iter()
                    .map(|(id, score)| SearchHit {
                        id,
                        lane: SearchLane::Vault,
                        score,
                    }),
            );
        }

        hits.sort_by(|left, right| {
            right
                .score
                .partial_cmp(&left.score)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| left.id.cmp(&right.id))
        });
        hits.truncate(k);
        Ok(hits)
    }

    pub fn disk_cap() -> Cap {
        Cap::scope(DISK_SCOPE).expect("static Knot disk scope is valid")
    }

    pub fn vault_cap() -> Cap {
        Cap::scope(VAULT_SCOPE).expect("static Knot vault scope is valid")
    }

    fn seal_vault_index(
        &self,
        vault: &KnotVault,
        progress: &mut impl FnMut(SearchProgress),
    ) -> Result<(), KnotSearchError> {
        let index = VectorIndex::new(self.identity.dimensions, self.identity.metric);
        let mut sealed =
            SemanticSearch::with_index(self.provider.clone(), index).map_err(|error| {
                KnotSearchError::Index(format!("could not build Knot vault index: {error}"))
            })?;
        let total = vault.documents().count();
        let mut report = LaneProgress::start(SearchLane::Vault, total, progress);
        for document in vault.documents() {
            let Ok(body) = std::str::from_utf8(&document.body) else {
                report.visited(false, progress);
                continue;
            };
            let text = format!("{}\n{body}", document.title);
            sealed.ingest(document.id.clone(), &text).map_err(|error| {
                KnotSearchError::Index(format!(
                    "could not index vault document {}: {error}",
                    document.id
                ))
            })?;
            report.visited(true, progress);
        }
        vault
            .store_search_index(&self.identity, sealed.index())
            .map_err(KnotSearchError::Vault)
    }
}

fn admit(
    sealed: KnotSealedSearchIndex,
    requested: &KnotIndexIdentity,
) -> Result<VectorIndex<String>, KnotSearchError> {
    let recorded = sealed.identity.unwrap_or_else(|| {
        KnotIndexIdentity::lexical(sealed.index.dimensions(), sealed.index.metric())
    });
    if recorded.answers(requested) {
        Ok(sealed.index)
    } else {
        Err(KnotSearchError::IdentityMismatch {
            sealed: Box::new(recorded),
            requested: Box::new(requested.clone()),
        })
    }
}

struct LaneProgress {
    lane: SearchLane,
    visited: usize,
    indexed: usize,
    total: usize,
}

impl LaneProgress {
    fn start(lane: SearchLane, total: usize, progress: &mut impl FnMut(SearchProgress)) -> Self {
        let report = Self {
            lane,
            visited: 0,
            indexed: 0,
            total,
        };
        report.emit(progress);
        report
    }

    fn visited(&mut self, indexed: bool, progress: &mut impl FnMut(SearchProgress)) {
        self.visited += 1;
        self.indexed += usize::from(indexed);
        self.emit(progress);
    }

    fn emit(&self, progress: &mut impl FnMut(SearchProgress)) {
        progress(SearchProgress {
            lane: self.lane,
            visited: self.visited,
            indexed: self.indexed,
            total: self.total,
        });
    }
}

fn covers(
    authority: &impl AuthorityProvider,
    subject: Subject,
    scope: &str,
) -> Result<bool, KnotSearchError> {
    let cap = Cap::scope(scope).map_err(|error| {
        KnotSearchError::Configuration(format!("invalid Knot search scope: {error}"))
    })?;
    Ok(authority.covers(subject, &cap, Mode::Read))
}

#[cfg(test)]
mod tests;
