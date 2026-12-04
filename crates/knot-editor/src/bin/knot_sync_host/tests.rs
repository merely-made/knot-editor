use super::*;
use sporran::wallet_store::{
    KeyEpochId, PersonaChainRoot, PersonaWalletManifest, save_persona_wallet,
};

fn scratch(tag: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("knot-sync-host-args-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn seed_wallet(root: &std::path::Path, uuid: u128) -> personae::PersonaId {
    let persona = personae::PersonaId::from_uuid(uuid::Uuid::from_u128(uuid));
    save_persona_wallet(
        root,
        &PersonaWalletManifest::new(
            persona,
            PersonaChainRoot([7u8; 32]),
            KeyEpochId(uuid::Uuid::from_u128(0x9999)),
        ),
    )
    .unwrap();
    persona
}

fn args(parts: &[&str]) -> Vec<String> {
    parts.iter().map(|part| part.to_string()).collect()
}

#[test]
fn a_root_alone_resolves_its_sole_persona() {
    // The ordinary machine: nobody should have to hand-copy a UUID to
    // sync the only persona they have.
    let root = scratch("sole");
    let persona = seed_wallet(&root, 0x42);
    let parsed = parse_from(args(&[root.to_str().unwrap(), "--label", "study"])).unwrap();
    assert_eq!(parsed.persona, persona);
    assert_eq!(parsed.data_root, root);
    assert_eq!(parsed.label, "study", "flags still parse after resolution");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_lone_uuid_reads_as_a_persona_not_a_path() {
    let parsed = parse_from(args(&["00000000-0000-0000-0000-000000000042"])).unwrap();
    assert_eq!(
        parsed.persona,
        personae::PersonaId::from_uuid(uuid::Uuid::from_u128(0x42))
    );
}

#[test]
fn both_positionals_still_work_exactly_as_before() {
    let root = scratch("explicit");
    let parsed = parse_from(args(&[
        root.to_str().unwrap(),
        "00000000-0000-0000-0000-000000000011",
    ]))
    .unwrap();
    assert_eq!(parsed.data_root, root);
    assert_eq!(
        parsed.persona,
        personae::PersonaId::from_uuid(uuid::Uuid::from_u128(0x11))
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn zero_and_several_personas_are_told_not_guessed() {
    let empty = scratch("zero");
    let error = parse_from(args(&[empty.to_str().unwrap()])).unwrap_err();
    assert!(error.contains("no persona wallet exists"), "{error}");

    let crowded = scratch("several");
    let a = seed_wallet(&crowded, 0x21);
    let b = seed_wallet(&crowded, 0x22);
    let error = parse_from(args(&[crowded.to_str().unwrap()])).unwrap_err();
    assert!(error.contains(&a.as_uuid().to_string()), "{error}");
    assert!(
        error.contains(&b.as_uuid().to_string()),
        "names what exists so the fix is a copy, not a hunt: {error}"
    );
    let _ = std::fs::remove_dir_all(&empty);
    let _ = std::fs::remove_dir_all(&crowded);
}
