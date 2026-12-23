use std::collections::{BTreeMap, BTreeSet};
use std::fs::OpenOptions;
use std::path::Path;
use std::sync::{Arc, RwLock};

use muniment::{Backend, RedbBackend, WriteOp};
use p2panda_core::{Body, Hash, Header, Operation, SigningKey, Topic, VerifyingKey};
use p2panda_store::topics::TopicStore;
use stickleback::{
    CausalIndex, DataKeyring, MunimentStore, OperationProcessor, author_head, causal_projection,
    observed_frontier,
};
use zeroize::Zeroizing;

use super::storage::{self, RecordKind};
use super::cipher::operation_aad;
use super::{
    AsSigner, AssertedTime, EncryptionProfile, KeptBackend, LOG_ID, Listed, LocalCheck, MutationGate, Signer, StoredOperation,
    SyncCipher, SyncDomain, SyncError, SyncExt, SyncPolicy, SyncSealer, causal_entries, seal_event,
};

enum Signing<'a> {
    Key(SigningKey),
    Writer(&'a super::Writer),
}

#[derive(Clone)]
pub struct SyncStore<B, D> {
    pub(crate) store: MunimentStore<B, SyncExt>,
    pub(crate) policy: SyncPolicy,
    pub(crate) mutation_gate: MutationGate,
    pub(crate) storage_fresh: bool,
    pub(crate) domain: D,
}

impl<B, D: SyncDomain> SyncStore<B, D> {
    pub fn from_backend(
        backend: B,
        space_id: [u8; 32],
        writers: impl IntoIterator<Item = [u8; 32]>,
        encryption: EncryptionProfile,
        domain: D,
        fresh: bool,
    ) -> Self {
        Self {
            store: MunimentStore::new(backend),
            policy: SyncPolicy {
                space_id,
                writers: Arc::new(RwLock::new(writers.into_iter().collect())),
                listed: Arc::new(RwLock::new(None)),
                encryption,
                words: &D::VOCABULARY,
            },
            mutation_gate: MutationGate::default(),
            storage_fresh: fresh,
            domain,
        }
    }
}

impl<D: SyncDomain> SyncStore<KeptBackend, D> {
    pub fn open_file(
        path: impl AsRef<Path>,
        space_id: [u8; 32],
        writers: impl IntoIterator<Item = [u8; 32]>,
        encryption: EncryptionProfile,
        domain: D,
    ) -> Result<Self, D::Error> {
        let path = path.as_ref();
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let fresh = match options.open(path) {
            Ok(_) => true,
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => false,
            Err(error) => return Err(SyncError::CheckpointStorage(error.to_string()).into()),
        };
        Ok(Self::from_backend(
            Arc::new(RedbBackend::open(path)?),
            space_id,
            writers,
            encryption,
            domain,
            fresh,
        ))
    }
}

