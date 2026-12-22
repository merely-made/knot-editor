use super::*;
mod branch;
pub mod continuity;
mod facets;
mod locator;
mod received;
mod release;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::sync::MutexGuard;

#[derive(Clone)]
pub(super) struct Keys {
    pub(super) root: Arc<dyn Root>,
    pub(super) bound: Arc<BoundSealer>,
    principal: [u8; 32],
    pub settings: pandect::document::Settings,
    storage: Arc<Mutex<Storage>>,
}

struct Storage {
    db: DirectoryBackend,
    handles: BTreeMap<PathBuf, same_file::Handle>,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct Signed {
    pub event: Retained,
    signature: Vec<u8>,
}
#[derive(Serialize, Deserialize)]
struct Pending {
    path: PathBuf,
    document: Uuid,
    generation: u64,
}

pub(super) struct Journal<'a> {
    keys: &'a Keys,
    storage: MutexGuard<'a, Storage>,
}

const SALT: &[u8] = SIGNING_SALT.as_bytes();
fn check(_: &eidetic::BlobManifest) -> eidetic::Result<()> {
    Ok(())
}

impl Keys {
    pub fn new(
        path: &Path,
        root: Arc<dyn Root>,
        bound: Arc<BoundSealer>,
        principal: [u8; 32],
    ) -> Result<Self, String> {
        let db = DirectoryBackend::open(
            path.join("document-versions")
                .join(Hash::of(&principal).to_hex()),
        )
        .map_err(err)?;
        let settings = pandect::load_application_settings(path)
            .map_err(err)?
            .unwrap_or_default()
            .document_history
            .remove("turnstone.personal")
            .unwrap_or_default();
        settings.thinning.interval(0)?;
        Ok(Self {
            settings,
            root,
            bound,
            principal,
            storage: Arc::new(Mutex::new(Storage {
                db,
                handles: BTreeMap::new(),
            })),
        })
    }
    pub fn scope(&self) -> CustodyScope {
        CustodyScope::Persona(self.principal)
    }
    pub fn live(&self) -> bool {
        self.bound.epoch().is_some() && self.root.principal() == Some(self.principal)
    }
    pub fn author(&self) -> String {
        Hash::of(&self.principal).to_hex()
    }
    pub fn same_session(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.storage, &other.storage)
    }
    pub fn journal(&self) -> Result<Journal<'_>, String> {
        let storage = self.storage.lock().map_err(err)?;
        if !self.live() {
            return Err(LOCKED.into());
        }
        Ok(Journal {
            keys: self,
            storage,
        })
    }
    fn owner<'a>(&self, db: &'a mut &DirectoryBackend) -> Owner<'a> {
        Owner {
            store: db,
            sealer: self.bound.clone(),
            scope: self.scope(),
            privacy: PrivacyClass::LocalOnly,
            quota: self.settings.quota_bytes.unwrap_or(u64::MAX),
            authorize: &check,
        }
    }
    pub fn written(&self, id: Uuid, written: bool, path: &Path) -> Result<(), String> {
        let mut log = self.journal()?;
        block_on(self.owner(&mut &log.storage.db).written(id, written))?;
        if written {
            let pending = log
                .read::<Pending>(&format!("paths/{id}"))?
                .ok_or("missing save receipt")?;
            log.associate(path, pending.document, true)?;
        }
        Ok(())
    }
    pub fn complete(&self, id: Uuid) -> Result<Retained, String> {
        let log = self.journal()?;
        let db = &log.storage.db;
        let mut gate = Gate(&log);
        let doc = log
            .read::<Pending>(&format!("paths/{id}"))?
            .ok_or("missing owner intent")?
            .document;
        if self.settings.quota_bytes.is_some() {
            log.thin(doc, now(), &self.settings.thinning)?;
        }
        let mut backend = db;
        let event = block_on(self.owner(&mut backend).complete(id, &mut gate))?;
        if let Err(e) = log.thin(doc, now(), &self.settings.thinning) {
            tracing::warn!(%e,"version retained; automatic release deferred");
        }
        Ok(event)
    }
    pub fn outstanding(&self) -> Result<Vec<Uuid>, String> {
        let log = self.journal()?;
        let mut db = &log.storage.db;
        block_on(self.owner(&mut db).requests())
    }
    /// `answered` limits the pass to one vault document whose saved state is now known.
    pub fn recover(
        &self,
        outstanding: Vec<Uuid>,
        answered: Option<(&Path, Hash)>,
    ) -> Result<Vec<(Uuid, PathBuf)>, String> {
        let log = self.journal()?;
        let mut db = &log.storage.db;
        let mut owner = self.owner(&mut db);
        let mut jobs = Vec::new();
        for id in outstanding {
            let Some(intent) = log.read::<Pending>(&format!("paths/{id}"))? else {
                continue;
            };
            if answered.is_some_and(|(place, _)| place != intent.path) {
                continue;
            }
            let mut state = block_on(owner.status(id))?;
            if state == State::Cancelled {
                block_on(owner.written(id, false))?;
                continue;
            }
            if matches!(state, State::Complete(_))
                && log
                    .read::<release::Released>(&format!("release/{id}"))?
                    .is_some()
            {
                log.release(id)?;
            }
            if matches!(state, State::AwaitWrite { .. }) {
                if !matches!(log.lookup(&intent.path),Ok(Some(current)) if current==intent.document)
                {
                    tracing::warn!(%id,"document lineage needs review before save recovery");
                    continue;
                }
                let observed = match draft::disk_digest(&intent.path) {
                    _ if vault::identity(&intent.path).is_some() => match answered {
                        Some((_, saved)) => Some(saved),
                        None => continue,
                    },
                    Ok(observed) => observed,
                    Err(e) => {
                        tracing::warn!(%e,"cannot reconcile document");
                        continue;
                    },
                };
                match block_on(owner.reconcile(id, observed)) {
                    Ok(value) => state = value,
                    Err(e) => {
                        tracing::warn!(%e,"document write needs review");
                        continue;
                    },
                }
            }
            if matches!(state, State::Ready | State::Staged(_) | State::Admitted(_)) {
                jobs.push((id, intent.path));
            }
        }
        Ok(jobs)
    }
    pub fn historical(&self, id: Uuid) -> Result<pandect::document::restore::Historical, String> {
        let log = self.journal()?;
        let signed = log.verified(id)?.ok_or("version missing")?;
        if log.released(&signed.event)? {
            return Err("version released".into());
        }
        let mut db = &log.storage.db;
        let mut owner = self.owner(&mut db);
        if block_on(owner.status(id))? != State::Complete(signed.event.root) {
            return Err("version pending".into());
        }
        let kept = block_on(owner.historical(signed.event.root))?;
        let capture = kept.capture();
        if capture.binding != signed.event.binding {
            return Err("version binding mismatch".into());
        }
        Ok(kept)
    }
    pub fn open(&self, id: Uuid) -> Result<(Vec<u8>, String), String> {
        let kept = self.historical(id)?;
        let capture = kept.capture();
        let bytes = capture.working.parts[&capture.working.entry].bytes.clone();
        let mut context = capture.context.export_rdf(Syntax::TriG)?;
        if let Some(facet) = capture
            .owned_facets
            .get(crate::note::FACET)
        {
            let value: serde_json::Value = serde_json::from_slice(&facet.bytes).map_err(err)?;
            context.push_str(&format!("# note.document: {value}\n"));
        }
        for evidence in capture.evidence.values() {
            let identity =
                serde_json::to_string(&(&evidence.extractor, &evidence.version)).map_err(err)?;
            context.push_str(&format!("# Retained {:?}: {identity}\n", evidence.kind));
            let output = &evidence.output;
            let inputs =
                serde_json::to_string(&evidence.inputs.keys().collect::<Vec<_>>()).map_err(err)?;
            context.push_str(&format!(
                "# Inputs: {inputs}; output: {} ({} bytes)\n",
                output.schema,
                output.bytes.len()
            ));
            if [
                "knot.evaluation-result/v1",
                "knot.include-result/v1",
                "knot.clip-resolution/v1",
                "turnstone.signature-check/v1",
            ]
            .iter()
            .any(|name| schema(name) == output.schema)
            {
                let recorded: serde_json::Value =
                    serde_json::from_slice(&output.bytes).map_err(err)?;
                context.push_str(&format!("# Recorded result: {recorded}\n"));
            }
        }
        Ok((bytes, context))
    }
}

