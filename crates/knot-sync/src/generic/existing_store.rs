// Copyright 2026 Mark Alan Boykin
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
// SPDX-License-Identifier: MPL-2.0

//! Opening an existing checkpoint store under an exclusive lock.
//!
//! The caller authenticates history and custody and says whether the store is
//! in the current form. A store in an older form (plaintext checkpoints and
//! keyrings, before sealed local custody) is refused by name and left as it is;
//! nothing here rewrites a store (Graphshell long-runs D88, C-K1).
//!
//! The containing directory must be host-owned and trusted. The storage
//! backend opens by pathname, so these alias and identity checks do not promise
//! protection against a hostile directory owner racing pathname resolution.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, Metadata};
use std::future::Future;
use std::io;
use std::path::Path;

use muniment::{Backend, RedbBackend, StoreError};

pub(crate) type StoreEntries = BTreeMap<String, Vec<u8>>;

/// A space's protected namespaces and the exact keys its custody owns.
pub(crate) struct StoreScope {
    pub managed_prefixes: Vec<String>,
    pub managed_keys: BTreeSet<String>,
}

/// What the caller found the store to be.
pub(crate) enum StoreForm {
    /// The caller authenticated the current format marker and protected values.
    Current,
    /// Written before sealed local custody.
    Old,
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum OpenError {
    #[error("checkpoint storage refused: {0}")]
    Rejected(String),
    #[error("checkpoint storage check failed: {0}")]
    Preparation(String),
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error("checkpoint storage failed during {step}: {source}")]
    Io {
        step: &'static str,
        #[source]
        source: io::Error,
    },
    #[error(
        "{0} is in an old form this build does not read (checkpoint storage before sealed local custody); it is left as it is"
    )]
    OldForm(String),
}

fn rejected(message: &str) -> OpenError {
    OpenError::Rejected(message.to_owned())
}

fn validate_scope(scope: &StoreScope) -> Result<(), OpenError> {
    if scope.managed_prefixes.is_empty()
        || scope.managed_prefixes.iter().any(String::is_empty)
        || scope.managed_keys.iter().any(|key| {
            !scope
                .managed_prefixes
                .iter()
                .any(|prefix| key.starts_with(prefix))
        })
    {
        return Err(rejected("invalid protected namespace scope"));
    }
    Ok(())
}

fn validate_known_keys(entries: &StoreEntries, scope: &StoreScope) -> Result<(), OpenError> {
    if entries.keys().any(|key| {
        scope
            .managed_prefixes
            .iter()
            .any(|prefix| key.starts_with(prefix))
            && !scope.managed_keys.contains(key)
    }) {
        return Err(rejected(
            "database contains a protected key outside this custody scope",
        ));
    }
    Ok(())
}

fn source_metadata(path: &Path) -> Result<Metadata, OpenError> {
    let metadata = fs::symlink_metadata(path).map_err(|source| OpenError::Io {
        step: "inspect source",
        source,
    })?;
    if !metadata.file_type().is_file() {
        return Err(rejected(
            "source must be an existing regular file, without a symbolic link",
        ));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if metadata.nlink() != 1 {
            return Err(rejected("source must have exactly one hard link"));
        }
    }
    Ok(metadata)
}

fn verify_source_identity(path: &Path, expected: &Metadata) -> Result<(), OpenError> {
    let actual = source_metadata(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if actual.dev() != expected.dev() || actual.ino() != expected.ino() {
            return Err(rejected("source identity changed during the check"));
        }
    }
    #[cfg(not(unix))]
    let _ = (actual, expected);
    Ok(())
}

async fn read_entries(backend: &RedbBackend) -> Result<StoreEntries, OpenError> {
    let mut entries = BTreeMap::new();
    for key in backend.list("").await? {
        let value = backend
            .get(&key)
            .await?
            .ok_or_else(|| rejected("a source key disappeared during the exclusive read"))?;
        if entries.insert(key, value).is_some() {
            return Err(rejected("source listing contained duplicate keys"));
        }
    }
    Ok(entries)
}

/// Open an EXISTING store and let custody say whether it is current. A new
/// store must be created by the host separately.
///
/// The check receives owned logical data, not a clone of the live backend. A
/// store the check finds old, or refuses, keeps its logical data; opening redb
/// can itself commit housekeeping, so raw byte identity is not promised.
pub(crate) async fn open_existing<F, Fut>(
    path: &Path,
    scope: &StoreScope,
    check: F,
) -> Result<RedbBackend, OpenError>
where
    F: FnOnce(StoreEntries) -> Fut,
    Fut: Future<Output = Result<StoreForm, String>>,
{
    validate_scope(scope)?;
    let source_identity = source_metadata(path)?;
    // A newly obtained redb lock refuses any already open source or clone.
    let source = RedbBackend::open(path)?;
    verify_source_identity(path, &source_identity)?;
    let entries = read_entries(&source).await?;
    validate_known_keys(&entries, scope)?;
    match check(entries).await.map_err(OpenError::Preparation)? {
        StoreForm::Current => {
            verify_source_identity(path, &source_identity)?;
            Ok(source)
        },
        StoreForm::Old => Err(OpenError::OldForm(path.display().to_string())),
    }
}
