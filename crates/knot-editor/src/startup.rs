// Copyright 2026 Mark Alan Boykin
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
// SPDX-License-Identifier: MPL-2.0

//! Startup-unlocked personal Knot authority.
//!
//! This is the production seam between djinn's custody route and Knot's
//! sealed, signed document store. Knot never opens a wallet or a vault
//! (dramatis repo plan, D5): djinn derives the persona vault's key from the
//! persona epoch and releases only that ([`PersonalVaultKeys`], D11), and
//! this device's writer and carrier come from custody under the label `knot`
//! (dramatis persona document D54, D88 to D90). With djinn absent or Locked,
//! or custody refusing the device keys, the persona is pending; Knot holds no
//! fallback key and writes nothing (D12, D90).

use crate::KnotFileStoreExt as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ostiary::app_admission::AppId;
use castellan_client::custody::{EpochKeyRequest, ReleasedEpochKey};
use castellan_client::custody_client::{
    BlockingCustodyClient, CustodyClient, CustodyClientError,
};
use personae::PersonaId;
use zeroize::Zeroizing;

use crate::listed::KnotDevice;

use crate::{
    KnotCheckpointRepairReceipt, KnotEndpoint, KnotResidentSource, KnotSyncCipher, KnotSyncEvent,
    KnotSyncFileStore, KnotVault, KnotWriteGrant, VaultDocument,
};
#[cfg(feature = "peers")]
use crate::KnotPublishSource;

/// The epoch derivation of a persona's Knot vault key. djinn's release
/// policy names it.
pub const VAULT_KEY_CONTEXT: &str = "mere.knot.persona-vault.root.v1";
/// The application Knot calls djinn as.
pub const KNOT_APP_ID: &str = "knot-editor";
const SPACE_ID_CONTEXT: &str = "mere.knot.persona-vault.space.v1";
const KNOT_VAULT_DIR: &str = "vault";
const KNOT_SYNC_FILE: &str = "knot/sync.redb";

/// The keys one persona's Knot vault runs on: the vault key djinn released,
/// the same on every device of the persona, and this device's Knot writer
/// and carrier from custody.
pub struct PersonalVaultKeys {
    vault_key: Zeroizing<[u8; 32]>,
    device: KnotDevice,
}

impl PersonalVaultKeys {
    /// What Knot asks djinn to derive: the vault key alone. The writer seed
    /// is no longer asked for (D90).
    pub fn requests() -> Vec<EpochKeyRequest> {
        vec![EpochKeyRequest::secret(VAULT_KEY_CONTEXT, false)]
    }

    /// The vault key out of a release answering [`Self::requests`], beside
    /// this device's Knot keys.
    pub fn from_released(keys: &[ReleasedEpochKey], device: KnotDevice) -> Result<Self, String> {
        let request = &Self::requests()[0];
        let vault = keys
            .iter()
            .find(|key| key.request == *request)
            .map(|key| key.key)
            .ok_or_else(|| format!("djinn's release lacks {}", request.context))?;
        Ok(Self {
            vault_key: Zeroizing::new(vault),
            device,
        })
    }

    /// Ask djinn for `persona`'s keys, blocking. `device_label` lets djinn
    /// mint this device's identity if it has none; absent, a device with no
    /// identity is refused. Never call this from inside a tokio runtime.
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
        Self::from_released(&keys, device)
    }

    /// [`Self::from_djinn`], from async code.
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
        let device = tokio::task::spawn_blocking(move || KnotDevice::from_djinn(persona, label))
            .await
            .map_err(|error| format!("custody's device keys were not answered: {error}"))??;
        Self::from_released(&keys, device)
    }

    /// This device's writer key: what the other devices admit before its
    /// operations will fold. Asking for it opens no Knot store, so pairing
    /// tools run beside a resident.
    pub fn writer(&self) -> [u8; 32] {
        self.device.author()
    }

    /// This device's Knot keys and documents.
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

/// A custody failure as Knot reports it: pending when djinn is absent or
/// Locked (D12), a failure otherwise.
pub(crate) fn custody_error(error: CustodyClientError) -> String {
    match error.is_pending() {
        true => format!("the Knot persona is pending until djinn is running and unlocked: {error}"),
        false => format!("djinn did not release the Knot persona's keys: {error}"),
    }
}

