use super::received::{RECEIVED, Received};
use super::locator::{DETACHED, Locator, REVIEW, TABLE, Table, proof, seen};
use super::*;

type Detached = BTreeMap<Uuid, (PathBuf, Locator)>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    pub document: Uuid,
    pub path: PathBuf,
    pub same_path: bool,
    pub same_content: bool,
    /// Kept on another of the person's devices, with no file here yet.
    pub elsewhere: bool,
    pub versions: usize,
    pub guard: String,
}

impl Candidate {
    pub fn label(&self) -> String {
        let reason = match (self.same_path, self.same_content) {
            (_, true) if self.elsewhere => "same contents, from another of your devices",
            (_, false) if self.elsewhere => "same name, from another of your devices",
            (true, true) => "same location and contents",
            (true, false) => "same location, different contents",
            (false, true) => "same contents, original file missing",
            (false, false) => "same name, original file missing",
        };
        format!(
            "{} · {reason} · {} kept",
            self.path.display(),
            self.versions
        )
    }
}

fn guard(document: Uuid, path: &Path, file: &same_file::Handle, now: Hash) -> Result<String, String> {
    let file = proof(file)?.map(|p| (p.volume, p.index, p.birth.to_string()));
    let bytes = serde_json::to_vec(&("turnstone.continuity/v1", document, path, file, now))
        .map_err(err)?;
    Ok(Hash::of(&bytes).to_hex())
}

