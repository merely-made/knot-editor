use std::sync::atomic::{AtomicUsize, Ordering};

use async_trait::async_trait;
use personae::{IdentityProvider, InMemoryProvider};
use stickleback::check_kept_writes;

use super::*;
use crate::test_support::{KnotVault, TestFileStore, accept_recipes};

const SPACE: [u8; 32] = [0x41; 32];

#[derive(Default)]
struct Kept {
    inner: MemoryBackend,
    fail_after: Option<AtomicUsize>,
}

#[async_trait]
impl Backend for Kept {
    async fn get(&self, key: &str) -> Result<Option<Vec<u8>>, StoreError> {
        self.inner.get(key).await
    }
    async fn put(&self, key: &str, bytes: &[u8]) -> Result<(), StoreError> {
        self.apply(&[WriteOp::Put {
            key: key.into(),
            value: bytes.to_vec(),
        }])
        .await
    }
    async fn delete(&self, key: &str) -> Result<(), StoreError> {
        self.apply(&[WriteOp::Delete { key: key.into() }]).await
    }
    async fn list(&self, prefix: &str) -> Result<Vec<String>, StoreError> {
        self.inner.list(prefix).await
    }
    async fn scan(&self, start: &str, end: &str) -> Result<Vec<String>, StoreError> {
        self.inner.scan(start, end).await
    }
    async fn apply(&self, ops: &[WriteOp]) -> Result<(), StoreError> {
        if let Some(left) = &self.fail_after
            && left
                .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |left| {
                    left.checked_sub(1)
                })
                .is_err()
        {
            return Err(StoreError::Backend("the connection dropped".into()));
        }
        check_kept_writes(&self.inner, ops).await?;
        self.inner.apply(ops).await
    }
}

#[derive(Default)]
struct Turns(Arc<tokio::sync::Mutex<()>>);

#[async_trait]
impl SharedTurns for Turns {
    async fn enter(&self) -> Result<Box<dyn Send + Sync>, StoreError> {
        Ok(Box::new(self.0.clone().lock_owned().await))
    }
}

struct Device {
    seed: [u8; 32],
    writer: [u8; 32],
    vault: KnotVault,
}

fn device() -> Device {
    let identity = InMemoryProvider::from_seed([0x42; 32]);
    Device {
        seed: identity.master_keypair().to_seed(),
        writer: identity.master_public_key().to_bytes(),
        vault: KnotVault::from_key([0x43; 32]),
    }
}

async fn open(
    device: &Device,
    held: &KeptBackend,
    turns: &Arc<Turns>,
    earlier: Option<&Path>,
    create: bool,
) -> Result<KnotSyncFileStore, KnotSyncError> {
    KnotSyncFileStore::open_held_validated(
        held.clone(),
        turns.clone(),
        earlier,
        create,
        SPACE,
        [device.writer],
        KnotSyncCipher::Personal(&device.vault),
        &device.vault,
        accept_recipes(),
    )
    .await
    .map(|(store, _)| store)
}

async fn put(store: &KnotSyncFileStore, device: &Device, id: &str) {
    let document = VaultDocument {
        id: id.into(),
        title: id.into(),
        body: format!("# {id}\n").into_bytes(),
        media_type: "text/djot".into(),
    };
    store
        .author(&device.seed, &device.vault, &KnotSyncEvent::Put(document))
        .await
        .unwrap();
}

async fn ids(store: &KnotSyncFileStore, device: &Device) -> Vec<String> {
    let projection = store.projection(&device.vault).await.unwrap();
    projection
        .documents
        .iter()
        .map(|document| document.id.clone())
        .collect()
}

#[tokio::test]
async fn an_earlier_file_is_copied_whole_and_left_as_it_was() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("sync.redb");
    let device = device();
    let (file, _) = KnotSyncFileStore::open_with_checkpoint_repair_validated(
        &path,
        SPACE,
        [device.writer],
        KnotSyncCipher::Personal(&device.vault),
        &device.vault,
        accept_recipes(),
    )
    .await
    .unwrap();
    for id in ["one", "two", "three"] {
        put(&file, &device, id).await;
    }
    file.save_checkpoint(&device.vault).await.unwrap();
    let before = ids(&file, &device).await;
    drop(file);

    let turns = Arc::new(Turns::default());
    let broken: KeptBackend = Arc::new(Kept {
        inner: MemoryBackend::new(),
        fail_after: Some(AtomicUsize::new(2)),
    });
    assert!(
        open(&device, &broken, &turns, Some(&path), true)
            .await
            .is_err()
    );
    assert!(open(&device, &broken, &turns, None, true).await.is_err());

    let inner = MemoryBackend::new();
    for key in broken.list("").await.unwrap() {
        let value = broken.get(&key).await.unwrap().unwrap();
        inner.put(&key, &value).await.unwrap();
    }
    let held: KeptBackend = Arc::new(Kept {
        inner,
        fail_after: None,
    });
    let store = open(&device, &held, &turns, Some(&path), true)
        .await
        .unwrap();
    assert_eq!(ids(&store, &device).await, before);
    put(&store, &device, "four").await;
    store.save_checkpoint(&device.vault).await.unwrap();

    let again = open(&device, &held, &turns, Some(&path), false)
        .await
        .unwrap();
    assert_eq!(ids(&again, &device).await.len(), 4);
    let file = KnotSyncFileStore::open(&path, SPACE, [device.writer]).unwrap();
    assert_eq!(ids(&file, &device).await, before);
}

#[tokio::test]
async fn two_openers_share_one_history_and_take_turns() {
    let device = device();
    let turns = Arc::new(Turns::default());
    let held: KeptBackend = Arc::new(Kept::default());
    assert!(open(&device, &held, &turns, None, false).await.is_err());
    let one = open(&device, &held, &turns, None, true).await.unwrap();
    let two = open(&device, &held, &turns, None, false).await.unwrap();
    tokio::join!(
        async {
            for id in ["a", "b", "c"] {
                put(&one, &device, id).await;
            }
        },
        async {
            for id in ["x", "y", "z"] {
                put(&two, &device, id).await;
            }
        },
    );
    assert_eq!(ids(&one, &device).await, ["a", "b", "c", "x", "y", "z"]);
    assert_eq!(ids(&two, &device).await, ids(&one, &device).await);
    let turn = turns.enter().await.unwrap();
    let waiting = tokio::time::timeout(
        std::time::Duration::from_millis(100),
        put(&one, &device, "late"),
    );
    assert!(waiting.await.is_err());
    drop(turn);
    put(&one, &device, "late").await;
}
