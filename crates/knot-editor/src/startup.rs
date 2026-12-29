use crate::KnotFileStoreExt as _;
use std::fs;
use std::path::{Path, PathBuf};
#[cfg(feature = "peers")]
use std::sync::Arc;

mod release;

use ostiary::app_admission::AppId;
use castellan_client::custody::{EpochKeyRequest, ReleasedEpochKey};
use castellan_client::custody_client::{
    BlockingCustodyClient, CustodyClient, CustodyClientError,
};
use personae::PersonaId;
use zeroize::Zeroizing;

use crate::listed::KnotDevice;
use crate::shared_history::SharedHistory;

use crate::{
    KnotCheckpointRepairReceipt, KnotEndpoint, KnotResidentSource, KnotSyncCipher, KnotSyncEvent,
    KnotSyncFileStore, KnotVault, KnotWriteGrant, VaultDocument,
};
#[cfg(feature = "peers")]
use crate::KnotPublishSource;

pub const VAULT_KEY_CONTEXT: &str = "mere.knot.persona-vault.root.v1";
pub const KNOT_APP_ID: &str = "knot-editor";
const SPACE_ID_CONTEXT: &str = "mere.knot.persona-vault.space.v1";
const KNOT_VAULT_DIR: &str = "vault";
const KNOT_SYNC_FILE: &str = "knot/sync.redb";

pub struct PersonalVaultKeys {
    vault_key: Zeroizing<[u8; 32]>,
    generation: uuid::Uuid,
    release: Option<crate::vault::generations::Release>,
    device: KnotDevice,
    history: Option<SharedHistory>,
}

impl PersonalVaultKeys {
    pub fn requests() -> Vec<EpochKeyRequest> {
        vec![EpochKeyRequest::secret(VAULT_KEY_CONTEXT, false)]
    }

    pub fn from_released(keys: &[ReleasedEpochKey], device: KnotDevice) -> Result<Self, String> {
        let request = &Self::requests()[0];
        let vault = keys
            .iter()
            .find(|key| key.request == *request)
            .ok_or_else(|| format!("djinn's release lacks {}", request.context))?;
        Ok(Self {
            vault_key: Zeroizing::new(vault.key),
            generation: vault.generation,
            release: None,
            device,
            history: None,
        })
    }

    pub fn from_djinn(persona: PersonaId, device_label: Option<&str>) -> Result<Self, String> {
        let mut client =
            BlockingCustodyClient::open_declared(AppId::new(KNOT_APP_ID), crate::declaration::app_declaration())
                .map_err(custody_error)?;
        let keys = client
            .release_epoch_keys(
                *persona.as_uuid(),
                device_label.map(str::to_owned),
                Self::requests(),
            )
            .map_err(custody_error)?;
        let device = KnotDevice::from_djinn(persona, device_label.map(str::to_owned))?;
        Self::live(&keys, device, persona, device_label, SharedHistory::open(persona)?)
    }

    pub async fn from_djinn_async(
        persona: PersonaId,
        device_label: Option<&str>,
    ) -> Result<Self, String> {
        let mut client = CustodyClient::open_declared(AppId::new(KNOT_APP_ID), crate::declaration::app_declaration())
            .await
            .map_err(custody_error)?;
        let keys = client
            .release_epoch_keys(
                *persona.as_uuid(),
                device_label.map(str::to_owned),
                Self::requests(),
            )
            .await
            .map_err(custody_error)?;
        let label = device_label.map(str::to_owned);
        let (device, history) = tokio::task::spawn_blocking(move || {
            Ok::<_, String>((
                KnotDevice::from_djinn(persona, label)?,
                SharedHistory::open(persona)?,
            ))
        })
        .await
        .map_err(|error| format!("djinn's device keys were not answered: {error}"))??;
        Self::live(&keys, device, persona, device_label, history)
    }