impl Journal<'_> {
    pub fn keys(&self) -> &Keys {
        self.keys
    }
    pub(crate) fn read<T: DeserializeOwned>(&self, k: &str) -> Result<Option<T>, String> {
        let db =
            sporran::WalletSealedBackend::with_sealer(&self.storage.db, self.keys.bound.clone());
        block_on(db.get(k))
            .map_err(err)?
            .map(|bytes| serde_json::from_slice(&bytes).map_err(err))
            .transpose()
    }
    pub(crate) fn write(&self, k: &str, value: &impl Serialize) -> Result<(), String> {
        if !self.keys.live() {
            return Err(LOCKED.into());
        }
        let db =
            sporran::WalletSealedBackend::with_sealer(&self.storage.db, self.keys.bound.clone());
        block_on(db.put(k, &serde_json::to_vec(value).map_err(err)?)).map_err(err)
    }
    pub fn bind_edit(&mut self, path: &Path) -> Result<(), String> {
        let document = self.lookup(path)?.unwrap_or_else(Uuid::new_v4);
        self.associate(path, document, false)?;
        Ok(())
    }
    pub fn next(&self, document: Uuid) -> Result<(u64, BTreeSet<String>), String> {
        let generation = self
            .read::<u64>(&format!("generations/{document}"))?
            .unwrap_or_default();
        let heads = self.read::<BTreeSet<String>>(&format!("heads/{document}"))?;
        Ok((
            generation.checked_add(1).ok_or("generation overflow")?,
            heads.unwrap_or_default(),
        ))
    }
    pub fn reserve_save(&self, document: Uuid, id: Uuid) -> Result<(), String> {
        self.thin(document, now(), &self.keys.settings.thinning)?;
        let mut db = &self.storage.db;
        block_on(self.keys.owner(&mut db).reserve_save(id))?;
        Ok(())
    }
    pub fn prepare(
        &mut self,
        path: &Path,
        req: Request,
        capture: &pandect::document::Capture,
        write: Option<(Option<Hash>, Hash)>,
    ) -> Result<(), String> {
        let id = req.id;
        let document = capture.binding.document;
        let generation = capture.binding.generation;
        self.write(
            &format!("paths/{id}"),
            &Pending {
                path: path.into(),
                document,
                generation,
            },
        )?;
        let mut db = &self.storage.db;
        block_on(
            self.keys
                .owner(&mut db)
                .prepare(req, capture, write, |r, b| {
                    self.keys.live() && b.document == document && r.claimant == self.keys.scope()
                }),
        )?;
        self.write(&format!("generations/{document}"), &generation)?;
        self.associate(path, document, false)
    }
    pub(crate) fn verified(&self, id: Uuid) -> Result<Option<Signed>, String> {
        let Some(s) = self.read::<Signed>(&format!("events/{id}"))? else {
            return Ok(None);
        };
        let key = self
            .keys
            .root
            .derived_public_key(SALT)
            .map_err(err)?
            .to_bytes();
        let key = ed25519_dalek::VerifyingKey::from_bytes(&key).map_err(err)?;
        let signature = ed25519_dalek::Signature::from_slice(&s.signature).map_err(err)?;
        key.verify_strict(s.event.event()?.as_bytes(), &signature)
            .map_err(err)?;
        if s.event.request.id != id
            || s.event.request.claimant != self.keys.scope()
            || s.event.request.author != self.keys.author()
        {
            return Err("unexpected retention event".into());
        }
        Ok(Some(s))
    }
    pub fn versions(&self, path: &Path) -> Result<Vec<(String, String)>, String> {
        match self.lookup(path)? {
            Some(document) => self.versions_of(document),
            None => Ok(vec![]),
        }
    }
    pub fn versions_of(&self, document: Uuid) -> Result<Vec<(String, String)>, String> {
        let mut entries = Vec::new();
        let mut db = &self.storage.db;
        let owner = self.keys.owner(&mut db);
        for id in block_on(owner.requests())? {
            if let State::Complete(root) = block_on(owner.status(id))?
                && let Some(s) = self.verified(id)?
                && s.event.root == root
                && s.event.binding.document == document
                && !self.released(&s.event)?
            {
                let generation = s.event.binding.generation;
                entries.push((
                    generation,
                    id.to_string(),
                    format!("Version {generation} · {:?}", s.event.request.trigger),
                ));
            }
        }
        entries.sort_by(|a, b| b.cmp(a));
        Ok(entries
            .into_iter()
            .map(|(_, id, label)| (id, label))
            .collect())
    }
}

