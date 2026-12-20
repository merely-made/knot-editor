use std::sync::Arc;
use std::time::Duration;

use graphshell_door::blob_door::BlobDoorClient;
use graphshell_door::blob_door_source::DoorBlobSource;
use tokio::sync::Mutex;
use transport::blob_source::SharedBlobSource;
use transport::{BlobHash, BlobScope, BlobStore, IrohTransport, PeerID};

pub const EVIDENCE_LEASE: &str = "knot.evidence";

pub struct DoorEvidence {
    custody: Mutex<BlobDoorClient>,
    source: Arc<DoorBlobSource>,
    scope: BlobScope,
    landing: BlobStore,
}

impl DoorEvidence {
    pub async fn open(
        mut custody: BlobDoorClient,
        serving: BlobDoorClient,
        scope: BlobScope,
    ) -> Result<Self, String> {
        custody
            .bind_scope(scope.to_bytes())
            .await
            .map_err(|error| error.to_string())?;
        let source = DoorBlobSource::new(serving);
        source
            .bind_scope(scope)
            .await
            .map_err(|error| error.to_string())?;
        Ok(Self {
            custody: Mutex::new(custody),
            source,
            scope,
            landing: BlobStore::new_collecting(Duration::from_secs(5)),
        })
    }

    pub fn scope(&self) -> BlobScope {
        self.scope
    }

    pub(crate) fn source(&self) -> SharedBlobSource {
        self.source.clone()
    }

    pub(crate) async fn retain(&self, hash: BlobHash) -> Result<bool, String> {
        self.custody
            .lock()
            .await
            .retain(self.scope.to_bytes(), hash.to_bytes())
            .await
            .map_err(|error| error.to_string())
    }

    #[doc(hidden)]
    pub async fn replace_readers_for_test(&self, peers: &[[u8; 32]]) -> bool {
        self.replace_readers(peers).await.unwrap_or(false)
    }

    pub(crate) async fn replace_readers(&self, peers: &[[u8; 32]]) -> Result<bool, String> {
        self.custody
            .lock()
            .await
            .replace_readers(self.scope.to_bytes(), peers)
            .await
            .map_err(|error| error.to_string())
    }

    pub(crate) async fn has(&self, hash: BlobHash) -> Result<bool, String> {
        let leased = self
            .custody
            .lock()
            .await
            .lease_hash(self.scope.to_bytes(), EVIDENCE_LEASE, hash.as_bytes())
            .await
            .map_err(|error| error.to_string())?;
        Ok(leased == Some(hash.to_bytes()))
    }

    pub(crate) async fn get(&self, hash: BlobHash) -> Result<Vec<u8>, String> {
        self.custody
            .lock()
            .await
            .read(hash.to_bytes())
            .await
            .map_err(|error| error.to_string())
    }

    pub(crate) async fn fetch(
        &self,
        transport: &IrohTransport,
        peer: PeerID,
        hash: BlobHash,
    ) -> Result<(), String> {
        self.landing
            .fetch_from(transport, peer, hash)
            .await
            .map_err(|error| error.to_string())?;
        let bytes = self
            .landing
            .get_bytes(hash)
            .await
            .map_err(|error| error.to_string())?;
        let mut custody = self.custody.lock().await;
        let stored = custody
            .put(self.scope.to_bytes(), EVIDENCE_LEASE, hash.as_bytes(), &bytes)
            .await
            .map_err(|error| error.to_string())?;
        if stored != hash.to_bytes() {
            return Err("the resident stored other bytes than were fetched".into());
        }
        Ok(())
    }
}

impl DoorEvidence {
    pub(crate) async fn retain_artifact(
        &self,
        artifact: &chirograph::KnotClipArtifactV1,
        max_artifact_bytes: u64,
    ) -> Result<crate::clip_evidence::KnotClipEvidenceRef, String> {
        let byte_size = u64::try_from(artifact.bytes.len())
            .map_err(|_| "clip artifact byte length does not fit u64".to_string())?;
        if byte_size > max_artifact_bytes {
            return Err(format!(
                "clip artifact is {byte_size} bytes; configured evidence limit is {max_artifact_bytes}"
            ));
        }
        let digest = blake3::hash(&artifact.bytes);
        let mut custody = self.custody.lock().await;
        let stored = custody
            .put(
                self.scope.to_bytes(),
                EVIDENCE_LEASE,
                digest.as_bytes(),
                &artifact.bytes,
            )
            .await
            .map_err(|error| format!("could not retain clip evidence in the resident: {error}"))?;
        if &stored != digest.as_bytes() {
            return Err("the resident returned the wrong clip evidence digest".into());
        }
        custody
            .retain(self.scope.to_bytes(), stored)
            .await
            .map_err(|error| format!("could not retain clip evidence for serving: {error}"))?;
        let reference = crate::clip_evidence::KnotClipEvidenceRef::portable(artifact);
        if reference.digest != digest.to_hex().to_string() || reference.byte_size != byte_size {
            return Err("portable clip evidence disagrees with its retained bytes".into());
        }
        Ok(reference)
    }
}