    fn live(
        keys: &[ReleasedEpochKey],
        device: KnotDevice,
        persona: PersonaId,
        device_label: Option<&str>,
        history: SharedHistory,
    ) -> Result<Self, String> {
        let mut live = Self::from_released(keys, device)?.with_history(history);
        live.release = Some(release::worker(persona, device_label.map(str::to_owned))?);
        Ok(live)
    }

    fn open_vault(&self, root: &Path) -> Result<KnotVault, String> {
        KnotVault::open_released(root, self.generation, *self.vault_key, self.release.clone())
    }

    pub fn with_history(mut self, history: SharedHistory) -> Self {
        self.history = Some(history);
        self
    }

    pub fn writer(&self) -> [u8; 32] {
        self.device.author()
    }

    pub fn device(&self) -> &KnotDevice {
        &self.device
    }

    fn writers(&self, admitted: impl IntoIterator<Item = [u8; 32]>) -> Vec<[u8; 32]> {
        let mut writers = vec![self.writer()];
        writers.extend(admitted);
        writers.sort_unstable();
        writers.dedup();
        writers
    }
}

pub(crate) fn custody_error(error: CustodyClientError) -> String {
    match error.is_pending() {
        true => format!("the Knot persona is pending until djinn is running and unlocked: {error}"),
        false => format!("djinn did not release the Knot persona's keys: {error}"),
    }
}

pub struct StartupUnlockedPersonalVault {
    vault: KnotVault,
    store: KnotSyncFileStore,
    device: KnotDevice,
    checkpoint_repair: KnotCheckpointRepairReceipt,
}

impl StartupUnlockedPersonalVault {
    pub fn open_existing(
        data_root: impl AsRef<Path>,
        persona: PersonaId,
        keys: impl FnOnce() -> Result<PersonalVaultKeys, String>,
    ) -> Result<Self, String> {
        let data_root = data_root.as_ref();
        let vault_root = persona_vault_root(data_root, persona);
        let store_path = vault_root.join(KNOT_SYNC_FILE);
        let missing = "the selected persona has no existing Knot mere operation store";
        if !store_path.parent().is_some_and(Path::is_dir) {
            return Err(missing.into());
        }
        let keys = keys()?;
        if keys.history.is_none() && !store_path.is_file() {
            return Err(missing.into());
        }
        let settings = crate::KnotSettings::load(&crate::knot_settings_path(data_root, persona))
            .map_err(|error| error.to_string())?;
        let admitted = settings
            .sync
            .map(|sync| sync.paired_writer_keys())
            .transpose()
            .map_err(|error| error.to_string())?
            .unwrap_or_default();
        let writers = keys.writers(admitted);
        let space_id = blake3::derive_key(SPACE_ID_CONTEXT, persona.as_uuid().as_bytes());
        let vault = keys.open_vault(&vault_root)?;
        let (store, checkpoint_repair) =
            open_store(&store_path, false, &keys, space_id, writers, &vault)?;
        let projection = pollster::block_on(store.projection(&vault))
            .map_err(|error| format!("could not inspect existing Knot history: {error}"))?;
        let recorded = match &keys.history {
            Some(_) => pollster::block_on(store.recorded_document_ids(&vault))
                .map_err(|error| format!("could not inspect existing Knot history: {error}"))?,
            None => Default::default(),
        };
        if vault.documents().any(|document| {
            !projection.documents.contains(document) && !recorded.contains(&document.id)
        }) {
            return Err("existing vault material differs from recorded history; reconcile it through its owner before attaching composition retention".into());
        }
        Ok(Self {
            vault,
            store,
            device: keys.device,
            checkpoint_repair,
        })
    }

