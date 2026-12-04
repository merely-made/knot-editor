// Copyright 2026 Mark Alan Boykin
// SPDX-License-Identifier: MPL-2.0

//! Real signed-history and redb receiving cases for local checkpoint custody.

#[allow(unused_imports)]
use knot_editor::{KnotFileStoreExt as _, KnotMemoryStoreExt as _};
use std::collections::BTreeMap;

use knot_editor::{
    KnotCorePredicateV1, KnotOfflineMemberRecovery, KnotPredicateRefV1, KnotProjectionCheckpoint,
    KnotRelationEndpointV1, KnotRelationPositionV1, KnotSyncCipher,
    KnotSyncEvent, KnotSyncFileStore, KnotVault, VaultDocument,
    capture_endpoint_context,
};
use muniment::{Backend, RedbBackend};
use p2panda_core::SigningKey;
use proofs::Digest;
use serde_json::Value;
use stickleback::DataKeyring;

const SPACE: [u8; 32] = [0xd1; 32];
const VAULT_KEY: [u8; 32] = [0xd2; 32];
const SEED: [u8; 32] = [0xd3; 32];
const TITLE: &str = "private checkpoint title 9ef8aa65";
const BODY: &str = "private checkpoint body 0bcd1b9f";
const EVIDENCE: &str = "private checkpoint evidence 24a56e7c";
const QUALIFICATION: &str = "private checkpoint qualification d46f1208";
const OBSOLETE: &str = "obsolete deleted checkpoint residue 5d8756d1";

fn writer() -> [u8; 32] {
    *SigningKey::from_bytes(&SEED).verifying_key().as_bytes()
}

fn key(namespace: &str) -> String {
    let hex = SPACE
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    format!("knot-sync/{namespace}/{hex}")
}

fn document(id: &str) -> VaultDocument {
    VaultDocument {
        id: id.into(),
        title: TITLE.into(),
        body: BODY.as_bytes().to_vec(),
        media_type: "text/vnd.knot".into(),
    }
}

fn endpoint(head: [u8; 32]) -> KnotRelationEndpointV1 {
    let (prefix, suffix) = capture_endpoint_context(BODY, 0, BODY.len());
    KnotRelationEndpointV1 {
        document_id: "private-note".into(),
        document_head: head,
        quote: BODY.into(),
        position: Some(KnotRelationPositionV1 {
            start: 0,
            end: BODY.len() as u64,
        }),
        prefix,
        suffix,
    }
}

async fn author_fixture(store: &KnotSyncFileStore, cipher: KnotSyncCipher<'_>) -> [u8; 32] {
    let put = store
        .author_with_cipher(&SEED, cipher, &KnotSyncEvent::Put(document("private-note")))
        .await
        .unwrap();
    let capture = endpoint(*put.hash.as_bytes());
    let assertion = store
        .author_with_cipher(
            &SEED,
            cipher,
            &KnotSyncEvent::AssertRelation {
                predicate: KnotPredicateRefV1::Core(KnotCorePredicateV1::Supports),
                subject: capture.clone(),
                object: capture,
                evidence: Some(EVIDENCE.into()),
                qualification: Some(QUALIFICATION.into()),
            },
        )
        .await
        .unwrap();
    *assertion.hash.as_bytes()
}

fn checkpoint_id(checkpoint: &KnotProjectionCheckpoint) -> [u8; 32] {
    *blake3::hash(&serde_json::to_vec(checkpoint).unwrap()).as_bytes()
}

fn keyring_value(keys: &DataKeyring) -> Value {
    let mut value = serde_json::to_value(keys).unwrap();
    // The engine serializes its secret HashMap as a sequence. Its order can
    // change on reopen, so compare all actual values after ordering that set.
    value["secrets"]
        .as_array_mut()
        .unwrap()
        .sort_by_cached_key(Value::to_string);
    value
}

fn keyring_secrets(keys: &DataKeyring) -> Vec<Vec<u8>> {
    keyring_value(keys)["secrets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|secret| {
            secret[0]
                .as_array()
                .unwrap()
                .iter()
                .map(|byte| u8::try_from(byte.as_u64().unwrap()).unwrap())
                .collect()
        })
        .collect()
}

