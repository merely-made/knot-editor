use super::*;
use serde_json::Value;
type Profiles = BTreeMap<Uuid, Head>;
const TABLE: &str = "document-facets/current-v1";
const STALE: &str = "Document facets changed. Reload or compare again.";
const UNSAVED: &str = "Saved file, document facets still unsaved";

#[derive(Clone, Serialize, Deserialize)]
struct Edit {
    id: Uuid,
    document: Uuid,
    parent: Option<Uuid>,
    author: String,
    at: u64,
    path: PathBuf,
    address: String,
    showing: Uuid,
    inherited: Option<Value>,
    facets: Option<Vec<u8>>,
    before: Option<Hash>,
    result: Hash,
}
#[derive(Clone, Serialize, Deserialize)]
struct Head {
    edit: Edit,
    signature: Vec<u8>,
}

#[derive(Default, Serialize, Deserialize)]
struct Ledger {
    heads: Profiles,
    prepared: BTreeMap<Uuid, Edit>,
}

fn digest(edit: &Edit) -> Result<Hash, String> {
    Ok(Hash::of(
        &serde_json::to_vec(&("turnstone.owned-facet-edit/v1", edit)).map_err(err)?,
    ))
}

impl Edit {
    fn value(&self) -> Result<Option<Value>, String> {
        match &self.facets {
            Some(bytes) => draft::profile(&draft::decode(bytes, self.document)?),
            None => Ok(self.inherited.clone()),
        }
    }
}
impl Journal<'_> {
    fn ledger(&self) -> Result<Ledger, String> {
        let table = self.read::<Ledger>(TABLE)?.unwrap_or_default();
        if !table.heads.is_empty() {
            let key = self
                .keys
                .root
                .derived_public_key(SALT)
                .map_err(err)?
                .to_bytes();
            let key = ed25519_dalek::VerifyingKey::from_bytes(&key).map_err(err)?;
            for (document, h) in &table.heads {
                if h.edit.document != *document || h.edit.author != self.keys.author() {
                    return Err(STALE.into());
                }
                let sig = ed25519_dalek::Signature::from_slice(&h.signature).map_err(err)?;
                key.verify_strict(digest(&h.edit)?.as_bytes(), &sig)
                    .map_err(err)?;
            }
        }
        Ok(table)
    }

    fn finish_owned(&mut self, id: Uuid, written: bool) -> Result<Option<Edit>, String> {
        let mut table = self.ledger()?;
        let Some(edit) = table.prepared.remove(&id) else {
            return Ok(table
                .heads
                .into_values()
                .find(|h| h.edit.id == id)
                .map(|h| h.edit));
        };
        if !written {
            self.write(TABLE, &table)?;
            return Ok(None);
        }
        if table.heads.get(&edit.document).map(|h| h.edit.id) != edit.parent
            || edit.author != self.keys.author()
            || vault::saved(&edit.path, Some(edit.result))? != Some(edit.result)
        {
            self.write(TABLE, &table)?;
            return Err(STALE.into());
        }
        self.associate(&edit.path, edit.document, true)?;
        let (_, signature) = self
            .keys
            .root
            .sign_derived(SALT, digest(&edit)?.as_bytes())
            .map_err(err)?;
        let head = Head {
            edit: edit.clone(),
            signature: signature.to_vec(),
        };
        self.write(&format!("document-facets/events/{id}"), &head)?;
        table.heads.insert(edit.document, head);
        self.write(TABLE, &table)?;
        Ok(Some(edit))
    }
}

impl Keys {
    pub(crate) fn recover_owned(&self) -> Result<(), String> {
        let mut log = self.journal()?;
        let table = log.ledger()?;
        for (id, edit) in table.prepared {
            if vault::identity(&edit.path).is_some() {
                continue;
            }
            let committed = edit.before != Some(edit.result)
                && log
                    .lookup(&edit.path)
                    .is_ok_and(|doc| doc == Some(edit.document))
                && draft::disk_digest(&edit.path)? == Some(edit.result);
            log.finish_owned(id, committed)?;
        }
        Ok(())
    }