    pub fn open(
        data_root: impl AsRef<Path>,
        persona: PersonaId,
        keys: PersonalVaultKeys,
        admitted: impl IntoIterator<Item = [u8; 32]>,
    ) -> Result<Self, String> {
        let data_root = data_root.as_ref();

        let vault_root = persona_vault_root(data_root, persona);
        fs::create_dir_all(vault_root.join("knot"))
            .map_err(|error| format!("could not create Knot persona vault: {error}"))?;
        let vault = keys.open_vault(&vault_root)?;
        let space_id = blake3::derive_key(SPACE_ID_CONTEXT, persona.as_uuid().as_bytes());
        let writers = keys.writers(admitted);
        let (store, checkpoint_repair) = open_store(
            &vault_root.join(KNOT_SYNC_FILE),
            true,
            &keys,
            space_id,
            writers,
            &vault,
        )?;

        let authority = Self {
            vault,
            store,
            device: keys.device,
            checkpoint_repair,
        };
        authority.refuse_unsynced_vault()?;
        Ok(authority)
    }

    pub fn author_document(&self, document: VaultDocument) -> Result<(), String> {
        pollster::block_on(self.store.author(
            self.device.writer(),
            &self.vault,
            &KnotSyncEvent::Put(document),
        ))
        .map(|_| ())
        .map_err(|error| format!("could not author Knot persona document: {error}"))
    }

    pub fn writer(&self) -> [u8; 32] {
        self.device.author()
    }

    pub fn device(&self) -> &KnotDevice {
        &self.device
    }

    pub fn store(&self) -> &KnotSyncFileStore {
        &self.store
    }

    pub fn checkpoint_repair(&self) -> &KnotCheckpointRepairReceipt {
        &self.checkpoint_repair
    }

    pub fn relation_projection(&self) -> Result<crate::KnotDocumentProjection, String> {
        pollster::block_on(self.store.projection(&self.vault))
            .map_err(|error| format!("could not read Knot relation projection: {error}"))
    }

    pub fn into_endpoint(self, grant: KnotWriteGrant) -> Result<KnotEndpoint, String> {
        Ok(self.into_resident_source()?.session(Some(grant)))
    }

    pub fn into_resident_source(self) -> Result<KnotResidentSource, String> {
        Ok(self.into_resident_source_and_device()?.0)
    }

    pub fn into_resident_source_and_device(
        self,
    ) -> Result<(KnotResidentSource, KnotDevice), String> {
        let source =
            KnotResidentSource::from_synced_vault(self.vault, self.store, self.device.writer())?;
        Ok((source, self.device))
    }

    #[cfg(feature = "peers")]
    pub fn into_endpoint_and_publish_source(
        self,
        grant: KnotWriteGrant,
    ) -> Result<(KnotEndpoint, KnotPublishSource), String> {
        let (source, publish) = self.into_resident_source_and_publish_source()?;
        Ok((source.session(Some(grant)), publish))
    }

    #[cfg(feature = "peers")]
    pub fn into_resident_source_and_publish_source(
        self,
    ) -> Result<(KnotResidentSource, KnotPublishSource), String> {
        let publish_vault = Arc::new(self.vault.fork_read_handle()?);
        let publish_store = self.store.clone();
        let publish_identity = self.device.carrier().keypair().clone();
        let source =
            KnotResidentSource::from_synced_vault(self.vault, self.store, self.device.writer())?;
        Ok((
            source,
            KnotPublishSource::from_unlocked(publish_identity, publish_store, publish_vault),
        ))
    }

    fn refuse_unsynced_vault(&self) -> Result<(), String> {
        let projection = pollster::block_on(self.store.projection(&self.vault))
            .map_err(|error| format!("could not inspect Knot persona sync store: {error}"))?;
        if projection.documents.is_empty()
            && projection.conflicts.is_empty()
            && projection.pending.is_empty()
            && self.vault.documents().next().is_some()
        {
            return Err(crate::old_form::refusal(
                self.vault.root().join(crate::vault::INDEX_PATH).display(),
                "vault documents with no signed history",
            ));
        }
        Ok(())
    }
}