/// Unlocked authority held only long enough to seed or launch one endpoint.
pub struct StartupUnlockedPersonalVault {
    vault: KnotVault,
    store: KnotSyncFileStore,
    device: KnotDevice,
    checkpoint_repair: KnotCheckpointRepairReceipt,
}

impl StartupUnlockedPersonalVault {
    /// Attach an explicitly named existing personal mere without creating an
    /// identity/store, migrating documents, or starting network replication.
    /// After custody releases the vault key, repair existing checkpoint storage
    /// from authenticated history before exposing the operation store. The
    /// receipt reports replacement of the derived checkpoint and its frontier.
    /// The store is checked before djinn is asked, so a missing mere costs no
    /// release. Another resident owning the operation store is an error,
    /// never a second owner.
    pub fn open_existing(
        data_root: impl AsRef<Path>,
        persona: PersonaId,
        keys: impl FnOnce() -> Result<PersonalVaultKeys, String>,
    ) -> Result<Self, String> {
        let data_root = data_root.as_ref();
        let vault_root = persona_vault_root(data_root, persona);
        let store_path = vault_root.join(KNOT_SYNC_FILE);
        if !store_path.is_file() {
            return Err("the selected persona has no existing Knot mere operation store".into());
        }
        let keys = keys()?;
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
        let vault = KnotVault::open(&vault_root, *keys.vault_key)?;
        let (store, checkpoint_repair) =
            pollster::block_on(KnotSyncFileStore::open_with_checkpoint_repair(
                &store_path,
                space_id,
                writers,
                KnotSyncCipher::Personal(&vault),
                &vault,
            ))
            .map_err(|error| {
                format!("could not attach Knot mere; another resident may own it: {error}")
            })?;
        let projection = pollster::block_on(store.projection(&vault))
            .map_err(|error| format!("could not inspect existing Knot history: {error}"))?;
        if vault
            .documents()
            .any(|document| !projection.documents.contains(document))
        {
            return Err("existing vault material differs from recorded history; reconcile it through its owner before attaching composition retention".into());
        }
        Ok(Self {
            vault,
            store,
            device: keys.device,
            checkpoint_repair,
        })
    }

    /// Open this persona's sealed vault plus signed operation store with the
    /// keys djinn released.
    ///
    /// The vault key and space are the same on every device of the persona,
    /// so each can decrypt the same space; the writer is this device's own
    /// author key under `knot`, so each device is its own author in a
    /// per-author log (D54).
    ///
    /// `admitted` carries the other devices' writer keys, which is how a
    /// second device's operations pass admission.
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
        let vault = KnotVault::open(&vault_root, *keys.vault_key)?;
        let space_id = blake3::derive_key(SPACE_ID_CONTEXT, persona.as_uuid().as_bytes());
        let writers = keys.writers(admitted);
        let (store, checkpoint_repair) = pollster::block_on(
            KnotSyncFileStore::open_with_checkpoint_repair(
                vault_root.join(KNOT_SYNC_FILE),
                space_id,
                writers,
                KnotSyncCipher::Personal(&vault),
                &vault,
            ),
        )
        .map_err(|error| {
            format!(
                "could not open Knot persona sync store; another resident may already own this persona: {error}"
            )
        })?;

