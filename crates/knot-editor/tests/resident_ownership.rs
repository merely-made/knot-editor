use castellan_client::custody::ReleasedEpochKey;
use knot_editor::{KnotDevice, PersonalVaultKeys, StartupUnlockedPersonalVault};
use personae::PersonaId;
use tempfile::tempdir;

fn released(seed: u8) -> PersonalVaultKeys {
    let keys = PersonalVaultKeys::requests()
        .into_iter()
        .map(|request| ReleasedEpochKey { request, generation: uuid::Uuid::from_bytes([seed; 16]), key: [seed; 32] })
        .collect::<Vec<_>>();
    PersonalVaultKeys::from_released(&keys, KnotDevice::fixture([seed; 32])).unwrap()
}

#[test]
fn second_owner_is_refused_while_pairing_facts_remain_available() {
    let root = tempdir().unwrap();
    let persona = PersonaId::new();

    let owner = StartupUnlockedPersonalVault::open(root.path(), persona, released(7), []).unwrap();
    let duplicate = match StartupUnlockedPersonalVault::open(root.path(), persona, released(7), [])
    {
        Ok(_) => panic!("a second persona owner must be refused promptly"),
        Err(error) => error,
    };
    assert!(
        duplicate.contains("another resident may already own this persona"),
        "{duplicate}"
    );
    assert_eq!(
        released(7).writer(),
        owner.writer(),
        "pairing facts must not reopen the resident-owned Knot stores",
    );

    drop(owner);
    drop(StartupUnlockedPersonalVault::open(root.path(), persona, released(7), []).unwrap());
}