fn open_store(
    path: &Path,
    create: bool,
    keys: &PersonalVaultKeys,
    space_id: [u8; 32],
    writers: Vec<[u8; 32]>,
    vault: &KnotVault,
) -> Result<(KnotSyncFileStore, KnotCheckpointRepairReceipt), String> {
    let cipher = KnotSyncCipher::Personal(vault);
    let opened = match &keys.history {
        Some(history) => pollster::block_on(KnotSyncFileStore::open_held(
            history.backend(),
            history.turns(),
            path.is_file().then_some(path),
            create,
            space_id,
            writers,
            cipher,
            vault,
        )),
        None => pollster::block_on(KnotSyncFileStore::open_with_checkpoint_repair(
            path, space_id, writers, cipher, vault,
        )),
    };
    opened.map_err(|error| {
        format!(
            "could not open Knot persona sync store; another resident may already own this persona: {error}"
        )
    })
}

pub fn persona_vault_root(data_root: &Path, persona: PersonaId) -> PathBuf {
    data_root
        .join(pandect::PERSONAS_DIR)
        .join(persona.as_uuid().to_string())
        .join(KNOT_VAULT_DIR)
}

#[cfg(test)]
pub(crate) fn fixture_keys(epoch: u8, device: u8) -> PersonalVaultKeys {
    let keys = PersonalVaultKeys::requests()
        .into_iter()
        .map(|request| {
            let key = blake3::derive_key(&request.context, &[epoch; 32]);
            ReleasedEpochKey { request, key, generation: uuid::Uuid::from_bytes([epoch; 16]) }
        })
        .collect::<Vec<_>>();
    PersonalVaultKeys::from_released(&keys, KnotDevice::fixture([device; 32])).unwrap()
}

#[cfg(test)]
mod existing_attachment_tests {
    use super::*;

    #[test]
    fn missing_mere_refuses_before_asking_djinn_or_creating_root() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("absent");
        let error = StartupUnlockedPersonalVault::open_existing(&root, PersonaId::new(), || {
            Err("djinn was asked".into())
        })
        .err()
        .unwrap();
        assert!(error.contains("no existing Knot mere"), "{error}");
        assert!(!root.exists());
    }

    #[test]
    fn a_pending_persona_opens_nothing() {
        let temp = tempfile::tempdir().unwrap();
        let persona = PersonaId::new();
        let store = persona_vault_root(temp.path(), persona).join(KNOT_SYNC_FILE);
        fs::create_dir_all(store.parent().unwrap()).unwrap();
        fs::write(&store, b"not opened without released keys").unwrap();
        let error = StartupUnlockedPersonalVault::open_existing(temp.path(), persona, || {
            Err("the Knot persona is pending".into())
        })
        .err()
        .unwrap();
        assert!(error.contains("pending"), "{error}");
        assert_eq!(
            fs::read(store).unwrap(),
            b"not opened without released keys"
        );
    }

    #[test]
    fn a_release_missing_a_key_is_refused() {
        assert!(PersonalVaultKeys::from_released(&[], KnotDevice::fixture([3; 32])).is_err());
    }
}

#[cfg(test)]
mod tests {
    use graphshell_endpoint::{ProjectionCatalog, ProjectionSource};
    use tempfile::tempdir;

    use super::*;

    #[test]
    fn released_keys_open_signed_sealed_persona_truth() {
        let root = tempdir().unwrap();
        let persona = PersonaId::new();

        let authority =
            StartupUnlockedPersonalVault::open(root.path(), persona, fixture_keys(1, 2), [])
                .unwrap();
        let duplicate = match StartupUnlockedPersonalVault::open(
            root.path(),
            persona,
            fixture_keys(1, 2),
            [],
        ) {
            Ok(_) => panic!("a second persona owner must be refused promptly"),
            Err(error) => error,
        };
        assert!(duplicate.contains("another resident may already own this persona"));
        assert_eq!(
            fixture_keys(1, 2).writer(),
            authority.writer(),
            "pairing facts derive beside the resident without reopening its stores",
        );
        assert_ne!(
            fixture_keys(1, 3).writer(),
            authority.writer(),
            "each device of a persona is its own writer",
        );
        authority
            .author_document(VaultDocument {
                id: "field-note".into(),
                title: "Field note".into(),
                body: b"# Private\n".to_vec(),
                media_type: "text/djot".into(),
            })
            .unwrap();
        let mut endpoint = authority.into_endpoint(KnotWriteGrant::new(4096)).unwrap();
        let request = endpoint.describe().projections.remove(0).request;
        let snapshot = endpoint.snapshot(request).unwrap();
        assert!(!snapshot.scene.tables.items.is_empty());

        drop(endpoint);
        let reopened =
            StartupUnlockedPersonalVault::open(root.path(), persona, fixture_keys(1, 2), [])
                .unwrap()
                .into_endpoint(KnotWriteGrant::new(4096))
                .unwrap();
        drop(reopened);

        let clear = b"# Private\n";
        let mut found_cleartext = false;
        for entry in walk_files(root.path()) {
            let bytes = fs::read(entry).unwrap();
            found_cleartext |= bytes.windows(clear.len()).any(|window| window == clear);
        }
        assert!(!found_cleartext, "persona truth must remain opaque at rest");
    }