impl<B, D> SyncStore<B, D>
where
    B: Backend + Clone,
    D: SyncDomain,
{
    pub fn space_id(&self) -> [u8; 32] {
        self.policy.space_id
    }

    pub fn encryption_profile(&self) -> EncryptionProfile {
        self.policy.encryption
    }

    pub fn domain(&self) -> &D {
        &self.domain
    }

    pub fn admitted_writers(&self) -> Vec<[u8; 32]> {
        self.policy
            .writers
            .read()
            .map(|writers| writers.iter().copied().collect())
            .unwrap_or_default()
    }

    pub fn admit_writer(&self, writer: [u8; 32]) -> bool {
        self.policy
            .writers
            .write()
            .map(|mut writers| writers.insert(writer))
            .unwrap_or(false)
    }

    pub fn deny_writer(&self, writer: &[u8; 32]) -> bool {
        self.policy
            .writers
            .write()
            .map(|mut writers| writers.remove(writer))
            .unwrap_or(false)
    }

    pub fn admit_listed(&self, listed: impl Fn(&[u8; 32]) -> bool + Send + Sync + 'static) {
        let listed: Listed = Arc::new(listed);
        if let Ok(mut slot) = self.policy.listed.write() {
            *slot = Some(listed);
        }
    }

    pub fn admits(&self, writer: &[u8; 32]) -> bool {
        self.policy.admits(writer)
    }

    pub async fn authors(&self) -> Result<BTreeSet<[u8; 32]>, D::Error> {
        let logs: BTreeMap<VerifyingKey, Vec<u64>> = self
            .store
            .resolve(&Topic::from(self.policy.space_id))
            .await?;
        Ok(logs.keys().map(|author| *author.as_bytes()).collect())
    }

    pub fn replace_admitted_writers(&self, writers: impl IntoIterator<Item = [u8; 32]>) -> bool {
        let next = writers.into_iter().collect::<BTreeSet<_>>();
        self.policy
            .writers
            .write()
            .map(|mut current| {
                if *current == next {
                    return false;
                }
                *current = next;
                true
            })
            .unwrap_or(false)
    }

    pub async fn author_with_cipher(
        &self,
        signing_seed: &impl AsSigner,
        cipher: SyncCipher<'_>,
        event: &D::Event,
    ) -> Result<Operation<SyncExt>, D::Error> {
        self.author_with_cipher_at(signing_seed, cipher, event, AssertedTime::Now)
            .await
    }

    pub async fn author_with_cipher_at(
        &self,
        signing_seed: &impl AsSigner,
        cipher: SyncCipher<'_>,
        event: &D::Event,
        asserted_at: AssertedTime,
    ) -> Result<Operation<SyncExt>, D::Error> {
        let _gate = self.mutation_gate.enter().await?;
        self.author_under_gate(signing_seed, cipher, event, asserted_at)
            .await
    }

    pub(crate) async fn author_under_gate(
        &self,
        signing_seed: &impl AsSigner,
        cipher: SyncCipher<'_>,
        event: &D::Event,
        asserted_at: AssertedTime,
    ) -> Result<Operation<SyncExt>, D::Error> {
        self.require_cipher(cipher)?;
        let signing = match signing_seed.signer() {
            Signer::Seed(seed) => Signing::Key(SigningKey::from_bytes(seed)),
            Signer::Writer(writer) => Signing::Writer(writer),
        };
        let author = match &signing {
            Signing::Key(key) => *key.verifying_key().as_bytes(),
            Signing::Writer(writer) => writer.public_key(),
        };
        let records = self.load_operations().await?;
        let entries = causal_entries(&records);
        let parents = observed_frontier(&entries)?;
        let causal = CausalIndex::new(&entries);
        let closed = causal_projection(&entries)?;
        self.domain.validate_local(LocalCheck {
            event,
            author,
            records: &records,
            order: &closed.order,
            cipher,
            causal: &causal,
            parents: &parents,
            space_id: self.policy.space_id,
        })?;
        let (seq_num, backlink) = author_head(&entries, author, &LOG_ID)?;
        let plaintext = Zeroizing::new(
            serde_json::to_vec(event).map_err(|error| SyncError::Payload(error.to_string()))?,
        );
        let aad = operation_aad::<D>(self.policy.space_id, &author, seq_num);
        let ciphertext = seal_event(cipher, &aad, plaintext.as_slice())?;
        let body = Body::from_bytes(&ciphertext);
        let builder = Header::builder()
            .body(&ciphertext)
            .seq_num(seq_num)
            .backlink(backlink.map(Hash::from));
        let extensions = SyncExt {
            space_id: self.policy.space_id,
            encryption: self.policy.encryption,
            parents,
            asserted_at_ms: asserted_at.resolve(),
        };
        let header = match &signing {
            Signing::Key(key) => builder.build(key, extensions),
            Signing::Writer(writer) => writer
                .header(builder, extensions)
                .map_err(|refusal| SyncError::Signing(refusal.to_string()))?,
        };
        let operation = Operation {
            hash: header.hash(),
            header,
            body: Some(body),
        };
        self.accept_under_gate(&operation).await?;
        Ok(operation)
    }

    pub(crate) fn require_cipher(&self, cipher: SyncCipher<'_>) -> Result<(), D::Error> {
        if cipher.profile() != self.policy.encryption {
            return Err(SyncError::WrongEncryptionProfile.into());
        }
        Ok(())
    }

    pub(crate) fn require_admitted_writer(&self, writer: [u8; 32]) -> Result<(), D::Error> {
        if self.policy.admits(&writer) {
            return Ok(());
        }
        Err(SyncError::Payload(D::VOCABULARY.writer_refusal.into()).into())
    }

    pub async fn accept(&self, operation: &Operation<SyncExt>) -> Result<bool, D::Error> {
        let _gate = self.mutation_gate.enter().await?;
        self.accept_under_gate(operation).await
    }

    pub(crate) async fn accept_under_gate(
        &self,
        operation: &Operation<SyncExt>,
    ) -> Result<bool, D::Error> {
        let processor = OperationProcessor::new(self.store.clone(), self.policy.clone());
        Ok(processor.process(operation).await?.inserted())
    }

    pub(crate) async fn load_operations(&self) -> Result<Vec<StoredOperation>, D::Error> {
        let logs: BTreeMap<VerifyingKey, Vec<u64>> = self
            .store
            .resolve(&Topic::from(self.policy.space_id))
            .await?;
        let mut records = Vec::new();
        for (author, mut log_ids) in logs {
            log_ids.sort_unstable();
            log_ids.dedup();
            for log_id in log_ids {
                let Some(entries) = self
                    .store
                    .get_log_entries(&author, &log_id, None, None)
                    .await?
                else {
                    continue;
                };
                for (operation, _) in entries {
                    records.push(StoredOperation { operation, log_id });
                }
            }
        }
        Ok(records)
    }

    pub fn sync_store(&self) -> MunimentStore<B, SyncExt> {
        self.store.clone()
    }

    pub(crate) fn seal_local(
        &self,
        vault: &dyn SyncSealer,
        kind: RecordKind,
        bytes: &[u8],
    ) -> Result<Vec<u8>, SyncError> {
        storage::seal::<D>(
            vault,
            self.space_id(),
            self.encryption_profile(),
            kind,
            bytes,
        )
    }

    pub(crate) fn open_local(
        &self,
        vault: &dyn SyncSealer,
        kind: RecordKind,
        bytes: &[u8],
    ) -> Result<Zeroizing<Vec<u8>>, SyncError> {
        storage::open::<D>(
            vault,
            self.space_id(),
            self.encryption_profile(),
            kind,
            bytes,
        )
    }

    pub(crate) fn storage_marker_write(&self, vault: &dyn SyncSealer) -> Result<WriteOp, SyncError> {
        Ok(WriteOp::Put {
            key: storage::marker_key::<D>(self.space_id()),
            value: self.seal_local(
                vault,
                RecordKind::StorageMarker,
                D::VOCABULARY.storage_marker,
            )?,
        })
    }

    pub(crate) fn keyring_key(&self) -> String {
        storage::record_key::<D>("commons-keyring", self.space_id())
    }

    pub(crate) async fn require_clean_storage(
        &self,
        vault: &dyn SyncSealer,
    ) -> Result<(), D::Error> {
        if vault.is_locked() {
            return Err(SyncError::CheckpointStorage("local storage vault is locked".into()).into());
        }
        match self
            .store
            .backend()
            .get(&storage::marker_key::<D>(self.space_id()))
            .await?
        {
            Some(bytes) => {
                let marker = self.open_local(vault, RecordKind::StorageMarker, &bytes)?;
                if marker.as_slice() != D::VOCABULARY.storage_marker {
                    return Err(
                        SyncError::CheckpointStorage("invalid clean storage marker".into()).into(),
                    );
                }
                Ok(())
            },
            None if self.storage_fresh => Ok(()),
            None => Err(SyncError::CheckpointMigrationRequired.into()),
        }
    }

    pub(crate) async fn validate_existing_keyring(
        &self,
        vault: &dyn SyncSealer,
    ) -> Result<(), D::Error> {
        if let Some(bytes) = self.store.backend().get(&self.keyring_key()).await? {
            let plaintext = self.open_local(vault, RecordKind::CommunalKeyring, &bytes)?;
            DataKeyring::from_bytes(&plaintext)?;
        }
        Ok(())
    }

    pub(crate) async fn validate_keyring_matches(
        &self,
        vault: &dyn SyncSealer,
        supplied: &DataKeyring,
    ) -> Result<(), D::Error> {
        self.require_clean_storage(vault).await?;
        if let Some(bytes) = self.store.backend().get(&self.keyring_key()).await? {
            let plaintext = self.open_local(vault, RecordKind::CommunalKeyring, &bytes)?;
            let persisted = DataKeyring::from_bytes(&plaintext)?;
            if !storage::keyrings_match(supplied, &persisted)? {
                return Err(SyncError::CheckpointStorage(
                    "membership keys differ from persisted retention state; use the explicit membership handoff".into(),
                ).into());
            }
        }
        Ok(())
    }

    pub async fn persist_communal_keyring(
        &self,
        keys: &DataKeyring,
        storage_vault: &dyn SyncSealer,
    ) -> Result<(), D::Error> {
        let _gate = self.mutation_gate.enter().await?;
        if self.encryption_profile() != EncryptionProfile::CommonsDataV1 {
            return Err(SyncError::WrongEncryptionProfile.into());
        }
        self.require_clean_storage(storage_vault).await?;
        self.validate_existing_keyring(storage_vault).await?;
        let plaintext = Zeroizing::new(keys.to_bytes()?);
        let sealed = self.seal_local(storage_vault, RecordKind::CommunalKeyring, &plaintext)?;
        self.store
            .backend()
            .apply(&[
                self.storage_marker_write(storage_vault)?,
                WriteOp::Put {
                    key: self.keyring_key(),
                    value: sealed,
                },
            ])
            .await?;
        Ok(())
    }
}