        let authority = Self {
            vault,
            store,
            device: keys.device,
            checkpoint_repair,
        };
        authority.refuse_unsynced_vault()?;
        Ok(authority)
    }

    /// Author one seed/import document through the same signed event path Save
    /// uses. This is an endpoint-owned setup seam, not a cleartext file write.
    pub fn author_document(&self, document: VaultDocument) -> Result<(), String> {
        pollster::block_on(self.store.author(
            self.device.writer(),
            &self.vault,
            &KnotSyncEvent::Put(document),
        ))
        .map(|_| ())
        .map_err(|error| format!("could not author Knot persona document: {error}"))
    }

    /// This device's writer key: what the other devices must admit before
    /// its operations will fold.
    pub fn writer(&self) -> [u8; 32] {
        self.device.author()
    }

    /// This device's Knot keys and documents, for binding a transport.
    pub fn device(&self) -> &KnotDevice {
        &self.device
    }

    /// The signed operation store, for binding a transport to it.
    pub fn store(&self) -> &KnotSyncFileStore {
        &self.store
    }

    /// The storage repair completed before this authority exposed its store.
    /// Checkpoint replacement does not re-author signed operations or grant
    /// permission to prune retained history.
    pub fn checkpoint_repair(&self) -> &KnotCheckpointRepairReceipt {
        &self.checkpoint_repair
    }

    /// Read the authenticated personal projection while this startup authority
    /// still holds the matching vault. This is read-only and does not expose a
    /// second mutation or synchronization handle to the desktop.
    pub fn relation_projection(&self) -> Result<crate::KnotDocumentProjection, String> {
        pollster::block_on(self.store.projection(&self.vault))
            .map_err(|error| format!("could not read Knot relation projection: {error}"))
    }

    /// Consume the recovered authority into a writable Graphshell endpoint.
    pub fn into_endpoint(self, grant: KnotWriteGrant) -> Result<KnotEndpoint, String> {
        Ok(self.into_resident_source()?.session(Some(grant)))
    }

    /// Consume the startup unlock into one cloneable resident source.
    pub fn into_resident_source(self) -> Result<KnotResidentSource, String> {
        Ok(self.into_resident_source_and_device()?.0)
    }

    /// [`Self::into_resident_source`], keeping this device's keys for a
    /// transport.
    pub fn into_resident_source_and_device(
        self,
    ) -> Result<(KnotResidentSource, KnotDevice), String> {
        let source =
            KnotResidentSource::from_synced_vault(self.vault, self.store, self.device.writer())?;
        Ok((source, self.device))
    }

    /// Split one startup unlock between the mutable Graphshell editor endpoint
    /// and the independently retained read-only publishing host. Both handles
    /// retain the same synced source key, but only the endpoint receives the
    /// mutable vault handle and write grant.
    #[cfg(feature = "peers")]
    pub fn into_endpoint_and_publish_source(
        self,
        grant: KnotWriteGrant,
    ) -> Result<(KnotEndpoint, KnotPublishSource), String> {
        let (source, publish) = self.into_resident_source_and_publish_source()?;
        Ok((source.session(Some(grant)), publish))
    }

    /// Split one startup unlock between a cloneable authoring source and the
    /// independently retained read-only publishing source.
    #[cfg(feature = "peers")]
    pub fn into_resident_source_and_publish_source(
        self,
    ) -> Result<(KnotResidentSource, KnotPublishSource), String> {
        let publish_vault = Arc::new(self.vault.fork_read_handle()?);
        let publish_store = self.store.clone();
        // The publishing host is reached at this device's carrier key.
        let publish_identity = self.device.carrier().keypair().clone();
        let source =
            KnotResidentSource::from_synced_vault(self.vault, self.store, self.device.writer())?;
        Ok((
            source,
            KnotPublishSource::from_unlocked(publish_identity, publish_store, publish_vault),
        ))
    }

    /// Documents in the vault with no signed history behind them are the form
    /// written before the vault synced. They are refused, not authored again.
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

pub fn persona_vault_root(data_root: &Path, persona: PersonaId) -> PathBuf {
    data_root
        .join(pandect::PERSONAS_DIR)
        .join(persona.as_uuid().to_string())
        .join(KNOT_VAULT_DIR)
}

/// A release built the way djinn derives one, for tests that have no djinn:
/// the vault key from `epoch`, and a device whose writer and carrier come
/// from `device` alone.
#[cfg(test)]
pub(crate) fn fixture_keys(epoch: u8, device: u8) -> PersonalVaultKeys {
    let keys = PersonalVaultKeys::requests()
        .into_iter()
        .map(|request| {
            let key = blake3::derive_key(&request.context, &[epoch; 32]);
            ReleasedEpochKey { request, key }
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
                media_type: "text/vnd.knot".into(),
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
                media_type: "text/vnd.knot".into(),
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
