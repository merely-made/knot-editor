use muniment::StoreError;
use stickleback::{CausalError, GroupCryptoError, ProcessError};

#[derive(Debug, thiserror::Error)]
pub enum SyncError {
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error(transparent)]
    Process(#[from] ProcessError),
    #[error(transparent)]
    Causal(#[from] CausalError),
    #[error(transparent)]
    GroupCrypto(#[from] GroupCryptoError),
    #[error("sync payload: {0}")]
    Payload(String),
    #[error("sync cipher does not match the space's signed encryption profile")]
    WrongEncryptionProfile,
    #[error("local storage is in an old form this build does not read (before sealed local custody)")]
    CheckpointMigrationRequired,
    #[error("local storage: {0}")]
    CheckpointStorage(String),
    #[error("the writer did not sign: {0}")]
    Signing(String),
}