struct Gate<'a, 'b>(&'a Journal<'b>);
impl Admission for Gate<'_, '_> {
    fn admit_once(&mut self, event: &Retained) -> Result<(), String> {
        let j = self.0;
        let id = event.request.id;
        if !j.keys.live()
            || event.request.author != j.keys.author()
            || event.request.claimant != j.keys.scope()
            || event.request.authority != "turnstone.personal"
            || event.binding.domain != "turnstone.personal"
        {
            return Err("retention authority changed".into());
        }
        let hash = event.event()?;
        if let Some(existing) = j.verified(id)? {
            if existing.event != *event {
                return Err("conflicting retention event".into());
            }
        } else {
            let (_, sig) = j
                .keys
                .root
                .sign_derived(SALT, hash.as_bytes())
                .map_err(err)?;
            j.write(
                &format!("events/{id}"),
                &Signed {
                    event: event.clone(),
                    signature: sig.to_vec(),
                },
            )?;
            j.verified(id)?.ok_or("retention event missing")?;
        }
        let key = format!("heads/{}", event.binding.document);
        let mut heads = j.read::<BTreeSet<String>>(&key)?.unwrap_or_default();
        // A first version's parents belong to the document it was branched or copied from.
        let own = event.binding.generation > 1;
        for parent in event.request.parents.iter().filter(|_| own) {
            j.write(&format!("superseded/{parent}"), &true)?;
            heads.remove(parent);
        }
        let tip = hash.to_hex();
        if !j
            .read::<bool>(&format!("superseded/{tip}"))?
            .unwrap_or(false)
        {
            heads.insert(tip);
        }
        j.write(&key, &heads)
    }
}
