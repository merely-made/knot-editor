use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, Metadata};
use std::io;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use knot_file_catalog::{KnotFileRelinkPlan, media_type_for_extension};
use periplus::{CLASS_FACET, Container, FacetId, FacetStore};
use serde_json::json;

use crate::{
    FILE_CLASS, FILE_DOCUMENT_FACET, KnotContentClasses, KnotFileCatalog, NOTE_CLASS,
    NOTE_DOCUMENT_FACET,
};

#[derive(Clone, Debug, PartialEq)]
pub struct DiskDocument {
    pub id: String,
    pub container: Container,
    pub path: PathBuf,
    pub byte_size: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum FileIdentity {
    #[cfg(windows)]
    Windows {
        volume: u32,
        index: u64,
    },
    #[cfg(unix)]
    Unix {
        device: u64,
        inode: u64,
    },
    Fallback(PathBuf),
}

impl FileIdentity {
    fn read(path: &Path, _metadata: &Metadata) -> io::Result<Self> {
        #[cfg(windows)]
        {
            if let Some((volume, index)) = windows_file_identity(path)? {
                return Ok(Self::Windows { volume, index });
            }
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            return Ok(Self::Unix {
                device: _metadata.dev(),
                inode: _metadata.ino(),
            });
        }
        #[allow(unreachable_code)]
        Ok(Self::Fallback(fs::canonicalize(path)?))
    }

    fn stable_id(&self) -> String {
        let material = format!("{self:?}");
        format!("knot:file:{}", blake3::hash(material.as_bytes()).to_hex())
    }
}

#[cfg(windows)]
#[allow(unsafe_code)]
fn windows_file_identity(path: &Path) -> io::Result<Option<(u32, u64)>> {
    use std::mem::MaybeUninit;
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle,
    };

    let file = fs::File::open(path)?;
    let mut information = MaybeUninit::<BY_HANDLE_FILE_INFORMATION>::uninit();
    let succeeded =
        unsafe { GetFileInformationByHandle(file.as_raw_handle() as _, information.as_mut_ptr()) };
    if succeeded == 0 {
        return Ok(None);
    }
    let information = unsafe { information.assume_init() };
    let index =
        (u64::from(information.nFileIndexHigh) << 32) | u64::from(information.nFileIndexLow);
    Ok(Some((information.dwVolumeSerialNumber, index)))
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Observation {
    identity: FileIdentity,
    path: PathBuf,
    byte_size: u64,
    modified_nanos: u128,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IgnorePolicy {
    names: BTreeSet<String>,
    ignore_hidden: bool,
}

impl IgnorePolicy {
    pub fn none() -> Self {
        Self {
            names: BTreeSet::new(),
            ignore_hidden: false,
        }
    }

    pub fn with_name(mut self, name: impl Into<String>) -> Self {
        self.names.insert(name.into());
        self
    }

    pub fn with_hidden(mut self, ignore: bool) -> Self {
        self.ignore_hidden = ignore;
        self
    }

    fn ignores(&self, path: &Path) -> bool {
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            return false;
        };
        self.names.contains(name) || (self.ignore_hidden && name.starts_with('.'))
    }
}

impl Default for IgnorePolicy {
    fn default() -> Self {
        Self::none()
            .with_name(".git")
            .with_name("target")
            .with_name("node_modules")
            .with_hidden(true)
    }
}

fn no_catalog() -> io::Error {
    io::Error::new(
        io::ErrorKind::Unsupported,
        "durable rebind requires a catalog-backed directory source",
    )
}

pub struct DirectorySource {
    root: PathBuf,
    ignore: IgnorePolicy,
    catalog: Option<KnotFileCatalog>,
    documents: BTreeMap<String, DiskDocument>,
    observations: BTreeMap<FileIdentity, Observation>,
    catalog_observations: BTreeMap<PathBuf, Observation>,
    facets: FacetStore<String>,
    classes: KnotContentClasses,
    revision: u64,
}

impl DirectorySource {
    pub fn open(root: impl AsRef<Path>) -> io::Result<Self> {
        Self::with_ignore(root, IgnorePolicy::default())
    }

