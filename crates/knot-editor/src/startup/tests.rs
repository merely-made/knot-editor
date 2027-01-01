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
