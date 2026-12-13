// Copyright 2026 Mark Alan Boykin
// SPDX-License-Identifier: MPL-2.0

use std::io;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct FileProof {
    volume: u64,
    index: u64,
    birth: u128,
}

/// A file index can be recycled. A persisted witness requires its filesystem,
/// creation time, and an unambiguous link. A retained handle can also establish
/// a live move on a filesystem where creation time isn't available.
pub(super) fn observe(handle: &same_file::Handle) -> io::Result<(Option<FileProof>, bool)> {
    #[cfg(windows)]
    {
        let metadata = winapi_util::file::information(handle.as_file())?;
        let unique = metadata.number_of_links() == 1;
        let proof = metadata.creation_time().map(|birth| FileProof {
            volume: metadata.volume_serial_number(),
            index: metadata.file_index(),
            birth: u128::from(birth),
        });
        Ok((
            proof.filter(|proof| {
                unique && proof.index != 0 && proof.volume != 0 && proof.birth != 0
            }),
            unique,
        ))
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let metadata = handle.as_file().metadata()?;
        let unique = metadata.nlink() == 1;
        let proof = metadata
            .created()
            .ok()
            .and_then(|created| created.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|time| FileProof {
                volume: metadata.dev(),
                index: metadata.ino(),
                birth: time.as_nanos(),
            });
        Ok((
            proof.filter(|proof| unique && proof.index != 0 && proof.birth != 0),
            unique,
        ))
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = handle;
        Ok((None, false))
    }
}
