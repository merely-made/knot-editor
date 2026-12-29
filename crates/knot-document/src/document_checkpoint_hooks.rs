use std::path::Path;

use crate::KnotDocumentCheckpointSourceV1;

/// A history kept under another file that a document may continue.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EarlierHistory {
    /// Names this choice for this file as it is now.
    pub guard: String,
    pub label: String,
}

pub trait DocumentCheckpointHooks: Send + Sync {
    /// Called only after an exact proposal is installed. Older hosts can
    /// leave passages detached instead of guessing a new location.
    fn committed_edit(&self, _edit: &crate::CommittedEdit) -> Result<(), String> {
        Ok(())
    }
    /// Histories to choose from when a file has none of its own yet, or was replaced.
    fn histories_to_continue(&self, _path: &Path) -> Result<Vec<EarlierHistory>, String> {
        Ok(Vec::new())
    }
    /// Continues the chosen history, or starts a separate one.
    fn choose_history(&self, _path: &Path, _guard: Option<&str>) -> Result<(), String> {
        Err("The host does not join histories".into())
    }
    fn initial_draft_facets(&self, _path: &Path) -> Result<Option<Vec<u8>>, String> {
        Ok(None)
    }
    fn accepted_edit(&self, _path: &Path) -> Result<(), String> {
        Ok(())
    }
    fn prepare_save(
        &self,
        path: &Path,
        source: KnotDocumentCheckpointSourceV1,
    ) -> Result<String, String>;
    fn finish_save(&self, ticket: &str, written: bool) -> Result<String, String>;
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
    fn review_version(
        &self,
        id: &str,
        path: &Path,
        source: KnotDocumentCheckpointSourceV1,
    ) -> Result<(String, Option<String>), String> {
        self.compare_version(id, path, source)
            .map(|text| (text, None))
    }
    fn restore_version(
        &self,
        _id: &str,
        _path: &Path,
        _source: KnotDocumentCheckpointSourceV1,
        _guard: &str,
    ) -> Result<(String, Option<Vec<u8>>), String> {
        Err("The host does not restore kept versions to draft".into())
    }
    fn preview_export(&self, _id: &str, _kind: &str) -> Result<(String, String), String> {
        Err("The host does not offer reviewed version exports".into())
    }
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
