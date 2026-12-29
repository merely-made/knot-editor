//! A released vault has a custody generation, distinct from document revisions.
//! Only the opening key is retained. Earlier releases last for one operation.
use super::*;
use std::sync::Arc;
use uuid::Uuid;

type Key = Zeroizing<[u8; 32]>;
pub(crate) type Release = Arc<dyn Fn(Option<Uuid>) -> Result<(Uuid, Key), String> + Send + Sync>;

const TAG: &[u8] = b"knot/epoch\x01";

#[derive(Clone)]
pub(super) struct Records {
    root: PathBuf,
    initial: Key,
    generation: Option<Uuid>,
    release: Option<Release>,
}

impl Records {
    pub(super) fn new(
        root: &Path,
        key: [u8; 32],
        generation: Option<Uuid>,
        release: Option<Release>,
    ) -> Self {
        Self {
            root: root.into(),
            initial: Zeroizing::new(key),
            generation,
            release,
        }
    }

    fn select(&self, id: Option<Uuid>) -> Result<(Option<Uuid>, Key), String> {
        if id.is_some() && id == self.generation {
            return Ok((id, self.initial.clone()));
        }
        if let Some(release) = &self.release {
            let (got, key) = release(id)?;
            if id.is_some_and(|id| id != got) {
                return Err("Knot received a different vault key generation".into());
            }
            return Ok((Some(got), key));
        }
        if id.is_some() {
            return Err("Knot needs an earlier vault key from Djinn".into());
        }
        Ok((self.generation, self.initial.clone()))
    }

    fn store(&self, id: Option<Uuid>) -> Result<SealedRecordStorage, String> {
        let (generation, key) = self.select(id)?;
        Ok(match generation {
            Some(id) => SealedRecordStorage::open_with_epoch(&self.root, id, *key),
            None => SealedRecordStorage::open_with_key(&self.root, *key),
        })
    }

    pub(super) fn load_record<T: DeserializeOwned>(
        &self,
        path: impl AsRef<Path>,
    ) -> Result<Option<T>, String> {
        let id = SealedRecordStorage::record_epoch(&self.root, path.as_ref())
            .map_err(|e| e.to_string())?;
        self.store(id)?.load_record(path).map_err(|e| e.to_string())
    }

    pub(super) fn save_record<T: Serialize>(
        &self,
        path: impl AsRef<Path>,
        value: &T,
    ) -> Result<(), String> {
        self.store(None)?
            .save_record(path, value)
            .map_err(|e| e.to_string())
    }

    pub(super) fn delete_record(&self, path: impl AsRef<Path>) -> Result<(), String> {
        self.store(None)?
            .delete_record(path)
            .map_err(|e| e.to_string())
    }

    fn payload_key(&self, id: Option<Uuid>, local: bool) -> Result<(Option<Uuid>, Key), String> {
        let (generation, key) = self.select(id)?;
        let sync = Zeroizing::new(blake3::derive_key(SYNC_KEY_CONTEXT, &*key));
        let key = if local {
            Zeroizing::new(blake3::derive_key(LOCAL_STORAGE_KEY_CONTEXT, &*sync))
        } else {
            sync
        };
        Ok((generation, key))
    }

    pub(super) fn seal(&self, local: bool, aad: &[u8], clear: &[u8]) -> Result<Vec<u8>, String> {
        let (generation, key) = self.payload_key(None, local)?;
        let mut header = Vec::new();
        if let Some(id) = generation {
            header.extend_from_slice(TAG);
            header.extend_from_slice(id.as_bytes());
        }
        let binding = [header.as_slice(), aad].concat();
        let sealed = seal_bytes(&key, &binding, clear).map_err(|e| e.to_string())?;
        header.extend_from_slice(&sealed);
        Ok(header)
    }

    pub(super) fn unseal(&self, local: bool, aad: &[u8], bytes: &[u8]) -> Result<Vec<u8>, String> {
        let (generation, header, sealed) = if let Some(body) = bytes.strip_prefix(TAG) {
            let (id, sealed) = body.split_at_checked(16).ok_or("missing Knot generation")?;
            let generation = Uuid::from_slice(id).map_err(|e| e.to_string())?;
            (Some(generation), &bytes[..TAG.len() + 16], sealed)
        } else {
            (None, &[][..], bytes)
        };
        let (_, key) = self.payload_key(generation, local)?;
        let binding = [header, aad].concat();
        unseal_bytes(&key, &binding, sealed).map_err(|_| "could not authenticate Knot data".into())
    }
}
