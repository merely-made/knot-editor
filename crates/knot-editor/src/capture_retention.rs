use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};


use crate::{KnotEncryptionProfile, KnotFileRevisionV1, KnotSyncCipher, KnotSyncError};

use super::{KnotResidentSource, VaultSyncAuthority};

pub struct KnotCaptureGrant {
    document_ids: BTreeSet<String>,
    max_source_bytes: u64,
}

impl KnotCaptureGrant {
    pub fn new(document_ids: impl IntoIterator<Item = String>, max_source_bytes: u64) -> Self {
        Self {
            document_ids: document_ids.into_iter().collect(),
            max_source_bytes,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KnotCaptureDestination {
    pub space_id: [u8; 32],
    pub writer: [u8; 32],
    pub encryption: KnotEncryptionProfile,
}

#[derive(Debug, thiserror::Error)]
pub enum KnotCaptureError {
    #[error("capture grant has been revoked")]
    Revoked,
    #[error("capture document is not authorized by the grant")]
    DocumentNotGranted,
    #[error("capture source exceeds the grant byte limit")]
    SourceTooLarge,
    #[error("capture revision is invalid: {0}")]
    InvalidRevision(String),
    #[error("capture requires an unlocked vault")]
    VaultLocked,
    #[error("capture requires a configured sync authority")]
    SyncUnavailable,
    #[error("capture requires available Commons data keys")]
    KeysUnavailable,
    #[error("capture writer is not currently admitted")]
    WriterNotAdmitted,
    #[error("capture destination changed while the capture was prepared")]
    DestinationChanged,
    #[error("capture sync operation failed: {0}")]
    Sync(#[from] KnotSyncError),
}

#[derive(Clone)]
pub struct KnotFileCapturePort {
    resident: KnotResidentSource,
    grant: Arc<Mutex<Option<KnotCaptureGrant>>>,
}

pub struct KnotPreparedFileCaptureV1 {
    destination: KnotCaptureDestination,
    revision: KnotFileRevisionV1,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KnotCaptureReceipt {
    pub destination: KnotCaptureDestination,
    pub document_id: String,
    pub operation: [u8; 32],
    pub already_retained: bool,
}

impl KnotResidentSource {
    pub fn capture_retention(
        &self,
        grant: KnotCaptureGrant,
    ) -> Result<KnotFileCapturePort, KnotCaptureError> {
        destination_for_state(&self.state())?;
        Ok(KnotFileCapturePort {
            resident: self.clone(),
            grant: Arc::new(Mutex::new(Some(grant))),
        })
    }
}

impl KnotFileCapturePort {
    pub fn destination(&self) -> Result<KnotCaptureDestination, KnotCaptureError> {
        let grant = self
            .grant
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if grant.is_none() {
            return Err(KnotCaptureError::Revoked);
        }
        let state = self.resident.state();
        destination_for_state(&state)
    }

    pub fn prepare(
        &self,
        revision: KnotFileRevisionV1,
    ) -> Result<KnotPreparedFileCaptureV1, KnotCaptureError> {
        revision
            .validate()
            .map_err(KnotCaptureError::InvalidRevision)?;
        let grant = self
            .grant
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let grant = grant.as_ref().ok_or(KnotCaptureError::Revoked)?;
        if !grant.document_ids.contains(&revision.document_id) {
            return Err(KnotCaptureError::DocumentNotGranted);
        }
        if revision.body.len() as u64 > grant.max_source_bytes {
            return Err(KnotCaptureError::SourceTooLarge);
        }
        let state = self.resident.state();
        let destination = destination_for_state(&state)?;
        Ok(KnotPreparedFileCaptureV1 {
            destination,
            revision,
        })
    }

    pub fn revoke(&self) {
        let mut grant = self
            .grant
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        grant.take();
    }

    pub fn retain(
        &self,
        prepared: &KnotPreparedFileCaptureV1,
    ) -> Result<KnotCaptureReceipt, KnotCaptureError> {
        let grant = self
            .grant
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let grant = grant.as_ref().ok_or(KnotCaptureError::Revoked)?;
        if !grant.document_ids.contains(&prepared.revision.document_id) {
            return Err(KnotCaptureError::DocumentNotGranted);
        }
        if prepared.revision.body.len() as u64 > grant.max_source_bytes {
            return Err(KnotCaptureError::SourceTooLarge);
        }
        let state = self.resident.state();
        let destination = destination_for_state(&state)?;
        if destination != prepared.destination {
            return Err(KnotCaptureError::DestinationChanged);
        }
        let (store, seed, cipher) = match state.sync.as_ref() {
            Some(VaultSyncAuthority::Personal {
                store,
                writer: signing_seed,
            }) => (
                store,
                signing_seed,
                KnotSyncCipher::Personal(&state.vault),
            ),
            Some(VaultSyncAuthority::Commons {
                store,
                writer: signing_seed,
                keys,
            }) => (store, signing_seed, KnotSyncCipher::CommonsData(keys)),
            None => return Err(KnotCaptureError::SyncUnavailable),
        };
        let (operation, already_retained) = pollster::block_on(
            store.retain_file_revision_with_cipher(seed, cipher, &prepared.revision),
        )?;
        Ok(KnotCaptureReceipt {
            destination,
            document_id: prepared.revision.document_id.clone(),
            operation,
            already_retained,
        })
    }
}

impl KnotPreparedFileCaptureV1 {
    pub fn destination(&self) -> &KnotCaptureDestination {
        &self.destination
    }

    pub fn revision(&self) -> &KnotFileRevisionV1 {
        &self.revision
    }
}

pub(super) fn destination_for_state(
    state: &super::VaultSource,
) -> Result<KnotCaptureDestination, KnotCaptureError> {
    if state.vault.is_locked() {
        return Err(KnotCaptureError::VaultLocked);
    }
    let (store, seed) = match state.sync.as_ref() {
        Some(VaultSyncAuthority::Personal {
            store,
            writer: signing_seed,
        }) => (store, signing_seed),
        Some(VaultSyncAuthority::Commons {
            store,
            writer: signing_seed,
            keys: _,
        }) => (store, signing_seed),
        None => return Err(KnotCaptureError::SyncUnavailable),
    };
    if let Some(VaultSyncAuthority::Commons { keys, .. }) = state.sync.as_ref()
        && keys.current_epoch().is_none()
    {
        return Err(KnotCaptureError::KeysUnavailable);
    }
    let writer = knot_sync::AsSigner::signer(seed).public_key();
    if !store
        .admitted_writers()
        .into_iter()
        .any(|candidate| candidate == writer)
    {
        return Err(KnotCaptureError::WriterNotAdmitted);
    }
    Ok(KnotCaptureDestination {
        space_id: store.space_id(),
        writer,
        encryption: store.encryption_profile(),
    })
}