fn assert_keys_private(bytes: &[u8], secrets: &[Vec<u8>]) {
    for secret in secrets {
        assert_eq!(secret.len(), 32);
        assert!(!contains(bytes, secret), "unsealed group epoch secret");
        assert!(
            !contains(bytes, &serde_json::to_vec(secret).unwrap()),
            "unsealed JSON group epoch secret"
        );
    }
}

fn contains(bytes: &[u8], needle: &[u8]) -> bool {
    bytes.windows(needle.len()).any(|window| window == needle)
}

fn assert_private(bytes: &[u8]) {
    for secret in [TITLE, BODY, EVIDENCE, QUALIFICATION, OBSOLETE] {
        assert!(
            !contains(bytes, secret.as_bytes()),
            "cleartext field: {secret}"
        );
    }
    // VaultDocument.body serializes as a JSON byte array. Searching only UTF-8
    // would miss a plaintext checkpoint even when its entire body leaked.
    assert!(
        !contains(bytes, &serde_json::to_vec(BODY.as_bytes()).unwrap()),
        "cleartext JSON body byte array"
    );
}

async fn raw_checkpoint(store: &KnotSyncFileStore) -> Vec<u8> {
    store
        .sync_store()
        .backend()
        .get(&key("checkpoint"))
        .await
        .unwrap()
        .unwrap()
}

async fn logical(backend: &RedbBackend) -> BTreeMap<String, Vec<u8>> {
    let mut entries = BTreeMap::new();
    for key in backend.list("").await.unwrap() {
        entries.insert(key.clone(), backend.get(&key).await.unwrap().unwrap());
    }
    entries
}

async fn legacy_checkpoint(store: &KnotSyncFileStore, checkpoint: &KnotProjectionCheckpoint) {
    let raw = store.sync_store();
    raw.backend()
        .put(&key("checkpoint"), &serde_json::to_vec(checkpoint).unwrap())
        .await
        .unwrap();
    raw.backend().delete(&key("sealed-storage")).await.unwrap();
}

#[tokio::test]
async fn personal_sealing_preserves_domain_and_tail_identity_and_refuses_wrong_keys() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("sync.redb");
    let vault = KnotVault::open(root.path().join("vault"), VAULT_KEY).unwrap();
    let store = KnotSyncFileStore::open(&path, SPACE, [writer()]).unwrap();
    let assertion = author_fixture(&store, KnotSyncCipher::Personal(&vault)).await;
    let checkpoint = store.save_checkpoint(&vault).await.unwrap();
    assert_eq!(checkpoint.version, 1);
    assert_eq!(
        checkpoint.snapshot.as_ref().unwrap().relations[0].id,
        assertion
    );
    let first = raw_checkpoint(&store).await;
    assert_private(&first);
    assert_eq!(
        store.load_checkpoint(&vault).await.unwrap(),
        Some(checkpoint.clone())
    );
    let tail = store.tail_receipt(&vault).await.unwrap();
    assert_eq!(tail.checkpoint, checkpoint_id(&checkpoint));
    assert!(tail.operations.is_empty());

    assert_eq!(store.save_checkpoint(&vault).await.unwrap(), checkpoint);
    let second = raw_checkpoint(&store).await;
    assert_ne!(first, second, "fresh storage nonce on reseal");
    assert_eq!(store.tail_receipt(&vault).await.unwrap(), tail);

    let wrong = KnotVault::open(root.path().join("wrong"), [0xd4; 32]).unwrap();
    assert!(store.load_checkpoint(&wrong).await.is_err());
    assert!(store.tail_receipt(&wrong).await.is_err());
    assert!(store.save_checkpoint(&wrong).await.is_err());
    assert!(
        store
            .save_checkpoint_with_cipher(KnotSyncCipher::Personal(&wrong), &vault)
            .await
            .is_err(),
        "correct local custody must not bless history decrypted with the wrong event key"
    );
    let mut foreign_profile = DataKeyring::new();
    foreign_profile.rotate_random().unwrap();
    assert!(
        store
            .save_checkpoint_with_cipher(KnotSyncCipher::CommonsData(&foreign_profile), &vault)
            .await
            .is_err()
    );
    assert_eq!(
        raw_checkpoint(&store).await,
        second,
        "wrong event key must not replace good state"
    );
    let mut locked = KnotVault::open(root.path().join("vault"), VAULT_KEY).unwrap();
    locked.lock();
    assert!(store.load_checkpoint(&locked).await.is_err());
    assert!(store.save_checkpoint(&locked).await.is_err());
    assert_eq!(raw_checkpoint(&store).await, second);
    drop(store);
    assert_private(&std::fs::read(&path).unwrap());

    let reopened = KnotSyncFileStore::open(&path, SPACE, [writer()]).unwrap();
    assert_eq!(
        reopened.load_checkpoint(&vault).await.unwrap(),
        Some(checkpoint)
    );
    assert_eq!(
        reopened.projection(&vault).await.unwrap().relations[0].id,
        assertion
    );
}

