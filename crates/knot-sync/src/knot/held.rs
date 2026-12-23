use super::checkpoint_repair::{check_managed, managed_scope};
use super::*;
use crate::generic::existing_store::{StoreEntries, StoreForm, validate_known_keys};
use crate::generic::{KeptBackend, MutationGate, SharedTurns};

const COPY_BYTES: usize = 8 * 1024 * 1024;
const COPY_KEYS: usize = 256;
const HISTORY: &str = "log/";

fn refused(error: impl std::fmt::Display) -> KnotSyncError {
    KnotSyncError::CheckpointStorage(error.to_string())
}

async fn copy_keys(
    from: &KeptBackend,
    to: &KeptBackend,
    keys: &[String],
) -> Result<(), KnotSyncError> {
    let mut batch = Vec::new();
    let mut size = 0;
    for keys in keys.chunks(COPY_KEYS) {
        for (key, value) in keys.iter().zip(from.get_many(keys).await?) {
            let value =
                value.ok_or_else(|| refused(format!("{key} went missing during the copy")))?;
            if size + value.len() > COPY_BYTES && !batch.is_empty() {
                to.apply(&std::mem::take(&mut batch)).await?;
                size = 0;
            }
            size += value.len();
            batch.push(WriteOp::Put {
                key: key.clone(),
                value,
            });
        }
    }
    if !batch.is_empty() {
        to.apply(&batch).await?;
    }
    Ok(())
}

async fn copy_history(
    from: &KeptBackend,
    to: &KeptBackend,
    marker: &str,
) -> Result<(), KnotSyncError> {
    let (history, rest): (Vec<_>, Vec<_>) = from
        .list("")
        .await?
        .into_iter()
        .partition(|key| key.starts_with(HISTORY));
    let (own, rest): (Vec<_>, Vec<_>) = rest
        .into_iter()
        .filter(|key| key != marker)
        .partition(|key| key.starts_with("knot-sync/"));
    for mut keys in [history, rest, own, vec![marker.to_owned()]] {
        keys.sort_unstable();
        copy_keys(from, to, &keys).await?;
    }
    let arrived: BTreeSet<_> = to.list("").await?.into_iter().collect();
    match from
        .list("")
        .await?
        .iter()
        .find(|key| !arrived.contains(*key))
    {
        Some(key) => Err(refused(format!("{key} was not copied"))),
        None => Ok(()),
    }
}

async fn read_managed(
    held: &KeptBackend,
    space_id: [u8; 32],
) -> Result<StoreEntries, KnotSyncError> {
    let scope = managed_scope(space_id);
    let mut keys = Vec::new();
    for prefix in &scope.managed_prefixes {
        keys.extend(held.list(prefix).await?);
    }
    let values = held.get_many(&keys).await?;
    let entries = keys
        .into_iter()
        .zip(values)
        .filter_map(|(key, value)| Some((key, value?)))
        .collect();
    validate_known_keys(&entries, &scope).map_err(refused)?;
    Ok(entries)
}

impl KnotSyncFileStore {
    #[allow(clippy::too_many_arguments)]
    pub async fn open_held_validated(
        held: KeptBackend,
        turns: Arc<dyn SharedTurns>,
        earlier: Option<&Path>,
        create: bool,
        space_id: [u8; 32],
        writers: impl IntoIterator<Item = [u8; 32]>,
        cipher: KnotSyncCipher<'_>,
        storage_vault: &dyn SyncSealer,
        recipes: Arc<dyn RecipeValidator>,
    ) -> Result<(Self, KnotCheckpointRepairReceipt), KnotSyncError> {
        if storage_vault.is_locked() {
            return Err(refused("local storage vault is locked"));
        }
        let writers: BTreeSet<_> = writers.into_iter().collect();
        let profile = cipher.profile();
        let gate = MutationGate::shared(turns);
        let marker = storage::marker_key::<KnotDomain>(space_id);
        let entered = gate.enter().await?;
        let mut fresh = false;
        if held.get(&marker).await?.is_none() {
            match earlier {
                Some(path) => {
                    let (file, _) = Self::open_with_checkpoint_repair_validated(
                        path,
                        space_id,
                        writers.iter().copied(),
                        cipher,
                        storage_vault,
                        recipes.clone(),
                    )
                    .await?;
                    copy_history(file.sync_store().backend(), &held, &marker).await?;
                },
                None if held.list("").await?.is_empty() => {
                    if !create {
                        return Err(refused("no Knot history is kept for this persona yet"));
                    }
                    fresh = true;
                },
                None => {
                    return Err(refused(
                        "the shared history belongs to another space or an unfinished copy",
                    ));
                },
            }
        }
        let mut store = Self::from_backend(
            held.clone(),
            space_id,
            writers,
            profile,
            KnotDomain::new(recipes.clone()),
            fresh,
        );
        store.mutation_gate = gate;
        if fresh {
            drop(entered);
            let checkpoint = store
                .save_checkpoint_with_cipher(cipher, storage_vault)
                .await?;
            let receipt = KnotCheckpointRepairReceipt {
                previous_checkpoint: None,
                checkpoint: Some(checkpoint_repair::checkpoint_digest(&checkpoint)?),
            };
            return Ok((store, receipt));
        }
        let entries = read_managed(&held, space_id).await?;
        let (form, previous) = check_managed(&entries, space_id, profile, storage_vault, recipes)?;
        if matches!(form, StoreForm::Old) {
            return Err(KnotSyncError::CheckpointMigrationRequired);
        }
        Ok((
            store,
            KnotCheckpointRepairReceipt {
                previous_checkpoint: previous,
                checkpoint: previous,
            },
        ))
    }
}

#[cfg(test)]
#[path = "held_tests.rs"]
mod tests;