impl Journal<'_> {
    fn unbound(&self, path: &Path) -> Result<bool, String> {
        match self.lookup(path) {
            Ok(document) => Ok(document.is_none()),
            Err(e) if e == REVIEW => Ok(true),
            Err(e) => Err(e),
        }
    }

    fn holds_its_file(&self, path: &Path, locator: &Locator) -> Result<bool, String> {
        if !path.try_exists().map_err(err)? {
            return Ok(false);
        }
        let file = same_file::Handle::from_path(path).map_err(err)?;
        Ok(match self.storage.handles.get(path) {
            Some(handle) => *handle == file,
            None => locator.proof.is_some() && proof(&file)? == locator.proof,
        })
    }

    pub fn continuity(&self, path: &Path) -> Result<Vec<Candidate>, String> {
        if vault::identity(path).is_some()
            || !path.try_exists().map_err(err)?
            || !self.unbound(path)?
        {
            return Ok(Vec::new());
        }
        let file = same_file::Handle::from_path(path).map_err(err)?;
        let now = seen(path)?;
        let table: Table = self.read(TABLE)?.unwrap_or_default();
        let detached: Detached = self.read(DETACHED)?.unwrap_or_default();
        let bound: BTreeSet<_> = table.values().map(|l| l.document).collect();
        let known = table.iter().chain(
            detached
                .values()
                .filter(|(_, l)| !bound.contains(&l.document))
                .map(|(path, locator)| (path, locator)),
        );
        let mut found = Vec::new();
        for (old, locator) in known {
            let same_path = old == path;
            let same_content = locator.seen == Some(now);
            if !same_path
                && (old.try_exists().map_err(err)?
                    || !same_content && old.file_name() != path.file_name())
                || self.holds_its_file(old, locator)?
            {
                continue;
            }
            found.push(Candidate {
                document: locator.document,
                path: old.clone(),
                same_path,
                same_content,
                elsewhere: false,
                versions: self.versions_of(locator.document)?.len(),
                guard: guard(locator.document, path, &file, now)?,
            });
        }
        let received: BTreeMap<Uuid, Received> = self.read(RECEIVED)?.unwrap_or_default();
        for (document, record) in received {
            let same_content = record.seen == now;
            let named = path.file_name().is_some_and(|name| name == record.name.as_str());
            if bound.contains(&document)
                || detached.contains_key(&document)
                || !same_content && !named
            {
                continue;
            }
            let versions = self.versions_of(document)?.len();
            if versions == 0 {
                continue;
            }
            found.push(Candidate {
                document,
                path: record.name.into(),
                same_path: false,
                same_content,
                elsewhere: true,
                versions,
                guard: guard(document, path, &file, now)?,
            });
        }
        found.sort_by_key(|c| (!c.same_path, !c.same_content, c.document));
        Ok(found)
    }

    /// Joins `path` to the chosen history, or starts a separate one when none is chosen.
    pub fn settle(&mut self, path: &Path, choice: Option<&Candidate>) -> Result<Uuid, String> {
        let offered = self.continuity(path)?;
        if choice.is_some_and(|c| !offered.contains(c)) || !self.unbound(path)? {
            return Err("The file or its history changed. Open Version history again.".into());
        }
        let file = same_file::Handle::from_path(path).map_err(err)?;
        let mut table: Table = self.read(TABLE)?.unwrap_or_default();
        let mut detached: Detached = self.read(DETACHED)?.unwrap_or_default();
        let document = choice.map_or_else(Uuid::new_v4, |c| c.document);
        if let Some(old) = table.remove(path) {
            detached.insert(old.document, (path.to_owned(), old));
        }
        let prior = detached.get(&document).map(|(_, locator)| locator.clone());
        let prior = table
            .extract_if(.., |_, l| l.document == document)
            .map(|(_, locator)| locator)
            .next()
            .or(prior);
        let next = Locator {
            document,
            proof: proof(&file)?,
            parent: prior.and_then(|l| l.parent),
            seen: Some(seen(path)?),
        };
        if file != same_file::Handle::from_path(path).map_err(err)?
            || choice.is_some_and(|c| {
                guard(document, path, &file, next.seen.expect("digest taken")).as_ref()
                    != Ok(&c.guard)
            })
        {
            return Err("The file changed while its history was reviewed".into());
        }
        table.insert(path.to_owned(), next);
        // An interruption between these writes leaves a duplicate, never a lost history.
        self.write(DETACHED, &detached)?;
        self.write(TABLE, &table)?;
        if detached.remove(&document).is_some() {
            self.write(DETACHED, &detached)?;
        }
        self.storage.handles.retain(|p, _| table.contains_key(p));
        self.storage.handles.insert(path.to_owned(), file);
        Ok(document)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::connect_as;

    fn replace(path: &Path, bytes: &[u8]) {
        let staged = path.with_extension("tmp");
        std::fs::write(&staged, bytes).unwrap();
        std::fs::rename(staged, path).unwrap();
    }

    #[test]
    fn a_replaced_file_joins_or_leaves_its_history_only_by_choice() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("note.md");
        std::fs::write(&path, b"one").unwrap();
        let (_, keys) = connect_as(dir.path(), [14; 32]);
        keys.journal().unwrap().bind_edit(&path).unwrap();
        let first = keys.journal().unwrap().lookup(&path).unwrap().unwrap();
        assert!(keys.journal().unwrap().continuity(&path).unwrap().is_empty());

        replace(&path, b"two");
        let log = keys.journal().unwrap();
        assert_eq!(log.lookup(&path).unwrap_err(), REVIEW);
        let offered = log.continuity(&path).unwrap();
        assert_eq!(offered.len(), 1);
        assert!(offered[0].same_path && !offered[0].same_content);
        drop(log);
        replace(&path, b"three");
        let mut log = keys.journal().unwrap();
        assert!(log.settle(&path, Some(&offered[0])).is_err(), "stale review");
        assert_eq!(log.lookup(&path).unwrap_err(), REVIEW);
        let offered = log.continuity(&path).unwrap();
        assert_eq!(log.settle(&path, Some(&offered[0])).unwrap(), first);
        assert_eq!(log.lookup(&path).unwrap(), Some(first));
        assert!(log.continuity(&path).unwrap().is_empty());
        drop(log);

        replace(&path, b"four");
        let mut log = keys.journal().unwrap();
        let second = log.settle(&path, None).unwrap();
        assert_ne!(second, first);
        assert_eq!(log.lookup(&path).unwrap(), Some(second));
        assert!(log.settle(&path, None).is_err(), "already bound");
        drop(log);
        replace(&path, b"four");
        let offered = keys.journal().unwrap().continuity(&path).unwrap();
        assert_eq!(
            offered.iter().map(|c| c.document).collect::<Vec<_>>(),
            [second, first],
            "the separated history stays on offer"
        );
    }

    #[test]
    fn a_moved_copy_is_suggested_but_a_living_original_is_not() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("old.md");
        let copy = dir.path().join("new.md");
        std::fs::write(&path, b"body").unwrap();
        let (_, keys) = connect_as(dir.path(), [14; 32]);
        keys.journal().unwrap().bind_edit(&path).unwrap();
        let document = keys.journal().unwrap().lookup(&path).unwrap().unwrap();
        std::fs::copy(&path, &copy).unwrap();
        assert!(keys.journal().unwrap().continuity(&copy).unwrap().is_empty());
        keys.storage.lock().unwrap().handles.clear();
        std::fs::remove_file(&path).unwrap();
        let mut log = keys.journal().unwrap();
        let offered = log.continuity(&copy).unwrap();
        assert_eq!(offered.len(), 1);
        assert!(offered[0].same_content && !offered[0].same_path);
        assert_eq!(log.lookup(&copy).unwrap(), None, "never joined silently");
        assert_eq!(log.settle(&copy, Some(&offered[0])).unwrap(), document);
        assert_eq!(log.lookup(&copy).unwrap(), Some(document));
        let unrelated = dir.path().join("other.md");
        std::fs::write(&unrelated, b"body").unwrap();
        assert!(log.continuity(&unrelated).unwrap().is_empty());
    }
}
