// Copyright 2026 Mark Alan Boykin
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
// SPDX-License-Identifier: MPL-2.0

use super::*;

impl KnotFileCatalog {
    /// Open a catalog explicitly configured outside `root`.
    ///
    /// The catalog persists the canonical root and refuses a later open against
    /// another root. Relocating a catalog is an explicit future operation.
    pub fn open(root: impl AsRef<Path>, catalog_path: impl AsRef<Path>) -> Result<Self, String> {
        let root = canonical_root(root.as_ref())?;
        let catalog_path = canonical_catalog_path(catalog_path.as_ref())?;
        if catalog_path.starts_with(&root) {
            return Err("file catalog path must be outside its configured root".into());
        }
        let backend = RedbBackend::open(&catalog_path).map_err(|error| error.to_string())?;
        let state = match pollster::block_on(backend.get(CATALOG_KEY))
            .map_err(|error| error.to_string())?
        {
            Some(bytes) => {
                let state: StoredCatalog = serde_json::from_slice(&bytes)
                    .map_err(|error| format!("invalid file catalog: {error}"))?;
                validate_state(&state, &root)?;
                state
            },
            None => {
                let state = StoredCatalog {
                    version: CATALOG_VERSION,
                    root: root.clone(),
                    bindings: Vec::new(),
                };
                persist_state(&backend, &state)?;
                state
            },
        };
        Ok(Self {
            root,
            backend,
            state,
            live_handles: Default::default(),
        })
    }

    /// Canonical root that bounds every catalog binding.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Bind one existing regular file, returning an exact-path idempotent ID.
    ///
    /// Canonical symlink aliases resolve to the same binding. A distinct hardlink
    /// path intentionally receives a new caller-owned document ID.
    pub fn bind(&mut self, path: impl AsRef<Path>) -> Result<String, String> {
        self.bind_file(path.as_ref(), None)
    }

    /// Bind a successfully written Save As destination, without reusing an
    /// earlier destination identity or modifying the source binding.
    pub fn bind_saved_copy(
        &mut self,
        path: impl AsRef<Path>,
        parent: KnotFileCatalogParent,
    ) -> Result<String, String> {
        if !self
            .state
            .bindings
            .iter()
            .any(|binding| binding.id == parent.document_id)
        {
            return Err("the Save As source is not bound in this file catalog".into());
        }
        self.bind_file(path.as_ref(), Some(parent))
    }

    pub fn parent(&self, id: &str) -> Option<&KnotFileCatalogParent> {
        self.state
            .bindings
            .iter()
            .find(|binding| binding.id == id)?
            .parent
            .as_ref()
    }

    fn bind_file(
        &mut self,
        path: &Path,
        parent: Option<KnotFileCatalogParent>,
    ) -> Result<String, String> {
        let relative_path = self.canonical_file_relative(path)?;
        if let Some(binding) = self
            .state
            .bindings
            .iter()
            .find(|binding| binding.relative_path == relative_path)
        {
            if parent.is_some() {
                return Err("the Save As destination already has a file catalog binding".into());
            }
            self.verify_live_binding(binding)?;
            return Ok(binding.id.clone());
        }
        let handle = same_file::Handle::from_path(self.root.join(&relative_path))
            .map_err(|error| error.to_string())?;
        let (proof, _) = file_continuity::observe(&handle).map_err(|error| error.to_string())?;
        let mut next = self.state.clone();
        let id = format!("{DOCUMENT_ID_PREFIX}{}", Uuid::new_v4());
        next.bindings.push(StoredBinding {
            id: id.clone(),
            relative_path,
            parent,
            proof,
            content_hint: content_hint(&handle),
        });
        next.bindings.sort_by(|left, right| left.id.cmp(&right.id));
        self.persist(next)?;
        self.live_handles.insert(id.clone(), Arc::new(handle));
        Ok(id)
    }