    pub(crate) fn settle_owned(
        &self,
        place: &Path,
        saved: Hash,
    ) -> Result<(), String> {
        let mut log = self.journal()?;
        for (id, edit) in log.ledger()?.prepared {
            if edit.path == place {
                let committed = edit.before != Some(edit.result) && saved == edit.result;
                log.finish_owned(id, committed)?;
            }
        }
        Ok(())
    }
}

impl Versions {
    pub(crate) fn initial_facets(
        &self,
        path: &Path,
    ) -> Result<Option<Vec<u8>>, String> {
        let state = self.0.lock().map_err(err)?;
        let Some(keys) = state.keys.as_ref().filter(|k| k.live()) else {
            return Ok(None);
        };
        let log = keys.journal()?;
        let Some(document) = log.lookup(path)? else {
            return Ok(None);
        };
        let Some(head) = log.ledger()?.heads.remove(&document) else {
            return Ok(None);
        };
        head.edit.value()?;
        Ok(head.edit.facets)
    }

    fn stage_owned(&self, path: &Path, source: &Snapshot) -> Result<(Keys, Uuid), String> {
        let state = self.0.lock().map_err(err)?;
        let keys = state.keys.clone().ok_or(LOCKED)?;
        let mut log = keys.journal()?;
        let document = log.lookup(path)?.ok_or("Missing document binding")?;
        let mut table = log.ledger()?;
        let previous = table.heads.get(&document).map(|h| &h.edit);
        if table.prepared.values().any(|e| e.document == document)
            || previous.and_then(|e| e.facets.as_ref()) != source.saved_facets.as_ref()
        {
            return Err(STALE.into());
        }
        let graph = state.graph.as_ref().ok_or("Document graph unavailable")?;
        let showing = graph
            .showing(&source.address, self.1)?
            .map_or(document, |(node, _)| *node);
        let inherited = match previous {
            None => graph.profiles.get(&showing).cloned(),
            Some(edit) => edit.inherited.clone(),
        };
        let result = Hash::of(&source.working);
        let before = match &source.baseline {
            Base::NeverSaved => None,
            Base::SameAsWorking => Some(result),
            Base::Distinct(bytes) => Some(Hash::of(bytes)),
        };
        let id = Uuid::new_v4();
        let edit = Edit {
            id,
            document,
            parent: previous.map(|e| e.id),
            author: keys.author(),
            at: now(),
            path: path.into(),
            address: source.address.clone(),
            showing,
            inherited,
            facets: source.draft_facets.clone(),
            before,
            result,
        };
        edit.value()?;
        log.associate(path, document, false)?;
        table.prepared.insert(id, edit);
        log.write(TABLE, &table)?;
        drop(log);
        Ok((keys, id))
    }

    pub(crate) fn prepare_both(
        &self,
        path: &Path,
        source: Snapshot,
    ) -> Result<String, String> {
        let retain = self
            .0
            .lock()
            .map_err(err)?
            .triggers
            .due(Trigger::Save, true, 0);
        let staged = if source.draft_facets_dirty {
            match self.stage_owned(path, &source) {
                Ok(pair) => Some(pair),
                Err(_) if !self.history_available() => return Ok("locked-facets".into()),
                Err(e) if e == STALE => return Err(e),
                Err(e) => return Ok(format!("unstaged:{e}")),
            }
        } else {
            None
        };
        let ticket = if !retain {
            "disabled".to_owned()
        } else {
            match self.prepare(path, source, Trigger::Save) {
                Ok((id, _)) => id.to_string(),
                Err(_) if !self.history_available() => {
                    return Ok(if staged.is_some() {
                        "locked-facets"
                    } else {
                        "locked"
                    }
                    .into());
                },
                Err(e) => format!("failed:{e}"),
            }
        };
        Ok(match staged {
            Some((_, id)) => format!("{id}@{ticket}"),
            None => ticket,
        })
    }

