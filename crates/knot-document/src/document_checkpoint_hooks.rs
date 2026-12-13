// Copyright 2026 Mark Alan Boykin
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
// SPDX-License-Identifier: MPL-2.0

use std::path::Path;

use crate::KnotDocumentCheckpointSourceV1;

/// The host admits capture and owns retention; this surface owns source bytes.
pub trait DocumentCheckpointHooks: Send + Sync {
    /// Read an already accepted override from the document owner.
    fn initial_draft_facets(&self, _path: &Path) -> Result<Option<Vec<u8>>, String> {
        Ok(None)
    }
    fn accepted_edit(&self, _path: &Path) -> Result<(), String> {
        Ok(())
    }
    /// Stage any owned facet publication and selected automatic history for
    /// this guarded Save. Facet publication does not depend on capture policy.
    fn prepare_save(
        &self,
        path: &Path,
        source: KnotDocumentCheckpointSourceV1,
    ) -> Result<String, String>;
    fn finish_save(&self, ticket: &str, written: bool) -> Result<String, String>;
    /// Acknowledge the exact submitted facets only when accepted durably.
    /// `None` means pending, `Some(false)` refused or unavailable.
    fn saved_draft_facets(&self, _ticket: &str) -> Option<bool> {
        Some(false)
    }
    fn keep(
        &self,
        path: &Path,
        source: KnotDocumentCheckpointSourceV1,
        reason: &str,
    ) -> Result<String, String>;
    fn version_status(&self, _path: &Path) -> Option<String> {
        None
    }
    fn versions(&self, _path: &Path) -> Result<Vec<(String, String)>, String> {
        Err("The host does not expose kept versions".into())
    }
    fn open_version(&self, _id: &str) -> Result<(Vec<u8>, String), String> {
        Err("The host does not expose kept versions".into())
    }
    fn compare_version(
        &self,
        _id: &str,
        _path: &Path,
        _source: KnotDocumentCheckpointSourceV1,
    ) -> Result<String, String> {
        Err("The host does not compare kept versions".into())
    }
    /// Compare against live source and context; return a guard only when the
    /// reviewed transition is available to this working draft.
    fn review_version(
        &self,
        id: &str,
        path: &Path,
        source: KnotDocumentCheckpointSourceV1,
    ) -> Result<(String, Option<String>), String> {
        self.compare_version(id, path, source)
            .map(|text| (text, None))
    }
    /// Recheck a reviewed transition and return source and owned facets only.
    /// The host must not write the native file or reconcile relationships here.
    fn restore_version(
        &self,
        _id: &str,
        _path: &Path,
        _source: KnotDocumentCheckpointSourceV1,
        _guard: &str,
    ) -> Result<(String, Option<Vec<u8>>), String> {
        Err("The host does not restore kept versions to draft".into())
    }
    /// Describe the selected version and export kind without writing. Show any
    /// omissions in portable selections and private identifiers in exact output.
    fn preview_export(&self, _id: &str, _kind: &str) -> Result<(String, String), String> {
        Err("The host does not offer reviewed version exports".into())
    }
    /// Recheck the preview guard and use a fresh file or directory as appropriate.
    fn export_version(
        &self,
        _id: &str,
        _destination: &Path,
        _kind: &str,
        _guard: &str,
    ) -> Result<String, String> {
        Err("The host does not offer reviewed version exports".into())
    }
    fn can_release_versions(&self) -> bool {
        false
    }
    fn release_version(&self, _id: &str) -> Result<(), String> {
        Err("The host does not release kept versions".into())
    }
    fn periodic_due(&self, _path: &Path) -> bool {
        false
    }
    fn history_available(&self) -> bool {
        true
    }
    fn history_generation(&self) -> u64 {
        0
    }
    fn saved_copy(
        &self,
        _original: &Path,
        _destination: &Path,
        _source: KnotDocumentCheckpointSourceV1,
    ) -> Result<String, String> {
        Err("The host does not record Save As lineage".into())
    }
}
