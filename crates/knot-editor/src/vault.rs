use std::path::{Path, PathBuf};

use esp::embed::VectorIndex;
use personae::{SealedRecordStorage, seal_bytes, unseal_bytes};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

use knot_sync::{SyncSealer, VaultDocument};

use crate::embedding::KnotIndexIdentity;

pub(crate) const INDEX_PATH: &str = "knot/documents.json";
pub(crate) const SEARCH_INDEX_PATH: &str = "knot/search-index.json";
const DERIVED_CACHE_PATH_CONTEXT: &str = "mere.knot.derived-cache-path.v1";
const DERIVED_CACHE_VERSION: u64 = 1;
const INDEX_VERSION: u64 = 1;
const SYNC_KEY_CONTEXT: &str = "mere.knot.personal-vault-sync.v1";
const LOCAL_STORAGE_KEY_CONTEXT: &str = "mere.knot.local-storage-protection.v1";

#[derive(Clone, Debug, Default, Serialize, Deserialize, Zeroize, ZeroizeOnDrop)]
struct VaultIndex {
    version: u64,
    revision: u64,
    documents: Vec<VaultDocument>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct DerivedCacheBlob {
    version: u64,
    bytes: Vec<u8>,
}

#[derive(Clone, Debug)]
pub struct KnotSealedSearchIndex {
    pub identity: Option<KnotIndexIdentity>,
    pub index: VectorIndex<String>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum SealedSearchRecord {
    Identified {
        identity: KnotIndexIdentity,
        index: VectorIndex<String>,
    },
    Unidentified(VectorIndex<String>),
}

#[derive(Serialize)]
struct SealedSearchRecordRef<'a> {
    identity: &'a KnotIndexIdentity,
    index: &'a VectorIndex<String>,
}

pub struct KnotVault {
    root: PathBuf,
    store: Option<SealedRecordStorage>,
    sync_key: Option<Zeroizing<[u8; 32]>>,
    index: VaultIndex,
}

impl KnotVault {
    pub fn open(root: impl Into<PathBuf>, key: [u8; 32]) -> Result<Self, String> {
        let root = root.into();
        let sync_key = Zeroizing::new(blake3::derive_key(SYNC_KEY_CONTEXT, &key));
        let store = SealedRecordStorage::open_with_key(&root, key);
        let index = store
            .load_record::<VaultIndex>(INDEX_PATH)
            .map_err(|error| format!("could not load Knot vault: {error}"))?
            .unwrap_or_else(|| VaultIndex {
                version: INDEX_VERSION,
                revision: 0,
                documents: Vec::new(),
            });
        if index.version != INDEX_VERSION {
            return Err(format!(
                "unsupported Knot vault index version {}",
                index.version
            ));
        }
        Ok(Self {
            root,
            store: Some(store),
            sync_key: Some(sync_key),
            index,
        })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    #[cfg(feature = "peers")]
    pub(crate) fn fork_read_handle(&self) -> Result<Self, String> {
        let store = self
            .store
            .as_ref()
            .ok_or_else(|| "cannot fork a locked Knot vault".to_string())?;
        let sync_key = self
            .sync_key
            .as_ref()
            .ok_or_else(|| "cannot fork a locked Knot vault".to_string())?;
        Ok(Self {
            root: self.root.clone(),
            store: Some(store.clone()),
            sync_key: Some(sync_key.clone()),
            index: self.index.clone(),
        })
    }

    pub fn is_locked(&self) -> bool {
        self.store.is_none()
    }

    pub fn revision(&self) -> u64 {
        self.index.revision
    }

    pub fn documents(&self) -> impl Iterator<Item = &VaultDocument> {
        self.index.documents.iter()
    }

    pub fn put(&mut self, document: VaultDocument) -> Result<(), String> {
        self.require_unlocked()?;
        if let Some(existing) = self
            .index
            .documents
            .iter_mut()
            .find(|existing| existing.id == document.id)
        {
            existing.zeroize();
            *existing = document;
        } else {
            self.index.documents.push(document);
        }
        self.index
            .documents
            .sort_by(|left, right| left.id.cmp(&right.id));
        self.index.revision = self.index.revision.saturating_add(1).max(1);
        self.save()
    }

    pub(crate) fn replace_projection(
        &mut self,
        mut documents: Vec<VaultDocument>,
    ) -> Result<bool, String> {
        self.require_unlocked()?;
        documents.sort_by(|left, right| left.id.cmp(&right.id));
        if self.index.documents == documents {
            return Ok(false);
        }
        let removed = self
            .index
            .documents
            .iter()
            .filter(|current| {
                !documents
                    .iter()
                    .any(|replacement| replacement.id == current.id)
            })
            .map(|document| document.id.clone())
            .collect::<Vec<_>>();
        for id in removed {
            self.delete_derived_cache(&id)?;
        }
        self.index.documents.zeroize();
        self.index.documents = documents;
        self.index.revision = self.index.revision.saturating_add(1).max(1);
        self.save()?;
        Ok(true)
    }

    pub fn body(&self, id: &str) -> Option<&[u8]> {
        if self.is_locked() {
            return None;
        }
        self.index
            .documents
            .iter()
            .find(|document| document.id == id)
            .map(|document| document.body.as_slice())
    }

    pub fn store_search_index(
        &self,
        identity: &KnotIndexIdentity,
        index: &VectorIndex<String>,
    ) -> Result<(), String> {
        self.store
            .as_ref()
            .ok_or_else(|| "Knot vault is locked".to_string())?
            .save_record(
                SEARCH_INDEX_PATH,
                &SealedSearchRecordRef { identity, index },
            )
            .map_err(|error| format!("could not save Knot vault search index: {error}"))
    }

    pub fn load_search_index(&self) -> Result<Option<KnotSealedSearchIndex>, String> {
        let record = self
            .store
            .as_ref()
            .ok_or_else(|| "Knot vault is locked".to_string())?
            .load_record::<SealedSearchRecord>(SEARCH_INDEX_PATH)
            .map_err(|error| format!("could not load Knot vault search index: {error}"))?;
        Ok(record.map(|record| match record {
            SealedSearchRecord::Identified { identity, index } => KnotSealedSearchIndex {
                identity: Some(identity),
                index,
            },
            SealedSearchRecord::Unidentified(index) => KnotSealedSearchIndex {
                identity: None,
                index,
            },
        }))
    }

    #[cfg(test)]
    pub(crate) fn store_search_index_unidentified(
        &self,
        index: &VectorIndex<String>,
    ) -> Result<(), String> {
        self.store
            .as_ref()
            .ok_or_else(|| "Knot vault is locked".to_string())?
            .save_record(SEARCH_INDEX_PATH, index)
            .map_err(|error| format!("could not save Knot vault search index: {error}"))
    }

    #[cfg(test)]
    pub(crate) fn store_search_record_verbatim(
        &self,
        record: &serde_json::Value,
    ) -> Result<(), String> {
        self.store
            .as_ref()
            .ok_or_else(|| "Knot vault is locked".to_string())?
            .save_record(SEARCH_INDEX_PATH, record)
            .map_err(|error| format!("could not save Knot vault search index: {error}"))
    }

    pub(crate) fn store_derived_cache<T>(&self, id: &str, value: &T) -> Result<(), String>
    where
        T: Serialize,
    {
        let bytes = serde_json::to_vec(value)
            .map_err(|error| format!("could not encode Knot derived cache: {error}"))?;
        let path = self.derived_cache_path(id)?;
        self.store
            .as_ref()
            .ok_or_else(|| "Knot vault is locked".to_string())?
            .save_record(
                path,
                &DerivedCacheBlob {
                    version: DERIVED_CACHE_VERSION,
                    bytes,
                },
            )
            .map_err(|error| format!("could not seal Knot derived cache: {error}"))
    }

    pub(crate) fn load_derived_cache<T>(&self, id: &str) -> Result<Option<T>, String>
    where
        T: DeserializeOwned,
    {
        let path = self.derived_cache_path(id)?;
        let blob = self
            .store
            .as_ref()
            .ok_or_else(|| "Knot vault is locked".to_string())?
            .load_record::<DerivedCacheBlob>(path)
            .map_err(|error| format!("could not unseal Knot derived cache: {error}"))?;
        let Some(blob) = blob else {
            return Ok(None);
        };
        if blob.version != DERIVED_CACHE_VERSION {
            return Ok(None);
        }
        serde_json::from_slice(&blob.bytes)
            .map(Some)
            .map_err(|error| format!("could not decode Knot derived cache: {error}"))
    }

    fn delete_derived_cache(&self, id: &str) -> Result<(), String> {
        let path = self.derived_cache_path(id)?;
        self.store
            .as_ref()
            .ok_or_else(|| "Knot vault is locked".to_string())?
            .delete_record(path)
            .map_err(|error| format!("could not delete Knot derived cache: {error}"))
    }

    fn derived_cache_path(&self, id: &str) -> Result<PathBuf, String> {
        let key = self
            .sync_key
            .as_ref()
            .ok_or_else(|| "Knot vault is locked".to_string())?;
        let path_key = Zeroizing::new(blake3::derive_key(DERIVED_CACHE_PATH_CONTEXT, &**key));
        let digest = blake3::keyed_hash(&*path_key, id.as_bytes());
        Ok(PathBuf::from(format!(
            "knot/derived-cache/{}.json",
            digest.to_hex()
        )))
    }

    pub(crate) fn seal_sync_payload(
        &self,
        aad: &[u8],
        plaintext: &[u8],
    ) -> Result<Vec<u8>, String> {
        let key = self
            .sync_key
            .as_ref()
            .ok_or_else(|| "Knot vault is locked".to_string())?;
        seal_bytes(key, aad, plaintext)
            .map_err(|error| format!("could not seal Knot sync payload: {error}"))
    }

    pub(crate) fn seal_local_storage(
        &self,
        aad: &[u8],
        plaintext: &[u8],
    ) -> Result<Vec<u8>, String> {
        let sync_key = self
            .sync_key
            .as_ref()
            .ok_or_else(|| "Knot vault is locked".to_string())?;
        let key = Zeroizing::new(blake3::derive_key(LOCAL_STORAGE_KEY_CONTEXT, &**sync_key));
        seal_bytes(&key, aad, plaintext)
            .map_err(|_| "could not seal Knot local storage".to_string())
    }

    pub(crate) fn unseal_local_storage(
        &self,
        aad: &[u8],
        ciphertext: &[u8],
    ) -> Result<Vec<u8>, String> {
        let sync_key = self
            .sync_key
            .as_ref()
            .ok_or_else(|| "Knot vault is locked".to_string())?;
        let key = Zeroizing::new(blake3::derive_key(LOCAL_STORAGE_KEY_CONTEXT, &**sync_key));
        unseal_bytes(&key, aad, ciphertext)
            .map_err(|_| "could not authenticate Knot local storage".to_string())
    }

    pub(crate) fn unseal_sync_payload(
        &self,
        aad: &[u8],
        ciphertext: &[u8],
    ) -> Result<Vec<u8>, String> {
        let key = self
            .sync_key
            .as_ref()
            .ok_or_else(|| "Knot vault is locked".to_string())?;
        unseal_bytes(key, aad, ciphertext)
            .map_err(|error| format!("could not unseal Knot sync payload: {error}"))
    }

    pub fn lock(&mut self) {
        self.index.zeroize();
        self.index = VaultIndex::default();
        self.store = None;
        self.sync_key = None;
    }

    pub fn unlock(&mut self, key: [u8; 32]) -> Result<(), String> {
        if !self.is_locked() {
            return Ok(());
        }
        let store = SealedRecordStorage::open_with_key(&self.root, key);
        let index = store
            .load_record::<VaultIndex>(INDEX_PATH)
            .map_err(|error| format!("could not unlock Knot vault: {error}"))?
            .ok_or_else(|| "Knot vault index is absent".to_string())?;
        if index.version != INDEX_VERSION {
            return Err(format!(
                "unsupported Knot vault index version {}",
                index.version
            ));
        }
        self.store = Some(store);
        self.sync_key = Some(Zeroizing::new(blake3::derive_key(SYNC_KEY_CONTEXT, &key)));
        self.index = index;
        Ok(())
    }

    fn require_unlocked(&self) -> Result<(), String> {
        if self.is_locked() {
            Err("Knot vault is locked".into())
        } else {
            Ok(())
        }
    }

    fn save(&self) -> Result<(), String> {
        self.store
            .as_ref()
            .ok_or_else(|| "Knot vault is locked".to_string())?
            .save_record(INDEX_PATH, &self.index)
            .map_err(|error| format!("could not save Knot vault: {error}"))
    }
}

impl Drop for KnotVault {
    fn drop(&mut self) {
        self.index.zeroize();
    }
}

impl SyncSealer for KnotVault {
    fn is_locked(&self) -> bool {
        KnotVault::is_locked(self)
    }

    fn seal_sync_payload(&self, aad: &[u8], plaintext: &[u8]) -> Result<Vec<u8>, String> {
        KnotVault::seal_sync_payload(self, aad, plaintext)
    }

    fn unseal_sync_payload(&self, aad: &[u8], ciphertext: &[u8]) -> Result<Vec<u8>, String> {
        KnotVault::unseal_sync_payload(self, aad, ciphertext)
    }

    fn seal_local_storage(&self, aad: &[u8], plaintext: &[u8]) -> Result<Vec<u8>, String> {
        KnotVault::seal_local_storage(self, aad, plaintext)
    }

    fn unseal_local_storage(&self, aad: &[u8], ciphertext: &[u8]) -> Result<Vec<u8>, String> {
        KnotVault::unseal_local_storage(self, aad, ciphertext)
    }
}

#[cfg(test)]
mod tests;
