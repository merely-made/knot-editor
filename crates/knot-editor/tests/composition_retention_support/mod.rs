//! Shared helpers for the composition retention tests.

use knot_capture::KnotPersonaDisplayV1;
use knot_editor::KnotFileStoreExt as _;
use knot_editor::{
    CompositionGrant, KnotResidentCompositionPort, KnotResidentSource, KnotSyncCipher,
    KnotSyncFileStore, KnotVault,
};
use personae::{IdentityProvider, InMemoryProvider};

pub fn persona() -> KnotPersonaDisplayV1 {
    KnotPersonaDisplayV1 {
        stable_id: "persona:test".into(),
        label: "Test".into(),
    }
}
pub fn adapter(resident: &KnotResidentSource) -> KnotResidentCompositionPort {
    KnotResidentCompositionPort::new(
        persona(),
        resident
            .composition_retention(CompositionGrant::new(8192, 20))
            .unwrap(),
    )
    .unwrap()
}
/// A store created the way the resident creates one, so it carries the sealed
/// marker and reopens as current rather than as an old form.
pub fn created(path: &std::path::Path, vault: &KnotVault, writer: [u8; 32]) -> KnotSyncFileStore {
    pollster::block_on(KnotSyncFileStore::open_with_checkpoint_repair(
        path,
        [53; 32],
        [writer],
        KnotSyncCipher::Personal(vault),
        vault,
    ))
    .unwrap()
    .0
}

pub fn identity() -> ([u8; 32], [u8; 32]) {
    let identity = InMemoryProvider::from_seed([51; 32]);
    (
        identity.master_keypair().to_seed(),
        identity.master_public_key().to_bytes(),
    )
}
