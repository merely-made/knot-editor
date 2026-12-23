use std::path::Path;
use std::sync::Arc;

use knot_composition::ScenomiseRecipes;
use knot_sync::{
    KnotCheckpointRepairReceipt, KnotEncryptionProfile, KnotSyncCipher, KnotSyncError,
    KnotSyncFileStore, KnotSyncStore, RecipeValidator, SyncSealer,
};
use muniment::MemoryBackend;

fn recipes() -> Arc<dyn RecipeValidator> {
    Arc::new(ScenomiseRecipes)
}

pub trait KnotMemoryStoreExt: Sized {
    fn in_memory(space_id: [u8; 32], writers: impl IntoIterator<Item = [u8; 32]>) -> Self;
    fn in_memory_commons(space_id: [u8; 32], writers: impl IntoIterator<Item = [u8; 32]>) -> Self;
    fn in_memory_with_profile(
        space_id: [u8; 32],
        writers: impl IntoIterator<Item = [u8; 32]>,
        encryption: KnotEncryptionProfile,
    ) -> Self;
}

impl KnotMemoryStoreExt for KnotSyncStore<MemoryBackend> {
    fn in_memory(space_id: [u8; 32], writers: impl IntoIterator<Item = [u8; 32]>) -> Self {
        Self::in_memory_validated(space_id, writers, recipes())
    }

    fn in_memory_commons(space_id: [u8; 32], writers: impl IntoIterator<Item = [u8; 32]>) -> Self {
        Self::in_memory_commons_validated(space_id, writers, recipes())
    }

    fn in_memory_with_profile(
        space_id: [u8; 32],
        writers: impl IntoIterator<Item = [u8; 32]>,
        encryption: KnotEncryptionProfile,
    ) -> Self {
        Self::in_memory_with_profile_validated(space_id, writers, encryption, recipes())
    }
}

#[allow(async_fn_in_trait)]
pub trait KnotFileStoreExt: Sized {
    fn open(
        path: impl AsRef<Path>,
        space_id: [u8; 32],
        writers: impl IntoIterator<Item = [u8; 32]>,
    ) -> Result<Self, KnotSyncError>;
    fn open_commons(
        path: impl AsRef<Path>,
        space_id: [u8; 32],
        writers: impl IntoIterator<Item = [u8; 32]>,
    ) -> Result<Self, KnotSyncError>;
    fn open_with_profile(
        path: impl AsRef<Path>,
        space_id: [u8; 32],
        writers: impl IntoIterator<Item = [u8; 32]>,
        encryption: KnotEncryptionProfile,
    ) -> Result<Self, KnotSyncError>;
    async fn open_with_checkpoint_repair(
        path: impl AsRef<Path>,
        space_id: [u8; 32],
        writers: impl IntoIterator<Item = [u8; 32]>,
        cipher: KnotSyncCipher<'_>,
        storage_vault: &dyn SyncSealer,
    ) -> Result<(Self, KnotCheckpointRepairReceipt), KnotSyncError>;
    #[allow(clippy::too_many_arguments)]
    async fn open_held(
        held: knot_sync::KeptBackend,
        turns: std::sync::Arc<dyn knot_sync::SharedTurns>,
        earlier: Option<&Path>,
        create: bool,
        space_id: [u8; 32],
        writers: impl IntoIterator<Item = [u8; 32]>,
        cipher: KnotSyncCipher<'_>,
        storage_vault: &dyn SyncSealer,
    ) -> Result<(Self, KnotCheckpointRepairReceipt), KnotSyncError>;
}

impl KnotFileStoreExt for KnotSyncFileStore {
    async fn open_held(
        held: knot_sync::KeptBackend,
        turns: std::sync::Arc<dyn knot_sync::SharedTurns>,
        earlier: Option<&Path>,
        create: bool,
        space_id: [u8; 32],
        writers: impl IntoIterator<Item = [u8; 32]>,
        cipher: KnotSyncCipher<'_>,
        storage_vault: &dyn SyncSealer,
    ) -> Result<(Self, KnotCheckpointRepairReceipt), KnotSyncError> {
        Self::open_held_validated(
            held,
            turns,
            earlier,
            create,
            space_id,
            writers,
            cipher,
            storage_vault,
            recipes(),
        )
        .await
    }

    fn open(
        path: impl AsRef<Path>,
        space_id: [u8; 32],
        writers: impl IntoIterator<Item = [u8; 32]>,
    ) -> Result<Self, KnotSyncError> {
        Self::open_validated(path, space_id, writers, recipes())
    }

    fn open_commons(
        path: impl AsRef<Path>,
        space_id: [u8; 32],
        writers: impl IntoIterator<Item = [u8; 32]>,
    ) -> Result<Self, KnotSyncError> {
        Self::open_commons_validated(path, space_id, writers, recipes())
    }

    fn open_with_profile(
        path: impl AsRef<Path>,
        space_id: [u8; 32],
        writers: impl IntoIterator<Item = [u8; 32]>,
        encryption: KnotEncryptionProfile,
    ) -> Result<Self, KnotSyncError> {
        Self::open_with_profile_validated(path, space_id, writers, encryption, recipes())
    }

    async fn open_with_checkpoint_repair(
        path: impl AsRef<Path>,
        space_id: [u8; 32],
        writers: impl IntoIterator<Item = [u8; 32]>,
        cipher: KnotSyncCipher<'_>,
        storage_vault: &dyn SyncSealer,
    ) -> Result<(Self, KnotCheckpointRepairReceipt), KnotSyncError> {
        Self::open_with_checkpoint_repair_validated(
            path,
            space_id,
            writers,
            cipher,
            storage_vault,
            recipes(),
        )
        .await
    }
}