    #[test]
    fn vault_documents_without_signed_history_are_refused_by_name() {
        let root = tempdir().unwrap();
        let persona = PersonaId::new();
        let keys = fixture_keys(1, 2);
        let vault_root = persona_vault_root(root.path(), persona);
        let mut vault = KnotVault::open(&vault_root, *keys.vault_key).unwrap();
        vault
            .put(VaultDocument {
                id: "before-sync".into(),
                title: "Before sync".into(),
                body: b"written before the vault synced".to_vec(),
                media_type: "text/djot".into(),
            })
            .unwrap();
        drop(vault);
        let index = vault_root.join(crate::vault::INDEX_PATH);
        let before = fs::read(&index).unwrap();

        let error = match StartupUnlockedPersonalVault::open(root.path(), persona, keys, []) {
            Ok(_) => panic!("unsynced vault documents must be refused"),
            Err(error) => error,
        };
        assert!(
            error.starts_with(&format!(
                "{} is in an old form this build does not read",
                index.display()
            )),
            "{error}"
        );
        assert_eq!(fs::read(&index).unwrap(), before, "the vault is left as it is");
    }

    fn walk_files(root: &Path) -> Vec<PathBuf> {
        let mut pending = vec![root.to_path_buf()];
        let mut files = Vec::new();
        while let Some(path) = pending.pop() {
            for entry in fs::read_dir(path).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    pending.push(path);
                } else {
                    files.push(path);
                }
            }
        }
        files
    }
}

#[cfg(test)]
mod dr_c_receipts {
    use super::*;
    #[test]
    #[ignore = "run mere/scripts/dr_c_receipts.py against the isolated receipt keeper"]
    fn dr_c_knot_identity_stays_pending() {
        let mode = std::env::var("DR_C_RECEIPT_MODE").expect("receipt mode");
        assert!(mode == "absent" || mode == "locked");
        if mode == "locked" {
            let mut client = BlockingCustodyClient::open_declared(
                AppId::new(KNOT_APP_ID),
                crate::declaration::app_declaration(),
            )
            .unwrap();
            let status = client.status().unwrap();
            assert_eq!(status.lock, dramatis::view::VaultLockView::Locked);
            assert!(status.persona_public_key.is_none());
            assert!(!client.roster().unwrap().entries.is_empty());
        }
        let temp = tempfile::tempdir().unwrap();
        let persona = PersonaId::new();
        let root = temp.path().join("must-stay-absent");
        let result = PersonalVaultKeys::from_djinn(persona, Some("dr-c-receipt"))
            .and_then(|keys| StartupUnlockedPersonalVault::open(&root, persona, keys, []));
        assert!(matches!(result, Err(ref error) if error.contains("pending")), "Knot must have no writer or sealing key");
        assert!(!root.exists(), "Knot must create no vault or operation store while pending");
        let result = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap()
            .block_on(PersonalVaultKeys::from_djinn_async(persona, None));
        assert!(matches!(result, Err(ref error) if error.contains("pending")), "async bins must also stay pending");
    }
}