    /// Follow a rename only while a handle proves that the destination is the
    /// formerly bound filesystem object. Equal bytes do not imply continuity.
    pub fn follow_observed_move(
        &mut self,
        path: impl AsRef<Path>,
    ) -> Result<Option<String>, String> {
        let path = path.as_ref();
        if self.lookup(path)?.is_some() {
            return Ok(None);
        }
        let target = self.canonical_file_relative(path)?;
        let handle = same_file::Handle::from_path(self.root.join(&target))
            .map_err(|error| error.to_string())?;
        let (proof, unique) =
            file_continuity::observe(&handle).map_err(|error| error.to_string())?;
        if !unique {
            return Ok(None);
        }
        let mut matching = self.state.bindings.iter().filter(|binding| {
            (self.live_handles.get(&binding.id).map(Arc::as_ref) == Some(&handle)
                || (proof.is_some() && binding.proof == proof))
                && fs::symlink_metadata(self.root.join(&binding.relative_path))
                    .is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound)
        });
        match (matching.next(), matching.next()) {
            (Some(binding), None) => {
                let id = binding.id.clone();
                self.rebind_checked(&id, path, Some(&handle), false)?;
                Ok(Some(id))
            },
            _ => Ok(None),
        }
    }

    /// Refresh continuity evidence after the editor's own guarded replacement.
    pub fn record_guarded_write(&mut self, path: impl AsRef<Path>) -> Result<(), String> {
        let path = path.as_ref();
        let relative = self.lookup_relative(path)?;
        let mut next = self.state.clone();
        let Some(binding) = next
            .bindings
            .iter_mut()
            .find(|binding| binding.relative_path == relative)
        else {
            return Ok(());
        };
        let handle = same_file::Handle::from_path(path).map_err(|error| error.to_string())?;
        binding.proof = file_continuity::observe(&handle)
            .map_err(|error| error.to_string())?
            .0;
        binding.content_hint = content_hint(&handle);
        let id = binding.id.clone();
        self.persist(next)?;
        self.live_handles.insert(id, Arc::new(handle));
        Ok(())
    }

    /// Move one binding after an external file move has made its old path absent.
    ///
    /// This changes catalog metadata only. It never moves, deletes, or writes a
    /// source file, and it refuses an already-bound target.
    pub fn rebind(&mut self, id: &str, new_path: impl AsRef<Path>) -> Result<(), String> {
        self.rebind_checked(id, new_path.as_ref(), None, false)
    }

    /// Unverified candidates are clues to offer the owner, never a binding.
    pub fn relink_candidates(&self, path: &Path) -> Result<KnotFileRelinkPlan, String> {
        let relative = self.canonical_file_relative(path)?;
        let destination = self.root.join(&relative);
        let observed =
            same_file::Handle::from_path(&destination).map_err(|error| error.to_string())?;
        let hint = content_hint(&observed);
        let candidates = self
            .state
            .bindings
            .iter()
            .filter_map(|binding| {
                let record = self.record_for(binding);
                let old = &record.relative_path;
                let likely = old.file_name() == relative.file_name()
                    || hint.is_some() && binding.content_hint == hint;
                (record.availability == KnotFileCatalogAvailability::Unavailable && likely)
                    .then_some(record)
            })
            .collect();
        Ok(KnotFileRelinkPlan {
            destination,
            observed,
            candidates,
        })
    }

    /// Apply the owner's explicit choice, including a replacement at the same
    /// location. The destination must have remained the one the owner saw.
    pub fn confirm_relink(&mut self, id: &str, plan: &KnotFileRelinkPlan) -> Result<(), String> {
        if !plan.candidates.iter().any(|candidate| candidate.id == id) {
            return Err("That binding was not offered for this relocation".into());
        }
        self.rebind_checked(id, &plan.destination, Some(&plan.observed), true)
    }

    fn rebind_checked(
        &mut self,
        id: &str,
        new_path: &Path,
        expected: Option<&same_file::Handle>,
        confirmed: bool,
    ) -> Result<(), String> {
        let current = self
            .state
            .bindings
            .iter()
            .find(|binding| binding.id == id)
            .ok_or_else(|| format!("file catalog id is unknown: {id}"))?;
        let relative_path = self.canonical_file_relative(new_path)?;
        if !confirmed || relative_path != current.relative_path {
            let old_path = self.root.join(&current.relative_path);
            match fs::symlink_metadata(&old_path) {
                Ok(_) => {
                    return Err(format!(
                        "cannot rebind {id}: old binding still exists at {}",
                        old_path.display()
                    ));
                },
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {},
                Err(error) => {
                    return Err(format!(
                        "could not inspect old binding {}: {error}",
                        old_path.display()
                    ));
                },
            }
        }
        let handle = same_file::Handle::from_path(self.root.join(&relative_path))
            .map_err(|error| error.to_string())?;
        let (proof, unique) =
            file_continuity::observe(&handle).map_err(|error| error.to_string())?;
        if expected.is_some_and(|expected| expected != &handle || !unique) {
            return Err("The relocation target changed while checking file identity".into());
        }
        if self
            .state
            .bindings
            .iter()
            .any(|binding| binding.id != id && binding.relative_path == relative_path)
        {
            return Err(format!(
                "catalog target is already bound: {}",
                self.root.join(&relative_path).display()
            ));
        }
        let mut next = self.state.clone();
        let binding = next
            .bindings
            .iter_mut()
            .find(|binding| binding.id == id)
            .expect("validated catalog binding remains present");
        binding.relative_path = relative_path;
        binding.proof = proof;
        binding.content_hint = content_hint(&handle);
        self.persist(next)?;
        self.live_handles.insert(id.to_owned(), Arc::new(handle));
        Ok(())
    }

    /// Find a binding by path, including an unavailable historical path.
    pub fn lookup(&self, path: impl AsRef<Path>) -> Result<Option<KnotFileCatalogRecord>, String> {
        let relative_path = self.lookup_relative(path.as_ref())?;
        self.state
            .bindings
            .iter()
            .find(|binding| binding.relative_path == relative_path)
            .map(|binding| {
                self.verify_live_binding(binding)?;
                Ok(self.record_for(binding))
            })
            .transpose()
    }

    fn verify_live_binding(&self, binding: &StoredBinding) -> Result<(), String> {
        let path = self.root.join(&binding.relative_path);
        match open_verified(&path, binding, self.live_handles.get(&binding.id)) {
            Ok(_) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error.to_string()),
        }
    }

    /// Find one binding by its opaque durable ID, including unavailable history.
    pub fn record(&self, id: &str) -> Option<KnotFileCatalogRecord> {
        self.state
            .bindings
            .iter()
            .find(|binding| binding.id == id)
            .map(|binding| self.record_for(binding))
    }

    /// All catalog bindings, including unavailable historical paths, ordered by ID.
    pub fn records(&self) -> Vec<KnotFileCatalogRecord> {
        self.state
            .bindings
            .iter()
            .map(|binding| self.record_for(binding))
            .collect()
    }

    /// Copy the catalog authority needed for bounded background reads.
    pub fn snapshot(&self) -> KnotFileCatalogSnapshot {
        KnotFileCatalogSnapshot {
            root: self.root.clone(),
            bindings: self.state.bindings.clone(),
            live_handles: self.live_handles.clone(),
        }
    }

    /// Capture one available, exact canonical binding into a bounded revision.
    ///
    /// The binding must still resolve directly to its stored canonical path
    /// below this catalog's root. Capture rechecks the identity on the actual
    /// open file, so an unrelated same-path replacement is refused. The reader
    /// consumes at most `max_bytes + 1` bytes, without preallocating that limit.
    pub fn capture_file_revision(
        &self,
        id: &str,
        max_bytes: usize,
    ) -> io::Result<KnotFileRevisionV1> {
        let binding = self
            .state
            .bindings
            .iter()
            .find(|binding| binding.id == id)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "file catalog id is unknown"))?;
        capture_binding(&self.root, binding, self.live_handles.get(id), max_bytes)
    }

    pub(super) fn persist(&mut self, next: StoredCatalog) -> Result<(), String> {
        persist_state(&self.backend, &next)?;
        self.state = next;
        Ok(())
    }

    pub(super) fn canonical_file_relative(&self, path: &Path) -> Result<PathBuf, String> {
        if retired_path(path) {
            return Err(RETIRED_FORMAT.into());
        }
        let requested = if path.is_absolute() {
            path.to_path_buf()
        } else {
            self.root.join(path)
        };
        let canonical = fs::canonicalize(&requested)
            .map_err(|error| format!("could not resolve {}: {error}", requested.display()))?;
        if retired_path(&canonical) {
            return Err(RETIRED_FORMAT.into());
        }
        if !canonical.starts_with(&self.root) {
            return Err(format!(
                "file binding resolves outside catalog root: {}",
                canonical.display()
            ));
        }
        if !fs::metadata(&canonical)
            .map_err(|error| format!("could not inspect {}: {error}", canonical.display()))?
            .is_file()
        {
            return Err(format!(
                "catalog target is not a regular file: {}",
                canonical.display()
            ));
        }
        relative_from_canonical(&self.root, &canonical)
    }

    pub(super) fn lookup_relative(&self, path: &Path) -> Result<PathBuf, String> {
        let absolute = if path.is_absolute() {
            path.to_path_buf()
        } else {
            self.root.join(path)
        };
        if absolute.exists() {
            return self.canonical_file_relative(&absolute);
        }
        let canonical = canonicalize_missing_path(&absolute)?;
        let relative = canonical.strip_prefix(&self.root).map_err(|_| {
            format!(
                "unavailable path is outside catalog root: {}",
                canonical.display()
            )
        })?;
        validate_relative_path(relative)?;
        Ok(relative.to_path_buf())
    }

    pub(super) fn record_for(&self, binding: &StoredBinding) -> KnotFileCatalogRecord {
        record_for(&self.root, binding, self.live_handles.get(&binding.id))
    }
}

fn content_hint(handle: &same_file::Handle) -> Option<[u8; 32]> {
    const MAX_HINT_BYTES: usize = 8 * 1024 * 1024;
    let contents = read_bounded_file(handle.as_file(), MAX_HINT_BYTES).ok()?;
    Some(*blake3::hash(&contents).as_bytes())
}
