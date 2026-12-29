use std::fs;

use tempfile::tempdir;

use super::*;

fn note() -> VaultDocument {
    VaultDocument {
        id: "field-note".into(),
        title: "Field note".into(),
        body: b"private field observation".to_vec(),
        media_type: "text/djot".into(),
    }
}

#[test]
fn a_late_machine_requests_only_the_generation_on_the_record_or_edit() {
    use std::sync::{Arc, Mutex};
    use generations::Selection;
    let temp = tempdir().unwrap();
    let old = uuid::Uuid::from_bytes([1; 16]);
    let current = uuid::Uuid::from_bytes([3; 16]);
    let mut first = KnotVault::open_released(temp.path(), old, [1; 32], None).unwrap();
    first.put(note()).unwrap();
    let edit = first.seal_sync_payload(b"place", b"before").unwrap();
    let local = first.seal_local_storage(b"index", b"checkpoint").unwrap();
    drop(first);
    let requests = Arc::new(Mutex::new(Vec::new()));
    let observed = Arc::clone(&requests);
    let release: Release = Arc::new(move |generation| {
        observed.lock().unwrap().push(generation.clone());
        match generation {
            Selection::Exact(id) if id == old => Ok((old, Zeroizing::new([1; 32]))),
            Selection::Current => Ok((current, Zeroizing::new([3; 32]))),
            _ => Err("not kept".into()),
        }
    });
    assert!(KnotVault::open_released(temp.path(), current, [3; 32], None).is_err());
    let mut late = KnotVault::open_released(temp.path(), current, [3; 32], Some(release)).unwrap();
    assert_eq!(late.body("field-note"), Some(note().body.as_slice()));
    assert_eq!(late.unseal_sync_payload(b"place", &edit).unwrap(), b"before");
    assert_eq!(late.unseal_local_storage(b"index", &local).unwrap(), b"checkpoint");
    assert_eq!(&*requests.lock().unwrap(), &vec![Selection::Exact(old); 3]);
    late.put(note()).unwrap();
    assert_eq!(SealedRecordStorage::record_epoch(temp.path(), INDEX_PATH).unwrap(), Some(current));
    let newer = late.seal_sync_payload(b"place", b"after").unwrap();
    assert_eq!(late.unseal_sync_payload(b"place", &newer).unwrap(), b"after");
    assert!(late.unseal_local_storage(b"place", &newer).is_err());
    assert!(late.unseal_sync_payload(b"other", &newer).is_err());
    let mut relabelled = newer.clone();
    let p = relabelled.windows(16).position(|bytes| bytes == current.as_bytes()).unwrap();
    relabelled[p..p+16].copy_from_slice(old.as_bytes());
    assert!(late.unseal_sync_payload(b"place", &relabelled).is_err());
    assert!(requests.lock().unwrap().iter().all(|r| !matches!(r, Selection::Unmarked(_))));
    late.lock();
    assert!(late.unlock([3; 32]).is_err());
    let count = requests.lock().unwrap().len();
    assert!(late.unseal_sync_payload(b"place", &edit).is_err());
    assert_eq!(count, requests.lock().unwrap().len());
}

#[test]
fn an_open_vault_uses_the_new_head_for_every_write_after_rotation() {
    use std::sync::Arc;
    let temp = tempdir().unwrap();
    let old = uuid::Uuid::new_v4();
    let new = uuid::Uuid::new_v4();
    let release: Release = Arc::new(move |_| Ok((new, Zeroizing::new([2; 32]))));
    let mut vault = KnotVault::open_released(temp.path(), old, [1; 32], Some(release)).unwrap();
    vault.put(note()).unwrap();
    let message = vault.seal_sync_payload(b"app", b"after").unwrap();
    let kept = KnotVault::open_released(temp.path(), new, [2; 32], None).unwrap();
    assert_eq!(kept.unseal_sync_payload(b"app", &message).unwrap(), b"after");
    assert!(KnotVault::open_released(temp.path(), old, [1; 32], None).is_err());
}

#[test]
fn unmarked_records_and_edits_request_a_match_without_rewriting_the_original() {
    use castellan_client::custody::{KeyMatch, UnmarkedKind};
    use generations::Selection;
    use std::sync::{Arc, Mutex};

    let temp = tempdir().unwrap();
    let old = uuid::Uuid::from_bytes([1; 16]);
    let current = uuid::Uuid::from_bytes([3; 16]);
    let mut before = KnotVault::open(temp.path(), [1; 32]).unwrap();
    before.put(note()).unwrap();
    let sync = before.seal_sync_payload(b"place", b"edit").unwrap();
    let local = before.seal_local_storage(b"index", b"checkpoint").unwrap();
    drop(before);
    let original = fs::read(temp.path().join(INDEX_PATH)).unwrap();
    assert!(KnotVault::open_released(temp.path(), current, [3; 32], None).is_err());
    let calls = Arc::new(Mutex::new(Vec::new()));
    let seen = calls.clone();
    let release: Release = Arc::new(move |selection| {
        let Selection::Unmarked(KeyMatch::Item { kind, binding, sealed }) = selection else {
            return Err("only a match was expected".into());
        };
        seen.lock().unwrap().push(kind);
        let key = [1; 32];
        let valid = match kind {
            UnmarkedKind::Record => SealedRecordStorage::authenticates_unmarked(
                &key, &binding, &sealed,
            ),
            _ => {
                let sync = blake3::derive_key(SYNC_KEY_CONTEXT, &key);
                let derived = if kind == UnmarkedKind::KnotLocal {
                    blake3::derive_key(LOCAL_STORAGE_KEY_CONTEXT, &sync)
                } else {
                    sync
                };
                unseal_bytes(&derived, &binding, &sealed).is_ok()
            }
        };
        valid.then_some((old, Zeroizing::new(key))).ok_or("refused".into())
    });
    let late = KnotVault::open_released(temp.path(), current, [3; 32], Some(release)).unwrap();
    assert_eq!(late.body("field-note"), Some(note().body.as_slice()));
    assert_eq!(late.unseal_sync_payload(b"place", &sync).unwrap(), b"edit");
    assert_eq!(late.unseal_local_storage(b"index", &local).unwrap(), b"checkpoint");
    assert_eq!(&*calls.lock().unwrap(), &[
        UnmarkedKind::Record, UnmarkedKind::KnotSync, UnmarkedKind::KnotLocal,
    ]);
    assert!(late.unseal_sync_payload(b"other", &sync).is_err());
    assert!(late.unseal_local_storage(b"place", &sync).is_err());
    assert_eq!(fs::read(temp.path().join(INDEX_PATH)).unwrap(), original);
}

