use super::*;

pub(super) const TABLE: &str = "bindings/files";
pub(super) const DETACHED: &str = "bindings/detached";
pub(super) const REVIEW: &str =
    "Another program replaced this file. Open Version history to continue or separate its history.";
pub(super) type Table = BTreeMap<PathBuf, Locator>;

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Locator {
    pub document: Uuid,
    pub proof: Option<Proof>,
    pub parent: Option<Origin>,
    #[serde(default)]
    pub seen: Option<Hash>,
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Origin {
    pub document: Uuid,
    pub heads: BTreeSet<String>,
    pub working: Hash,
}

#[derive(Serialize, Deserialize, PartialEq, Eq, Clone)]
pub(super) struct Proof {
    pub volume: u64,
    pub index: u64,
    pub birth: u128,
}

pub(super) fn proof(handle: &same_file::Handle) -> Result<Option<Proof>, String> {
    #[cfg(windows)]
    {
        let info = winapi_util::file::information(handle.as_file()).map_err(err)?;
        if info.number_of_links() != 1 {
            return Err("Ambiguous hard link. Review the file binding.".into());
        }
        Ok(info
            .creation_time()
            .map(|birth| Proof {
                volume: info.volume_serial_number(),
                index: info.file_index(),
                birth: birth.into(),
            })
            .filter(|p| p.volume != 0 && p.index != 0))
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let info = handle.as_file().metadata().map_err(err)?;
        if info.nlink() != 1 {
            return Err("Ambiguous hard link. Review the file binding.".into());
        }
        Ok(info
            .created()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|t| Proof {
                volume: info.dev(),
                index: info.ino(),
                birth: t.as_nanos(),
            }))
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = handle;
        Ok(None)
    }
}

fn resolve(
    table: &Table,
    handles: &BTreeMap<PathBuf, same_file::Handle>,
    path: &Path,
    file: &same_file::Handle,
) -> Result<Option<Uuid>, String> {
    let id = proof(file)?;
    let mut found = None;
    for (old, locator) in table {
        let same = match handles.get(old) {
            Some(handle) => handle == file,
            None => id.is_some() && id == locator.proof,
        };
        if old == path && !same {
            return Err(REVIEW.into());
        }
        if !same {
            continue;
        }
        if old != path && old.try_exists().map_err(err)? {
            return Err(REVIEW.into());
        }
        if found.replace(locator.document).is_some() {
            return Err(REVIEW.into());
        }
    }
    Ok(found)
}

pub(super) fn seen(path: &Path) -> Result<Hash, String> {
    Hash::from_reader(std::fs::File::open(path).map_err(err)?).map_err(err)
}

impl Journal<'_> {
    pub(crate) fn saved_copy(
        &mut self,
        original: &Path,
        destination: &Path,
        source: Snapshot,
    ) -> Result<(), String> {
        let copy = same_file::Handle::from_path(destination).map_err(err)?;
        let digest = Hash::of(&source.working);
        let same = vault::identity(original).is_none()
            && same_file::is_same_file(original, destination).map_err(err)?;
        if same
            || Hash::from_reader(std::fs::File::open(destination).map_err(err)?).map_err(err)?
                != digest
            || self.lookup(destination)?.is_some()
        {
            return Err("Save As destination changed or is already enrolled".into());
        }
        self.bind_edit(original)?;
        let parent = self.lookup(original)?.ok_or(REVIEW)?;
        let (_, heads) = self.next(parent)?;
        let mut table: Table = self.read(TABLE)?.unwrap_or_default();
        if copy != same_file::Handle::from_path(destination).map_err(err)? {
            return Err(REVIEW.into());
        }
        table.insert(
            destination.to_owned(),
            Locator {
                document: Uuid::new_v4(),
                proof: proof(&copy)?,
                parent: Some(Origin {
                    document: parent,
                    heads,
                    working: digest,
                }),
                seen: Some(digest),
            },
        );
        self.write(TABLE, &table)?;
        self.storage.handles.insert(destination.to_owned(), copy);
        Ok(())
    }
    pub(crate) fn lookup(&self, path: &Path) -> Result<Option<Uuid>, String> {
        if let Some(document) = vault::identity(path) {
            return Ok(Some(document));
        }
        let table: Table = self.read(TABLE)?.unwrap_or_default();
        if !path.try_exists().map_err(err)? {
            return Ok(table.get(path).map(|entry| entry.document));
        }
        let handle = same_file::Handle::from_path(path).map_err(err)?;
        resolve(&table, &self.storage.handles, path, &handle)
    }
    pub(super) fn associate(
        &mut self,
        path: &Path,
        document: Uuid,
        owner_save: bool,
    ) -> Result<(), String> {
        if let Some(named) = vault::identity(path) {
            return if named == document { Ok(()) } else { Err(REVIEW.into()) };
        }
        let mut table: Table = self.read(TABLE)?.unwrap_or_default();
        let handle = same_file::Handle::from_path(path).map_err(err)?;
        let known = table.values().find(|l| l.document == document);
        let parent = match known {
            Some(locator) => locator.parent.clone(),
            None => self.origin(path)?,
        };
        if owner_save {
            if table.get(path).is_none_or(|l| l.document != document) {
                return Err(REVIEW.into());
            }
        } else if resolve(&table, &self.storage.handles, path, &handle)?
            .is_some_and(|prior| prior != document)
        {
            return Err(REVIEW.into());
        }
        let locator = Locator {
            document,
            proof: proof(&handle)?,
            parent,
            seen: Some(seen(path)?),
        };
        table.retain(|_, l| l.document != document);
        table.insert(path.to_owned(), locator);
        self.write(TABLE, &table)?;
        self.enrolled(path)?;
        self.storage.handles.retain(|p, _| table.contains_key(p));
        self.storage.handles.insert(path.to_owned(), handle);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn identity_not_content_follows_moves_and_refuses_replacements() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("file.md");
        let moved = dir.path().join("renamed.md");
        std::fs::write(&file, b"draft").unwrap();
        let handle = same_file::Handle::from_path(&file).unwrap();
        let document = Uuid::new_v4();
        let table = Table::from([(
            file.clone(),
            Locator {
                document,
                proof: proof(&handle).unwrap(),
                parent: None,
                seen: None,
            },
        )]);
        std::fs::rename(&file, &moved).unwrap();
        let handles = BTreeMap::from([(file.clone(), handle)]);
        let after = same_file::Handle::from_path(&moved).unwrap();
        assert_eq!(
            resolve(&table, &handles, &moved, &after).unwrap(),
            Some(document)
        );
        if table[&file].proof.is_some() {
            assert_eq!(
                resolve(&table, &BTreeMap::new(), &moved, &after).unwrap(),
                Some(document)
            );
        }
        std::fs::copy(&moved, &file).unwrap();
        let copy = same_file::Handle::from_path(&file).unwrap();
        assert!(resolve(&table, &handles, &file, &copy).is_err());
        assert!(resolve(&table, &handles, &moved, &after).is_err());
        let duplicate = dir.path().join("copy.md");
        std::fs::copy(&moved, &duplicate).unwrap();
        let other = same_file::Handle::from_path(&duplicate).unwrap();
        assert_eq!(resolve(&table, &handles, &duplicate, &other).unwrap(), None);
    }
}