#[cfg(feature = "peers")]
impl<B, D> SyncStore<B, D>
where
    B: Backend + Clone + Send + Sync + 'static,
    D: SyncDomain,
{
    pub async fn join(
        &self,
        host: &murm_sync::SpaceHost,
        peers: &impl murm_sync::PeerSource,
    ) -> Result<murm_sync::JoinedSpace<SyncExt>, stickleback::JoinError> {
        let accept_store = self.clone();
        murm_sync::JoinedSpace::join::<_, u64, _, _>(
            host,
            peers,
            stickleback::lane_id(D::VOCABULARY.lane_kind, self.policy.space_id),
            self.sync_store(),
            self.policy.space_id,
            move |operation: Operation<SyncExt>| {
                let store = accept_store.clone();
                async move { matches!(store.accept(&operation).await, Ok(true)) }
            },
        )
        .await
    }

    pub async fn join_gated(
        &self,
        host: &murm_sync::SpaceHost,
        peers: &impl murm_sync::PeerSource,
        gate: Arc<dyn murm_sync::SpaceGate>,
    ) -> Result<murm_sync::JoinedSpace<SyncExt>, stickleback::JoinError> {
        let accept_store = self.clone();
        murm_sync::JoinedSpace::join_gated::<_, u64, _, _, _>(
            host,
            peers,
            stickleback::lane_id(D::VOCABULARY.lane_kind, self.policy.space_id),
            self.sync_store(),
            self.policy.space_id,
            move |operation: Operation<SyncExt>| {
                let store = accept_store.clone();
                async move { matches!(store.accept(&operation).await, Ok(true)) }
            },
            murm_sync::SyncHooksList::<Topic>::new(),
            gate,
        )
        .await
    }
}
