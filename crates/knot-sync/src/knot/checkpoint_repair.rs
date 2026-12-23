use super::*;
use crate::generic::existing_store::{self, StoreEntries, StoreForm, StoreScope};
use crate::generic::{SyncError, storage};

pub(super) fn checkpoint_digest(value: &KnotProjectionCheckpoint) -> Result<[u8; 32], KnotSyncError> {
    let bytes = Zeroizing::new(
        serde_json::to_vec(value).map_err(|error| KnotSyncError::Payload(error.to_string()))?,
    );
    Ok(*blake3::hash(&bytes).as_bytes())
}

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

pub(super) fn managed_scope(space_id: [u8; 32]) -> StoreScope {
    StoreScope {
        managed_prefixes: vec![
            "knot-sync/checkpoint/".into(),
            "knot-sync/commons-keyring/".into(),
            "knot-sync/sealed-storage/".into(),
        ],
        managed_keys: BTreeSet::from([
            checkpoint_key(space_id),
            communal_keyring_key(space_id),
            storage::marker_key::<KnotDomain>(space_id),
        ]),
    }
}

pub(super) fn check_managed(
    entries: &StoreEntries,
    space_id: [u8; 32],
    profile: KnotEncryptionProfile,
    storage_vault: &dyn SyncSealer,
    recipes: Arc<dyn RecipeValidator>,
) -> Result<(StoreForm, Option<[u8; 32]>), KnotSyncError> {
    let replica = KnotSyncStore::from_backend(
        MemoryBackend::new(),
        space_id,
        [],
        profile,
        KnotDomain::new(recipes),
        true,
    );
    let old = Ok((StoreForm::Old, None));
    let Some(bytes) = entries.get(&storage::marker_key::<KnotDomain>(space_id)) else {
        return old;
    };
    let Some(marker) = sealed(&replica, storage_vault, RecordKind::StorageMarker, bytes)? else {
        return old;
    };
    if marker.as_slice() != KnotDomain::VOCABULARY.storage_marker {
        return Err(KnotSyncError::CheckpointStorage(
            "invalid clean storage marker".into(),
        ));
    }
    let mut previous = None;
    if let Some(bytes) = entries.get(&checkpoint_key(space_id)) {
        let Some(plaintext) = sealed(&replica, storage_vault, RecordKind::Checkpoint, bytes)?
        else {
            return old;
        };
        let value: KnotProjectionCheckpoint = serde_json::from_slice(&plaintext)
            .map_err(|error| KnotSyncError::CheckpointStorage(error.to_string()))?;
        previous = Some(checkpoint_digest(&value)?);
    }
    if let Some(bytes) = entries.get(&communal_keyring_key(space_id)) {
        if profile != KnotEncryptionProfile::CommonsDataV1 {
            return Err(KnotSyncError::WrongEncryptionProfile);
        }
        if sealed(&replica, storage_vault, RecordKind::CommunalKeyring, bytes)?.is_none() {
            return old;
        }
    }
    Ok((StoreForm::Current, previous))
}

impl KnotSyncFileStore {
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
        let scope = managed_scope(space_id);
        let observed = Arc::new(std::sync::Mutex::new(None));
        let observed_check = observed.clone();
        let check_recipes = recipes.clone();
        let backend = existing_store::open_existing(path, &scope, |entries| async move {
            let (form, previous) =
                check_managed(&entries, space_id, profile, storage_vault, check_recipes)
                    .map_err(|error| error.to_string())?;
            *observed_check.lock().unwrap() = Some(previous);
            Ok(form)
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
                Arc::new(backend),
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
