// Copyright 2026 Mark Alan Boykin
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
// SPDX-License-Identifier: MPL-2.0

//! Filesystem guarantees of opening an existing checkpoint store, independent
//! of the store's cryptographic checkpoint/history qualification. Fixtures
//! called sealed below are opaque bytes; these tests do not establish a
//! cipher's confidentiality.

#[allow(dead_code)]
#[path = "../../knot-sync/src/generic/existing_store.rs"]
mod existing_store;

use std::collections::BTreeMap;
use std::path::Path;

use existing_store::{OpenError, StoreEntries, StoreForm, StoreScope, open_existing};
use muniment::{Backend, RedbBackend};

const CHECKPOINT: &str = "knot-sync/checkpoint/space-a";
const KEYRING: &str = "knot-sync/commons-keyring/space-a";
const MARKER: &str = "knot-sync/sealed-storage/space-a";
const OPAQUE: &[u8] = b"\0\x01opaque-signed-header-and-encrypted-operation\xff";

fn scope() -> StoreScope {
    StoreScope {
        managed_prefixes: [
            "knot-sync/checkpoint/",
            "knot-sync/commons-keyring/",
            "knot-sync/sealed-storage/",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect(),
        managed_keys: [CHECKPOINT, KEYRING, MARKER]
            .into_iter()
            .map(str::to_owned)
            .collect(),
    }
}

fn failure(result: Result<RedbBackend, OpenError>) -> OpenError {
    match result {
        Err(error) => error,
        Ok(_) => panic!("opening unexpectedly succeeded"),
    }
}

fn create_source(path: &Path) -> StoreEntries {
    let entries = BTreeMap::from([
        (
            CHECKPOINT.to_owned(),
            b"{\"snapshot\":\"plaintext fixture\"}".to_vec(),
        ),
        (KEYRING.to_owned(), b"group secret fixture".to_vec()),
        ("op/signed-fixture".to_owned(), OPAQUE.to_vec()),
        ("log/retained-frontier".to_owned(), vec![0, 9, 8, 7, 0xff]),
    ]);
    pollster::block_on(async {
        let backend = RedbBackend::open(path).unwrap();
        for (key, value) in &entries {
            backend.put(key, value).await.unwrap();
        }
    });
    entries
}

fn read_source(path: &Path) -> StoreEntries {
    pollster::block_on(async {
        let backend = RedbBackend::open(path).unwrap();
        let mut entries = BTreeMap::new();
        for key in backend.list("").await.unwrap() {
            let value = backend.get(&key).await.unwrap().unwrap();
            entries.insert(key, value);
        }
        entries
    })
}

#[test]
fn a_current_store_keeps_its_backend_and_entries() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sync.redb");
    let original = create_source(&path);
    let opened = pollster::block_on(open_existing(&path, &scope(), |entries| async move {
        assert_eq!(entries, original);
        // This fixture isolates the filesystem half. Production authenticates
        // protected ciphertext and its marker before answering current.
        Ok(StoreForm::Current)
    }))
    .unwrap();
    assert!(RedbBackend::open(&path).is_err(), "the returned backend holds the lock");
    assert_eq!(
        pollster::block_on(opened.get("op/signed-fixture"))
            .unwrap()
            .unwrap(),
        OPAQUE
    );
}

#[test]
fn an_old_store_is_refused_by_name_and_left_as_it_is() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sync.redb");
    let original = create_source(&path);
    let error = failure(pollster::block_on(open_existing(
        &path,
        &scope(),
        |_| async { Ok(StoreForm::Old) },
    )));
    assert!(matches!(error, OpenError::OldForm(_)));
    assert!(
        error.to_string().starts_with(&format!(
            "{} is in an old form this build does not read",
            path.display()
        )),
        "{error}"
    );
    assert_eq!(read_source(&path), original);
}

#[test]
fn absent_source_is_not_created() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("missing.redb");
    let error = failure(pollster::block_on(open_existing(
        &path,
        &scope(),
        |_| async { panic!("the check must not run for an absent source") },
    )));
    assert!(matches!(error, OpenError::Io { .. }));
    assert!(!path.exists());
}

#[test]
fn existing_live_handle_or_clone_refuses_before_the_check() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sync.redb");
    let original = create_source(&path);
    let backend = RedbBackend::open(&path).unwrap();
    let clone = backend.clone();
    drop(backend);
    let error = failure(pollster::block_on(open_existing(
        &path,
        &scope(),
        |_| async { panic!("the check must not run with a live source clone") },
    )));
    assert!(matches!(error, OpenError::Store(_)));
    assert_eq!(
        pollster::block_on(clone.get(CHECKPOINT)).unwrap().unwrap(),
        original[CHECKPOINT]
    );
    drop(clone);
    assert_eq!(read_source(&path), original);
}

#[test]
fn unknown_protected_space_refuses_before_the_check() {
    for prefix in ["checkpoint", "commons-keyring", "sealed-storage"] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sync.redb");
        let mut original = create_source(&path);
        let unknown = format!("knot-sync/{prefix}/space-b");
        pollster::block_on(async {
            let backend = RedbBackend::open(&path).unwrap();
            backend.put(&unknown, b"other custody").await.unwrap();
        });
        original.insert(unknown, b"other custody".to_vec());
        let error = failure(pollster::block_on(open_existing(
            &path,
            &scope(),
            |_| async { panic!("the check must not run for an unknown protected space") },
        )));
        assert!(matches!(error, OpenError::Rejected(_)));
        assert_eq!(read_source(&path), original);
    }
}

#[test]
fn a_check_refusal_preserves_the_logical_store() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sync.redb");
    let original = create_source(&path);
    let error = failure(pollster::block_on(open_existing(
        &path,
        &scope(),
        |_| async { Err("signed history authentication refused".to_owned()) },
    )));
    assert!(matches!(error, OpenError::Preparation(_)));
    assert_eq!(read_source(&path), original);
}

#[cfg(unix)]
#[test]
fn source_symlink_and_hard_link_are_refused() {
    use std::fs;
    use std::os::unix::fs::symlink;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sync.redb");
    let original = create_source(&path);
    let alias = dir.path().join("alias.redb");
    symlink(&path, &alias).unwrap();
    let error = failure(pollster::block_on(open_existing(
        &alias,
        &scope(),
        |_| async { panic!("the check must not run through a symlink") },
    )));
    assert!(matches!(error, OpenError::Rejected(_)));
    fs::remove_file(&alias).unwrap();
    fs::hard_link(&path, &alias).unwrap();
    let error = failure(pollster::block_on(open_existing(
        &path,
        &scope(),
        |_| async { panic!("the check must not run for a multiply linked source") },
    )));
    assert!(matches!(error, OpenError::Rejected(_)));
    fs::remove_file(&alias).unwrap();
    assert_eq!(read_source(&path), original);
}
