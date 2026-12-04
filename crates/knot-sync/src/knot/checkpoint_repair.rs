// Copyright 2026 Mark Alan Boykin
// SPDX-License-Identifier: MPL-2.0

//! Authenticated opening before a file store is exposed to other handles.
use super::*;
use crate::generic::existing_store::{self, StoreForm, StoreScope};
use crate::generic::{SyncError, storage};

fn checkpoint_digest(value: &KnotProjectionCheckpoint) -> Result<[u8; 32], KnotSyncError> {
    let bytes = Zeroizing::new(
        serde_json::to_vec(value).map_err(|error| KnotSyncError::Payload(error.to_string()))?,
    );
    Ok(*blake3::hash(&bytes).as_bytes())
}

/// Whether a protected record opens under local custody. Plaintext is the
/// form written before sealed local custody.
fn sealed(
    replica: &KnotSyncStore<MemoryBackend>,
    storage_vault: &dyn SyncSealer,
    kind: RecordKind,
    bytes: &[u8],
) -> Result<Option<Zeroizing<Vec<u8>>>, KnotSyncError> {
    match replica.open_local(storage_vault, kind, bytes) {
        Ok(value) => Ok(Some(value)),
        Err(SyncError::CheckpointMigrationRequired) => Ok(None),
        Err(error) => Err(error.into()),
    }
}

impl KnotSyncStore<RedbBackend> {
    /// Open local state under explicitly released custody. A missing store is
    /// created with its first sealed checkpoint; an existing one must carry the
    /// sealed marker, checkpoint and keyring, or it is refused by name and left
    /// as it is. No store handle may already be alive.
    pub async fn open_with_checkpoint_repair_validated(
        path: impl AsRef<Path>,
        space_id: [u8; 32],
        writers: impl IntoIterator<Item = [u8; 32]>,
        cipher: KnotSyncCipher<'_>,
        storage_vault: &dyn SyncSealer,
        recipes: Arc<dyn RecipeValidator>,
    ) -> Result<(Self, KnotCheckpointRepairReceipt), KnotSyncError> {
        if storage_vault.is_locked() {
            return Err(KnotSyncError::CheckpointStorage(
                "local storage vault is locked".into(),
            ));
        }
        let path = path.as_ref();
        let profile = cipher.profile();
        let writers: BTreeSet<_> = writers.into_iter().collect();
        match std::fs::symlink_metadata(path) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                let store =
                    Self::open_with_profile_validated(path, space_id, writers, profile, recipes)?;
                if !store.storage_fresh {
                    return Err(KnotSyncError::CheckpointMigrationRequired);
                }
                let checkpoint = store
                    .save_checkpoint_with_cipher(cipher, storage_vault)
                    .await?;
                return Ok((
                    store,
                    KnotCheckpointRepairReceipt {
                        previous_checkpoint: None,
                        checkpoint: Some(checkpoint_digest(&checkpoint)?),
                    },
                ));
            },
            Err(error) => return Err(KnotSyncError::CheckpointStorage(error.to_string())),
            Ok(_) => {},
        }
        let checkpoint_slot = checkpoint_key(space_id);
        let keyring_slot = communal_keyring_key(space_id);
        let marker_slot = storage::marker_key::<KnotDomain>(space_id);
        let scope = StoreScope {
            managed_prefixes: vec![
                "knot-sync/checkpoint/".into(),
                "knot-sync/commons-keyring/".into(),
                "knot-sync/sealed-storage/".into(),
            ],
            managed_keys: BTreeSet::from([
                checkpoint_slot.clone(),
                keyring_slot.clone(),
                marker_slot.clone(),
            ]),
        };
        let observed = Arc::new(std::sync::Mutex::new(None));
        let observed_check = observed.clone();
        let check_writers = writers.clone();
        let check_domain = KnotDomain::new(recipes.clone());
        let backend = existing_store::open_existing(path, &scope, |entries| async move {
            let check = async {
                let replica = KnotSyncStore::from_backend(
                    MemoryBackend::new(),
                    space_id,
                    check_writers,
                    profile,
                    check_domain,
                    true,
                );
                let Some(bytes) = entries.get(&marker_slot) else {
                    return Ok(StoreForm::Old);
                };
                let Some(marker) = sealed(&replica, storage_vault, RecordKind::StorageMarker, bytes)?
                else {
                    return Ok(StoreForm::Old);
                };
                if marker.as_slice() != KnotDomain::VOCABULARY.storage_marker {
                    return Err(KnotSyncError::CheckpointStorage("invalid clean storage marker".into()));
                }
                let mut previous = None;
                if let Some(bytes) = entries.get(&checkpoint_slot) {
                    let Some(plaintext) = sealed(&replica, storage_vault, RecordKind::Checkpoint, bytes)?
                    else {
                        return Ok(StoreForm::Old);
                    };
                    let value: KnotProjectionCheckpoint = serde_json::from_slice(&plaintext)
                        .map_err(|error| KnotSyncError::CheckpointStorage(error.to_string()))?;
                    previous = Some(checkpoint_digest(&value)?);
                }
                if let Some(bytes) = entries.get(&keyring_slot) {
                    if profile != KnotEncryptionProfile::CommonsDataV1 {
                        return Err(KnotSyncError::WrongEncryptionProfile);
                    }
                    if sealed(&replica, storage_vault, RecordKind::CommunalKeyring, bytes)?.is_none() {
                        return Ok(StoreForm::Old);
                    }
                }
                *observed_check.lock().unwrap() = Some(previous);
                Ok(StoreForm::Current)
            }
            .await;
            check.map_err(|error: KnotSyncError| error.to_string())
        })
        .await
        .map_err(|error| match error {
            existing_store::OpenError::OldForm(_) => KnotSyncError::OldStorage(error.to_string()),
            error => KnotSyncError::CheckpointStorage(error.to_string()),
        })?;
        let previous_checkpoint = observed
            .lock()
            .unwrap()
            .take()
            .ok_or_else(|| KnotSyncError::CheckpointStorage("open receipt missing".into()))?;
        let receipt = KnotCheckpointRepairReceipt {
            previous_checkpoint,
            checkpoint: previous_checkpoint,
        };
        Ok((
            Self::from_backend(
                backend,
                space_id,
                writers,
                profile,
                KnotDomain::new(recipes),
                false,
            ),
            receipt,
        ))
    }
}
