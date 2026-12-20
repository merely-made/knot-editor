use serde::Serialize;
use serde::de::DeserializeOwned;
use stickleback::{CausalError, CausalIndex, GroupCryptoError, ProcessError};
use muniment::StoreError;
use zeroize::Zeroize;

use super::{StoredOperation, SyncCipher, SyncError};

#[derive(Clone, Copy, Debug)]
pub struct Vocabulary {
    pub operation_aad: &'static [u8],
    pub lane_kind: &'static str,
    pub key_prefix: &'static str,
    pub storage_format: &'static str,
    pub storage_marker: &'static [u8],
    pub writer_refusal: &'static str,
    pub wrong_space: (&'static str, &'static str),
    pub wrong_profile: (&'static str, &'static str),
    pub unadmitted_writer: (&'static str, &'static str),
    pub missing_body: (&'static str, &'static str),
    pub bad_group_body: (&'static str, &'static str),
    pub bad_causality: &'static str,
}

pub struct LocalCheck<'a, D: SyncDomain> {
    pub event: &'a D::Event,
    pub author: [u8; 32],
    pub records: &'a [StoredOperation],
    pub order: &'a [usize],
    pub cipher: SyncCipher<'a>,
    pub causal: &'a CausalIndex<'a, u64>,
    pub parents: &'a [[u8; 32]],
    pub space_id: [u8; 32],
}

pub trait SyncDomain: Clone + Send + Sync + 'static {
    type Event: Serialize + DeserializeOwned + Zeroize + Send + Sync;
    type Error: From<SyncError>
        + From<StoreError>
        + From<ProcessError>
        + From<CausalError>
        + From<GroupCryptoError>
        + std::error::Error
        + Send
        + Sync
        + 'static;

    const VOCABULARY: Vocabulary;

    fn validate_local(&self, check: LocalCheck<'_, Self>) -> Result<(), Self::Error>;
}