#[tokio::test]
async fn local_envelope_rejects_tampered_context_version_kind_and_ciphertext() {
    let root = tempfile::tempdir().unwrap();
    let vault = KnotVault::open(root.path().join("vault"), VAULT_KEY).unwrap();
    let store = KnotSyncFileStore::open(root.path().join("sync.redb"), SPACE, [writer()]).unwrap();
    author_fixture(&store, KnotSyncCipher::Personal(&vault)).await;
    let expected = store.save_checkpoint(&vault).await.unwrap();
    let original = raw_checkpoint(&store).await;
    let envelope: Value = serde_json::from_slice(&original).unwrap();
    for field in [
        "format",
        "version",
        "space_id",
        "profile",
        "kind",
        "ciphertext",
    ] {
        let mut tampered = envelope.clone();
        match field {
            "format" => tampered[field] = Value::from("foreign.local.storage"),
            "version" => tampered[field] = Value::from(999),
            "space_id" => tampered[field][0] = Value::from(0),
            "profile" => tampered[field] = Value::from("CommonsDataV1"),
            "kind" => tampered[field] = Value::from("CommunalKeyring"),
            "ciphertext" => {
                let first = tampered[field][0].as_u64().unwrap();
                tampered[field][0] = Value::from(first ^ 1);
            },
            _ => unreachable!(),
        }
        let backend = store.sync_store();
        backend
            .backend()
            .put(&key("checkpoint"), &serde_json::to_vec(&tampered).unwrap())
            .await
            .unwrap();
        assert!(
            store.load_checkpoint(&vault).await.is_err(),
            "tampered {field}"
        );
        assert!(
            store.tail_receipt(&vault).await.is_err(),
            "tail accepted tampered {field}"
        );
        backend
            .backend()
            .put(&key("checkpoint"), &original)
            .await
            .unwrap();
    }
    assert_eq!(store.load_checkpoint(&vault).await.unwrap(), Some(expected));
}

#[tokio::test]
async fn a_store_from_before_sealed_custody_is_refused_by_name_and_left_as_it_is() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("commons.redb");
    let vault = KnotVault::open(root.path().join("vault"), VAULT_KEY).unwrap();
    let mut keys = DataKeyring::new();
    keys.rotate_random().unwrap();
    let store = KnotSyncFileStore::open_commons(&path, SPACE, [writer()]).unwrap();
    author_fixture(&store, KnotSyncCipher::CommonsData(&keys)).await;
    let checkpoint = store.save_communal_checkpoint(&keys, &vault).await.unwrap();
    legacy_checkpoint(&store, &checkpoint).await;
    store
        .sync_store()
        .backend()
        .put(&key("commons-keyring"), &keys.to_bytes().unwrap())
        .await
        .unwrap();
    let expected = logical(store.sync_store().backend()).await;
    drop(store);
    let error = KnotSyncFileStore::open_with_checkpoint_repair(
        &path,
        SPACE,
        [writer()],
        KnotSyncCipher::CommonsData(&keys),
        &vault,
    )
    .await
    .err()
    .expect("a store from before sealed custody must be refused");
    assert!(
        error.to_string().starts_with(&format!(
            "{} is in an old form this build does not read",
            path.display()
        )),
        "{error}"
    );
    let reopened = RedbBackend::open(&path).unwrap();
    assert_eq!(logical(&reopened).await, expected, "the store is left as it is");
}

#[path = "checkpoint_confidentiality/rotation.rs"]
mod rotation;
