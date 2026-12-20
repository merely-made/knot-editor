use std::fmt;
use std::path::Path;
use std::sync::Arc;

use catchment::{
    DomainId, MereId, ReservoirError, ReservoirStore, mere_dir, open_mere_archive_backend,
    open_reservoir_backend,
};
use muniment::RedbBackend;
use personae::PersonaId;

use crate::{KnotDomain, KnotEncryptionProfile, KnotSyncStore, RecipeValidator};

pub const NOTES_DOMAIN: &str = "notes";

const ARCHIVE_FILE: &str = "archive.redb";

#[derive(Debug)]
pub enum ReservoirOpenError {
    Reservoir(ReservoirError),
}

impl fmt::Display for ReservoirOpenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Reservoir(error) => write!(f, "reservoir refused the notes store: {error}"),
        }
    }
}

impl std::error::Error for ReservoirOpenError {}

impl From<ReservoirError> for ReservoirOpenError {
    fn from(error: ReservoirError) -> Self {
        Self::Reservoir(error)
    }
}

pub fn open_through_reservoir(
    shared_root: &Path,
    persona: PersonaId,
    created_at_ms: u64,
    space_id: [u8; 32],
    writers: impl IntoIterator<Item = [u8; 32]>,
    encryption: KnotEncryptionProfile,
    recipes: Arc<dyn RecipeValidator>,
) -> Result<KnotSyncStore<RedbBackend>, ReservoirOpenError> {
    let domain = DomainId::new(NOTES_DOMAIN)?;
    let mere: MereId = pollster::block_on(async {
        let index = open_reservoir_backend(shared_root, persona)?;
        let mut reservoir = ReservoirStore::<_, serde_json::Value>::open(index, persona).await?;
        let (record, _) = reservoir.ensure(domain, created_at_ms).await?;
        Ok::<_, ReservoirError>(record.id)
    })?;
    let fresh = !mere_dir(shared_root, persona, mere)
        .join(ARCHIVE_FILE)
        .exists();
    let backend = open_mere_archive_backend(shared_root, persona, mere)?;
    Ok(KnotSyncStore::from_backend(
        backend,
        space_id,
        writers,
        encryption,
        KnotDomain::new(recipes),
        fresh,
    ))
}
