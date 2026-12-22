use super::locator::{Origin, Proof, TABLE, Table, proof};
use super::*;
use std::io::Write;

/// Files written by "Edit from here" that no accepted edit has enrolled yet.
const BRANCHES: &str = "bindings/branches";
type Branches = BTreeMap<PathBuf, (Proof, Origin)>;

impl Journal<'_> {
    /// Writes a kept version to a new file and remembers where it came from.
    /// The file joins no history until its first accepted edit.
    pub fn branch(
        &mut self,
        event: &Retained,
        source: &[u8],
        destination: &Path,
    ) -> Result<(), String> {
        let mut file = std::fs::File::create_new(destination).map_err(err)?;
        let recorded = file
            .write_all(source)
            .and_then(|()| file.sync_all())
            .map_err(err)
            .and_then(|()| {
                let handle = same_file::Handle::from_path(destination).map_err(err)?;
                let proof = proof(&handle)?.ok_or("This drive cannot identify the new file")?;
                let mut branches: Branches = self.read(BRANCHES)?.unwrap_or_default();
                let origin = Origin {
                    document: event.binding.document,
                    heads: BTreeSet::from([event.event()?.to_hex()]),
                    working: Hash::of(source),
                };
                branches.insert(destination.to_owned(), (proof, origin));
                self.write(BRANCHES, &branches)
            });
        drop(file);
        if recorded.is_err() {
            let _ = std::fs::remove_file(destination);
        }
        recorded
    }

    /// Where the file at `path` was branched or copied from.
    pub(crate) fn origin(&self, path: &Path) -> Result<Option<Origin>, String> {
        let table: Table = self.read(TABLE)?.unwrap_or_default();
        if let Some(locator) = table.get(path) {
            return Ok(locator.parent.clone());
        }
        let mut branches: Branches = self.read(BRANCHES)?.unwrap_or_default();
        let Some((expected, origin)) = branches.remove(path) else {
            return Ok(None);
        };
        let file = same_file::Handle::from_path(path).map_err(err)?;
        Ok((proof(&file)? == Some(expected)).then_some(origin))
    }

    pub(super) fn enrolled(&self, path: &Path) -> Result<(), String> {
        let mut branches: Branches = self.read(BRANCHES)?.unwrap_or_default();
        if branches.remove(path).is_some() {
            self.write(BRANCHES, &branches)?;
        }
        Ok(())
    }

    /// Plain lines naming the document this one came from and those that came from it.
    pub fn lineage(&self, path: &Path) -> Result<Vec<String>, String> {
        let Some(document) = self.lookup(path)? else {
            return Ok(Vec::new());
        };
        let table: Table = self.read(TABLE)?.unwrap_or_default();
        let place = |id: Uuid| {
            table
                .iter()
                .find(|(_, l)| l.document == id)
                .map_or_else(|| "a document no longer tracked".into(), |(p, _)| p.display().to_string())
        };
        let mut lines = Vec::new();
        if let Some(origin) = self.origin(path)? {
            lines.push(format!("Started from {}", place(origin.document)));
        }
        lines.extend(
            table
                .iter()
                .filter(|(_, l)| l.parent.as_ref().is_some_and(|o| o.document == document))
                .map(|(p, _)| format!("Continued in {}", p.display())),
        );
        Ok(lines)
    }
}

impl Versions {
    pub fn lineage(&self, path: &Path) -> Result<Vec<String>, String> {
        let keys = self.0.lock().map_err(err)?.keys.clone().ok_or(LOCKED)?;
        keys.journal()?.lineage(path)
    }

    pub fn edit_from(&self, id: &str, destination: &Path) -> Result<(), String> {
        let keys = self.0.lock().map_err(err)?.keys.clone().ok_or(LOCKED)?;
        let id = Uuid::parse_str(id).map_err(err)?;
        let kept = keys.historical(id)?;
        let capture = kept.capture();
        draft::supported(capture, capture)?;
        let source = &capture.working.parts[&capture.working.entry].bytes;
        let mut journal = keys.journal()?;
        let event = journal.verified(id)?.ok_or("version missing")?.event;
        journal.branch(&event, source, destination)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::{connect_as, plain};

    #[test]
    fn a_branch_joins_history_at_its_first_edit_and_names_its_version() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("note.md");
        let branch = dir.path().join("branch.md");
        std::fs::write(&path, b"one").unwrap();
        let (bridge, keys) = connect_as(dir.path(), [14; 32]);
        let (id, _) = bridge.prepare(&path, plain(&path, b"one"), Trigger::Manual).unwrap();
        keys.complete(id).unwrap();
        let first = keys.journal().unwrap().verified(id).unwrap().unwrap().event;

        std::fs::write(&branch, b"mine").unwrap();
        assert!(bridge.edit_from(&id.to_string(), &branch).is_err());
        assert_eq!(std::fs::read(&branch).unwrap(), b"mine");
        assert!(keys.journal().unwrap().origin(&branch).unwrap().is_none());
        std::fs::remove_file(&branch).unwrap();

        bridge.edit_from(&id.to_string(), &branch).unwrap();
        assert_eq!(std::fs::read(&branch).unwrap(), b"one");
        assert!(keys.journal().unwrap().lookup(&branch).unwrap().is_none());
        assert!(bridge.lineage(&path).unwrap().is_empty(), "no fork before an edit");

        bridge.accepted_edit(&branch).unwrap();
        let fork = keys.journal().unwrap().lookup(&branch).unwrap().unwrap();
        assert_ne!(fork, first.binding.document);
        assert_eq!(bridge.lineage(&path).unwrap().len(), 1);
        assert!(bridge.lineage(&branch).unwrap()[0].contains("note.md"));

        let (next, _) = bridge.prepare(&branch, plain(&branch, b"two"), Trigger::Manual).unwrap();
        keys.complete(next).unwrap();
        let log = keys.journal().unwrap();
        let event = log.verified(next).unwrap().unwrap().event;
        assert_eq!(event.request.parents, BTreeSet::from([first.event().unwrap().to_hex()]));
        let (_, heads) = log.next(first.binding.document).unwrap();
        assert_eq!(heads, event.request.parents, "the original keeps its tip");
        assert!(!log.read::<bool>(&format!("superseded/{}", first.event().unwrap().to_hex())).unwrap().unwrap_or(false));
        assert_eq!(log.versions(&path).unwrap().len(), 1);
        drop(log);
        let (third, _) = bridge.prepare(&branch, plain(&branch, b"three"), Trigger::Manual).unwrap();
        keys.complete(third).unwrap();
        let log = keys.journal().unwrap();
        let third = log.verified(third).unwrap().unwrap().event;
        assert_eq!(third.request.parents, BTreeSet::from([event.event().unwrap().to_hex()]));
    }

    #[test]
    fn a_replaced_branch_file_carries_no_origin() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("note.md");
        let branch = dir.path().join("branch.md");
        std::fs::write(&path, b"one").unwrap();
        let (bridge, keys) = connect_as(dir.path(), [14; 32]);
        let (id, _) = bridge.prepare(&path, plain(&path, b"one"), Trigger::Manual).unwrap();
        keys.complete(id).unwrap();
        bridge.edit_from(&id.to_string(), &branch).unwrap();
        let staged = dir.path().join("staged");
        std::fs::write(&staged, b"other").unwrap();
        std::fs::rename(staged, &branch).unwrap();
        bridge.accepted_edit(&branch).unwrap();
        assert!(bridge.lineage(&branch).unwrap().is_empty());
    }
}
