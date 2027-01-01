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