#[test]
fn sealed_document_survives_reopen_without_plaintext_on_disk() {
    let temp = tempdir().unwrap();
    let key = [0x71; 32];
    let mut vault = KnotVault::open(temp.path(), key).unwrap();
    vault.put(note()).unwrap();
    drop(vault);

    let sealed = fs::read(temp.path().join(INDEX_PATH)).unwrap();
    assert!(
        !sealed
            .windows(b"private field observation".len())
            .any(|window| window == b"private field observation")
    );

    let vault = KnotVault::open(temp.path(), key).unwrap();
    assert_eq!(
        vault.body("field-note"),
        Some(&b"private field observation"[..])
    );
}

#[test]
fn lock_drops_documents_and_wrong_key_cannot_unlock() {
    let temp = tempdir().unwrap();
    let key = [0x72; 32];
    let mut vault = KnotVault::open(temp.path(), key).unwrap();
    vault.put(note()).unwrap();
    vault.lock();
    assert!(vault.is_locked());
    assert!(vault.documents().next().is_none());
    assert!(vault.body("field-note").is_none());
    assert!(vault.unlock([0x73; 32]).is_err());
    assert!(vault.unlock(key).is_ok());
    assert_eq!(
        vault.body("field-note"),
        Some(&b"private field observation"[..])
    );
}

#[test]
fn removing_a_projected_document_collects_its_derived_cache() {
    let temp = tempdir().unwrap();
    let mut vault = KnotVault::open(temp.path(), [0x74; 32]).unwrap();
    vault.put(note()).unwrap();
    vault
        .store_derived_cache("field-note", &"cached result".to_string())
        .unwrap();
    let public_id_hash = blake3::hash(b"field-note").to_hex();
    assert!(
        !temp
            .path()
            .join(format!("knot/derived-cache/{public_id_hash}.json"))
            .exists(),
        "cache paths must not expose a public dictionary hash of the document id"
    );
    assert_eq!(
        vault.load_derived_cache::<String>("field-note").unwrap(),
        Some("cached result".into())
    );

    assert!(vault.replace_projection(Vec::new()).unwrap());
    assert_eq!(
        vault.load_derived_cache::<String>("field-note").unwrap(),
        None
    );
}

#[test]
fn search_index_identity_round_trips_and_an_unidentified_record_still_loads() {
    use esp::embed::SimilarityMetric;

    use crate::embedding::{KNOT_INDEX_IDENTITY_VERSION, KnotEmbeddingProvider};

    let temp = tempdir().unwrap();
    let key = [0x75; 32];
    let vault = KnotVault::open(temp.path(), key).unwrap();
    let mut index: VectorIndex<String> = VectorIndex::new(4, SimilarityMetric::Cosine);
    index
        .insert("field-note".into(), vec![1.0, 0.0, 0.0, 0.0])
        .unwrap();

    vault.store_search_index_unidentified(&index).unwrap();
    let legacy = vault.load_search_index().unwrap().unwrap();
    assert!(legacy.identity.is_none());
    assert_eq!(legacy.index.dimensions(), 4);
    assert_eq!(legacy.index.metric(), SimilarityMetric::Cosine);
    assert_eq!(legacy.index.len(), 1);

    let identity = KnotIndexIdentity {
        version: KNOT_INDEX_IDENTITY_VERSION,
        provider: KnotEmbeddingProvider::BertWgpu,
        model: "bge-micro-v2".into(),
        weights_digest: Some("9".repeat(64)),
        dimensions: 4,
        metric: SimilarityMetric::Cosine,
    };
    vault.store_search_index(&identity, &index).unwrap();
    drop(vault);

    let sealed_bytes = fs::read(temp.path().join(SEARCH_INDEX_PATH)).unwrap();
    for plaintext in [b"bge-micro-v2".as_slice(), b"bert-wgpu".as_slice()] {
        assert!(
            !sealed_bytes
                .windows(plaintext.len())
                .any(|window| window == plaintext),
            "identity is sealed with the index"
        );
    }

    let vault = KnotVault::open(temp.path(), key).unwrap();
    let sealed = vault.load_search_index().unwrap().unwrap();
    assert_eq!(
        sealed.identity.as_ref().map(|found| found.model.as_str()),
        Some("bge-micro-v2"),
        "the label is sealed too, though is_same_model does not compare it"
    );
    assert_eq!(sealed.identity, Some(identity));
    assert_eq!(
        sealed.index.get(&"field-note".to_string()),
        Some(&vec![1.0, 0.0, 0.0, 0.0])
    );
}