    pub(crate) fn finish_both(
        &self,
        ticket: &str,
        written: bool,
    ) -> Result<String, String> {
        if ticket == "locked-facets" {
            return Ok(if written {
                format!("{PARTIAL}: {LOCKED}. Document facets still unsaved")
            } else {
                "Save failed".into()
            });
        }
        if let Some(reason) = ticket.strip_prefix("unstaged:") {
            return Ok(if written {
                format!("{PARTIAL}: {reason} Document facets still unsaved")
            } else {
                "Save failed".into()
            });
        }
        if ticket.starts_with("failed:") {
            return self.finish_history(ticket, written);
        }
        let Some((owner, history)) = ticket.split_once('@') else {
            return self.finish_history(ticket, written);
        };
        let id = Uuid::parse_str(owner).map_err(err)?;
        let mut state = self.0.lock().map_err(err)?;
        let edit = state
            .keys
            .as_ref()
            .ok_or_else(|| LOCKED.to_owned())
            .and_then(|keys| keys.journal()?.finish_owned(id, written));
        if let Ok(Some(edit)) = &edit {
            state.reproject = true;
            if let Some(graph) = state.graph.as_mut() {
                graph
                    .inherited
                    .insert(edit.document, edit.inherited.clone());
            }
            state.accepted_facets.insert(edit.id);
        }
        drop(state);
        let history_result = self.finish_history(history, written);
        if !written {
            return history_result;
        }
        match edit {
            Ok(Some(_)) => history_result,
            Ok(None) => Err(UNSAVED.into()),
            Err(e) => Err(format!("{UNSAVED}: {e}")),
        }
    }

    /// Note profiles the graph should now show, or nothing when it is up to date.
    /// Call [`Self::facets_published`] once they are in place.
    pub fn facets_to_publish(
        &self,
        graph: &kernel::graph::Graph,
    ) -> Result<Option<Vec<(Uuid, Option<Value>)>>, String> {
        let state = self.0.lock().map_err(err)?;
        if !state.reproject {
            return Ok(None);
        }
        let Some(keys) = &state.keys else {
            return Ok(None);
        };
        let facet = periplus::FacetId::new(note::FACET);
        let log = keys.journal()?;
        let heads = log.ledger()?.heads;
        let by_address: BTreeMap<_, _> = heads
            .values()
            .map(|head| (head.edit.address.as_str(), head))
            .collect();
        let mut changes = Vec::new();
        for (address, head) in by_address {
            let edit = &head.edit;
            let mut tiles = graph.get_nodes_by_url(address);
            tiles.retain(|key| {
                graph.get_node(*key).is_some_and(|node| {
                    node.primary_address().as_url_str() == address
                        && (edit.showing == node.id || edit.showing == edit.document)
                })
            });
            if tiles.is_empty() || log.lookup(&edit.path)? != Some(edit.document) {
                continue;
            }
            let value = edit.value()?;
            for tile in tiles.into_iter().filter_map(|key| graph.get_node(key)) {
                if graph.facets().get(&tile.id, &facet) != value.as_ref() {
                    changes.push((tile.id, value.clone()));
                }
            }
        }
        Ok(Some(changes))
    }

    pub fn facets_published(&self) -> Result<(), String> {
        let mut state = self.0.lock().map_err(err)?;
        let Some(keys) = state.keys.clone() else {
            return Ok(());
        };
        let heads = keys.journal()?.ledger()?.heads;
        if let Some(graph) = state.graph.as_mut() {
            graph.inherited = heads
                .values()
                .map(|head| (head.edit.document, head.edit.inherited.clone()))
                .collect();
        }
        state.reproject = false;
        Ok(())
    }
}