    pub fn with_ignore(root: impl AsRef<Path>, ignore: IgnorePolicy) -> io::Result<Self> {
        Self::open_inner(root, ignore, None)
    }

    pub fn with_catalog(
        root: impl AsRef<Path>,
        ignore: IgnorePolicy,
        catalog: KnotFileCatalog,
    ) -> io::Result<Self> {
        Self::open_inner(root, ignore, Some(catalog))
    }

    fn open_inner(
        root: impl AsRef<Path>,
        ignore: IgnorePolicy,
        catalog: Option<KnotFileCatalog>,
    ) -> io::Result<Self> {
        let root = fs::canonicalize(root)?;
        if !root.is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("{} is not a directory", root.display()),
            ));
        }
        if let Some(catalog) = &catalog
            && catalog.root() != root
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "file catalog root differs from directory source root",
            ));
        }
        let mut source = Self {
            root,
            ignore,
            catalog,
            documents: BTreeMap::new(),
            observations: BTreeMap::new(),
            catalog_observations: BTreeMap::new(),
            facets: FacetStore::new(),
            classes: KnotContentClasses::new(),
            revision: 0,
        };
        source.refresh()?;
        Ok(source)
    }

    pub fn rebind_catalog_document(
        &mut self,
        id: impl AsRef<str>,
        new_path: impl AsRef<Path>,
    ) -> io::Result<()> {
        self.catalog_mut()?
            .rebind(id.as_ref(), new_path.as_ref())
            .map_err(io::Error::other)?;
        self.refresh().map(|_| ()).map_err(|error| {
            io::Error::new(
                error.kind(),
                format!(
                    "catalog binding committed; directory refresh failed: {error}; retry refresh"
                ),
            )
        })
    }

    /// Call after Knot itself has written `path`: a save replaces the file, and the document keeps its identity.
    pub fn record_guarded_write(&mut self, path: impl AsRef<Path>) -> io::Result<()> {
        self.catalog_mut()?
            .record_guarded_write(path)
            .map_err(io::Error::other)
    }

    /// Documents that the file at `path` may continue, for the owner to choose from.
    pub fn relink_candidates(&self, path: impl AsRef<Path>) -> io::Result<KnotFileRelinkPlan> {
        self.catalog
            .as_ref()
            .ok_or_else(no_catalog)?
            .relink_candidates(path.as_ref())
            .map_err(io::Error::other)
    }

    pub fn confirm_relink(&mut self, id: &str, plan: &KnotFileRelinkPlan) -> io::Result<()> {
        self.catalog_mut()?
            .confirm_relink(id, plan)
            .map_err(io::Error::other)
    }

    fn catalog_mut(&mut self) -> io::Result<&mut KnotFileCatalog> {
        self.catalog.as_mut().ok_or_else(no_catalog)
    }

    pub fn has_catalog(&self) -> bool {
        self.catalog.is_some()
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn documents(&self) -> impl Iterator<Item = &DiskDocument> {
        self.documents.values()
    }

    pub(crate) fn document(&self, id: &str) -> Option<&DiskDocument> {
        self.documents.get(id)
    }

    pub(crate) fn readable_document_path(&self, id: &str) -> io::Result<PathBuf> {
        let document = self
            .document(id)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "document is not indexed"))?;
        let path = fs::canonicalize(&document.path)?;
        if !path.starts_with(&self.root) {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "document resolves outside the configured Knot root",
            ));
        }
        let metadata = fs::metadata(&path)?;
        if !metadata.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "document target is not a regular file",
            ));
        }
        fs::File::open(&path)?;
        Ok(path)
    }

    pub(crate) fn writable_document_path(&self, id: &str) -> io::Result<PathBuf> {
        let path = self.readable_document_path(id)?;
        fs::OpenOptions::new().write(true).open(&path)?;
        Ok(path)
    }

    pub fn facets(&self) -> &FacetStore<String> {
        &self.facets
    }

    pub fn facets_mut(&mut self) -> &mut FacetStore<String> {
        &mut self.facets
    }

    pub fn classes(&self) -> &KnotContentClasses {
        &self.classes
    }

    pub fn refresh(&mut self) -> io::Result<bool> {
        let mut next = Vec::new();
        self.walk(&self.root, &mut next)?;
        if self.catalog.is_some() {
            for observation in &mut next {
                observation.path = fs::canonicalize(&observation.path)?;
            }
            next.sort_by(|left, right| left.path.cmp(&right.path));
            next.dedup_by(|left, right| left.path == right.path);
        }
        next.sort_by(|left, right| left.path.cmp(&right.path));

        let next_observations = next
            .iter()
            .cloned()
            .map(|observation| (observation.identity.clone(), observation))
            .collect::<BTreeMap<_, _>>();
        let next_catalog_observations = next
            .iter()
            .cloned()
            .map(|observation| (observation.path.clone(), observation))
            .collect::<BTreeMap<_, _>>();

        let mut resolved_ids = Vec::with_capacity(next.len());
        for observation in &next {
            let id = if let Some(catalog) = self.catalog.as_mut() {
                catalog.bind(&observation.path).map_err(io::Error::other)?
            } else {
                observation.identity.stable_id()
            };
            resolved_ids.push(id);
        }
        let observations_unchanged = if self.catalog.is_some() {
            next_catalog_observations == self.catalog_observations
        } else {
            next_observations == self.observations
        };
        let ids_unchanged = self.catalog.is_none()
            || (next.len() == self.documents.len()
                && next.iter().zip(&resolved_ids).all(|(observation, id)| {
                    self.documents
                        .get(id)
                        .is_some_and(|document| document.path == observation.path)
                }));
        if observations_unchanged && ids_unchanged {
            return Ok(false);
        }

        let live_ids = next
            .iter()
            .zip(&resolved_ids)
            .map(|(_, id)| id.clone())
            .collect::<BTreeSet<_>>();
        let retired_ids = self
            .documents
            .keys()
            .filter(|id| !live_ids.contains(*id))
            .cloned()
            .collect::<Vec<_>>();
        for id in retired_ids {
            self.facets.remove_node(&id);
        }

        let mut documents = BTreeMap::new();
        for (observation, id) in next.iter().zip(resolved_ids) {
            let address = file_address(&observation.path);
            let extension = observation
                .path
                .extension()
                .and_then(|extension| extension.to_str())
                .map(str::to_ascii_lowercase);
            let class = if extension.as_deref().is_some_and(is_note_extension) {
                NOTE_CLASS
            } else {
                FILE_CLASS
            };
            let title = observation
                .path
                .file_stem()
                .or_else(|| observation.path.file_name())
                .and_then(|name| name.to_str())
                .unwrap_or("Untitled")
                .to_string();
            let media_type = extension.as_deref().map(media_type_for_extension);
            let mut container = Container::new(id.clone())
                .with_address(address.clone())
                .with_title(title);
            container.media_type = media_type.map(str::to_string);

            self.facets
                .set(
                    id.clone(),
                    FacetId::new(CLASS_FACET),
                    json!(class),
                    &self.classes.validator,
                )
                .map_err(io::Error::other)?;
            self.facets
                .set(
                    id.clone(),
                    FacetId::new(FILE_DOCUMENT_FACET),
                    json!({
                        "version": 1,
                        "address": address,
                        "byte_size": observation.byte_size,
                        "extension": extension,
                    }),
                    &self.classes.validator,
                )
                .map_err(io::Error::other)?;
            if class == NOTE_CLASS {
                self.facets
                    .set(
                        id.clone(),
                        FacetId::new(NOTE_DOCUMENT_FACET),
                        json!({
                            "version": 1,
                            "format": extension.as_deref().unwrap_or("text"),
                        }),
                        &self.classes.validator,
                    )
                    .map_err(io::Error::other)?;
            } else {
                self.facets.remove(&id, &FacetId::new(NOTE_DOCUMENT_FACET));
            }
            documents.insert(
                id.clone(),
                DiskDocument {
                    id,
                    container,
                    path: observation.path.clone(),
                    byte_size: observation.byte_size,
                },
            );
        }

        self.documents = documents;
        self.observations = next_observations;
        self.catalog_observations = next_catalog_observations;
        self.revision = self.revision.saturating_add(1).max(1);
        Ok(true)
    }

    fn walk(&self, directory: &Path, output: &mut Vec<Observation>) -> io::Result<()> {
        let mut entries = fs::read_dir(directory)?.collect::<Result<Vec<_>, _>>()?;
        entries.sort_by_key(|entry| entry.path());
        for entry in entries {
            let path = entry.path();
            if self.ignore.ignores(&path) {
                continue;
            }
            let metadata = entry.metadata()?;
            if metadata.is_dir() {
                self.walk(&path, output)?;
            } else if metadata.is_file() {
                let modified_nanos = metadata
                    .modified()
                    .ok()
                    .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                    .map_or(0, |duration| duration.as_nanos());
                output.push(Observation {
                    identity: FileIdentity::read(&path, &metadata)?,
                    path,
                    byte_size: metadata.len(),
                    modified_nanos,
                });
            }
        }
        Ok(())
    }
}

