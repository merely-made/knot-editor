//! Vault documents: the vault names them, holds them and guards their writes.
use super::*;

const PREFIX: &str = "knot://vault/";

/// The same vault document has one identity on every device.
pub(super) fn identity(place: &Path) -> Option<Uuid> {
    let address = place.to_str()?;
    let name = address.strip_prefix(PREFIX)?;
    (!name.is_empty()).then(|| Uuid::new_v5(&Uuid::NAMESPACE_URL, address.as_bytes()))
}

pub fn place(address: &str) -> Option<PathBuf> {
    let place = PathBuf::from(address);
    identity(&place).map(|_| place)
}

/// What is saved now: a file is read again, a vault's answer is the tile's accepted base.
pub(super) fn saved(place: &Path, base: Option<Hash>) -> Result<Option<Hash>, String> {
    match identity(place) {
        Some(_) => Ok(base),
        None => draft::disk_digest(place),
    }
}

impl Versions {
    /// Settles saves an earlier session left undecided, now that the vault has answered.
    pub fn vault_opened(&self, place: &Path, saved: &[u8]) -> Result<(), String> {
        if identity(place).is_none() {
            return Ok(());
        }
        let saved = Hash::of(saved);
        let (keys, busy) = {
            let state = self.0.lock().map_err(err)?;
            let Some(keys) = state.keys.clone().filter(Keys::live) else {
                return Ok(());
            };
            (keys, state.pending.keys().copied().collect::<BTreeSet<_>>())
        };
        keys.settle_owned(place, saved)?;
        let outstanding = keys.outstanding()?;
        let outstanding = outstanding.into_iter().filter(|id| !busy.contains(id));
        for job in keys.recover(outstanding.collect(), Some((place, saved)))? {
            self.schedule(keys.clone(), Some(job), Vec::new());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::{connect_as, plain};

    const ADDRESS: &str = "knot://vault/6d0f1c0a-3a3e-4c52-9a86-0f5f2f1b9d10";

    fn snapshot(base: &[u8], working: &[u8]) -> Snapshot {
        Snapshot {
            address: ADDRESS.into(),
            baseline: if base == working {
                Base::SameAsWorking
            } else {
                Base::Distinct(base.to_vec())
            },
            ..plain(&std::env::temp_dir().join("unused.md"), working)
        }
    }

    #[test]
    fn a_vault_document_keeps_compares_and_reopens_like_a_file() {
        let dir = tempfile::tempdir().unwrap();
        let place = place(ADDRESS).unwrap();
        let (bridge, keys) = connect_as(dir.path(), [14; 32]);
        bridge.accepted_edit(&place).unwrap();
        let (id, _) = bridge
            .prepare(&place, snapshot(b"one", b"two"), Trigger::Manual)
            .unwrap();
        keys.complete(id).unwrap();
        assert_eq!(bridge.versions(&place).unwrap().len(), 1);
        assert_eq!(keys.open(id).unwrap().0, b"two");
        assert!(bridge.earlier_histories(&place).unwrap().is_empty());
        let (text, guard) = bridge
            .review_version(&id.to_string(), &place, snapshot(b"one", b"three"))
            .unwrap();
        assert!(text.contains("Disk: matches saved base"));
        let restored = bridge
            .restore_version(
                &id.to_string(),
                &place,
                snapshot(b"one", b"three"),
                &guard.unwrap(),
            )
            .unwrap();
        assert_eq!(restored.0, "two");
    }

    #[test]
    fn an_interrupted_vault_save_waits_for_the_vault_to_answer() {
        for (answer, versions) in [(b"two".as_slice(), 1), (b"one".as_slice(), 0)] {
            let dir = tempfile::tempdir().unwrap();
            let place = place(ADDRESS).unwrap();
            let (bridge, keys) = connect_as(dir.path(), [14; 32]);
            bridge.prepare_save(&place, snapshot(b"one", b"two")).unwrap();
            drop((bridge, keys));
            let (bridge, keys) = connect_as(dir.path(), [14; 32]);
            let waiting = keys.outstanding().unwrap();
            assert!(keys.recover(waiting, None).unwrap().is_empty());
            assert!(bridge.versions(&place).unwrap().is_empty(), "nothing is assumed");
            bridge.vault_opened(&place, answer).unwrap();
            for _ in 0..200 {
                if bridge.versions(&place).unwrap().len() == versions {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            assert_eq!(bridge.versions(&place).unwrap().len(), versions);
        }
    }

    #[test]
    fn only_vault_addresses_are_vault_places() {
        assert!(super::place("knot://vault/").is_none());
        assert!(super::place("file:///C:/note.md").is_none());
        assert_eq!(super::place(ADDRESS), Some(ADDRESS.into()));
    }
}
