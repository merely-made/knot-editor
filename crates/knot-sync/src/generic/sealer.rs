pub trait SyncSealer: Sync {
    fn is_locked(&self) -> bool;

    fn seal_sync_payload(&self, aad: &[u8], plaintext: &[u8]) -> Result<Vec<u8>, String>;

    fn unseal_sync_payload(&self, aad: &[u8], ciphertext: &[u8]) -> Result<Vec<u8>, String>;

    fn seal_local_storage(&self, aad: &[u8], plaintext: &[u8]) -> Result<Vec<u8>, String>;

    fn unseal_local_storage(&self, aad: &[u8], ciphertext: &[u8]) -> Result<Vec<u8>, String>;
}

impl<T: SyncSealer + Send + ?Sized> SyncSealer for std::sync::Arc<T> {
    fn is_locked(&self) -> bool {
        (**self).is_locked()
    }

    fn seal_sync_payload(&self, aad: &[u8], plaintext: &[u8]) -> Result<Vec<u8>, String> {
        (**self).seal_sync_payload(aad, plaintext)
    }

    fn unseal_sync_payload(&self, aad: &[u8], ciphertext: &[u8]) -> Result<Vec<u8>, String> {
        (**self).unseal_sync_payload(aad, ciphertext)
    }

    fn seal_local_storage(&self, aad: &[u8], plaintext: &[u8]) -> Result<Vec<u8>, String> {
        (**self).seal_local_storage(aad, plaintext)
    }

    fn unseal_local_storage(&self, aad: &[u8], ciphertext: &[u8]) -> Result<Vec<u8>, String> {
        (**self).unseal_local_storage(aad, ciphertext)
    }
}