fn is_note_extension(extension: &str) -> bool {
    matches!(extension, "djot" | "md" | "markdown" | "mkd" | "mdown" | "txt")
}

fn file_address(path: &Path) -> String {
    #[cfg(windows)]
    {
        let path = path.to_string_lossy();
        let path = path.strip_prefix(r"\\?\").unwrap_or(&path);
        format!("file:///{}", path.replace('\\', "/"))
    }
    #[cfg(not(windows))]
    {
        format!("file://{}", path.to_string_lossy())
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use periplus::{Addressed, FacetId};
    use serde_json::json;
    use tempfile::tempdir;

    use super::*;

    #[test]
    fn scan_keeps_file_bytes_out_of_graph_state() {
        let temp = tempdir().unwrap();
        fs::write(temp.path().join("field.djot"), "# Field note\n").unwrap();
        let source = DirectorySource::open(temp.path()).unwrap();
        let document = source.documents().next().unwrap();

        assert!(document.container.body.is_none());
        assert!(document.container.content.is_none());
        assert_eq!(
            document.container.primary_address().unwrap().scheme(),
            Some("file")
        );
        assert_eq!(
            document.container.media_type.as_deref(),
            Some("text/djot")
        );
    }

    #[test]
    fn rename_preserves_identity_and_host_facets() {
        let temp = tempdir().unwrap();
        let before = temp.path().join("before.md");
        let after = temp.path().join("after.md");
        fs::write(&before, "same bytes").unwrap();
        let mut source = DirectorySource::open(temp.path()).unwrap();
        let id = source.documents().next().unwrap().id.clone();
        source
            .facets_mut()
            .set(
                id.clone(),
                FacetId::new("knot.test-pin"),
                json!({"x": 4}),
                &periplus::AcceptAll,
            )
            .unwrap();

        fs::rename(&before, &after).unwrap();
        assert!(source.refresh().unwrap());

        let renamed = source.documents().next().unwrap();
        assert_eq!(renamed.id, id);
        assert_eq!(renamed.path, fs::canonicalize(after).unwrap());
        assert_eq!(
            source.facets().get(&id, &FacetId::new("knot.test-pin")),
            Some(&json!({"x": 4}))
        );
    }

    #[test]
    fn ignore_policy_is_configurable() {
        let temp = tempdir().unwrap();
        fs::write(temp.path().join(".private.md"), "hidden").unwrap();
        fs::write(temp.path().join("visible.md"), "visible").unwrap();
        let default_source = DirectorySource::open(temp.path()).unwrap();
        assert_eq!(default_source.documents().count(), 1);

        let all = DirectorySource::with_ignore(temp.path(), IgnorePolicy::none()).unwrap();
        assert_eq!(all.documents().count(), 2);
    }
}
