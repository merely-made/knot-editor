//! Copy a verified saved note between this persona's already-open histories.
//! The caller sees the item label and dependency list, never the vault key,
//! source bytes, live editor contents or another app's writer grant.
use crate::{
    KNOT_APP_ID, KnotDocumentProjection, KnotSettings, PersonalVaultKeys,
    StartupUnlockedPersonalVault as Vault, VaultDocument, declaration::app_declaration,
    knot_settings_path,
};
use domain_store::imports::{self, Check, Confirmed, Item, Location, Owner, Pair, Plan};
use ostiary::app_admission::configured_app_endpoint;
use personae::PersonaId;
use std::path::{Path, PathBuf};
use uuid::Uuid;

const CHANGED: &str = "This notebook changed. Review the saved note again.";

/// Register with the admitted local resident. The returned handle belongs to
/// the open application, not to the notebook or an individual editor.
///
/// # Errors
/// The background owner could not start.
pub fn serve(root: &Path, persona: PersonaId, limit: u64) -> Result<imports::Service, String> {
    imports::serve(
        configured_app_endpoint(),
        KNOT_APP_ID,
        app_declaration(),
        owner(root, persona, limit, |location| {
            PersonalVaultKeys::from_djinn_in(location.persona, None, location.home)
        }),
    )
}

/// Use the owner's existing custody provider. Each read and installation
/// gets keys for the selected home only; a refusal never falls back.
pub fn owner(
    root: &Path,
    persona: PersonaId,
    limit: u64,
    keys: impl Fn(Location) -> Result<PersonalVaultKeys, String> + Send + 'static,
) -> impl Owner {
    Notes {
        root: root.to_path_buf(),
        persona,
        limit,
        keys,
    }
}

struct Notes<F> {
    persona: PersonaId,
    root: PathBuf,
    limit: u64,
    keys: F,
}

fn item(d: &VaultDocument) -> Item {
    let title = d.title.split_whitespace().collect::<Vec<_>>().join(" ");
    Item {
        key: d.id.clone(),
        title: if title.is_empty() {
            "Untitled note".into()
        } else {
            title
        },
    }
}

fn fingerprint(value: &impl serde::Serialize) -> Result<String, String> {
    serde_json::to_vec(value)
        .map(|bytes| blake3::hash(&bytes).to_hex().to_string())
        .map_err(|e| e.to_string())
}

fn checked(vault: &Vault) -> Result<KnotDocumentProjection, String> {
    let view = vault.relation_projection()?;
    if !view.pending.is_empty() {
        return Err("Wait for missing note operations before importing.".into());
    }
    Ok(view)
}

impl<F: Fn(Location) -> Result<PersonalVaultKeys, String>> Notes<F> {
    fn existing(&self, l: Location) -> Result<Vault, String> {
        if l.persona != self.persona {
            return Err(CHANGED.into());
        }
        Vault::open_existing_in(&self.root, l.persona, l.home, || (self.keys)(l))
    }

    fn prepare(
        &self,
        pair: Pair,
        key: &str,
        selected: &[String],
    ) -> Result<(Plan, VaultDocument, Vault), String> {
        if pair.source == pair.destination || !selected.is_empty() {
            return Err(CHANGED.into());
        }
        let source = self.existing(pair.source)?;
        let destination = self.existing(pair.destination)?;
        if source.store().space_id() == destination.store().space_id() {
            return Err(CHANGED.into());
        }
        let from = checked(&source)?;
        let to = checked(&destination)?;
        if from.conflicts.iter().any(|conflict| conflict.id == key) {
            return Err("Resolve this note in Knot before importing it.".into());
        }
        let head = from.document_heads.get(key).ok_or(CHANGED)?;
        let original = from
            .documents
            .into_iter()
            .find(|d| d.id == key)
            .ok_or(CHANGED)?;
        if original.body.len() as u64 > self.limit {
            return Err("The saved note exceeds the receiving notebook's byte limit.".into());
        }
        let mut required = vec![
            format!(
                "Saved title and {} bytes of {}. Embedded text and addresses travel unchanged.",
                original.body.len(),
                original.media_type
            ),
            "Signed history, drafts, grants and separate evidence stay in the original notebook."
                .into(),
        ];
        let settings = KnotSettings::load(&knot_settings_path(&self.root, self.persona))
            .map_err(|e| e.to_string())?;
        if let Some(sync) = &settings.sync
            && (pair.destination.is_personal() || pair.source.is_personal())
        {
            if sync.listed && pair.destination.is_personal() {
                return Err("Knot cannot establish the destination's live device list. Copying here is unavailable.".into());
            }
            let writers = sync.paired_writer_keys().map_err(|e| e.to_string())?;
            let carriers = sync.paired_carrier_keys().map_err(|e| e.to_string())?;
            let side = if pair.destination.is_personal() {
                "Destination"
            } else {
                "Source"
            };
            required.push(format!("{side} · personal notebook: {} paired writers, {} carriers. Other notebook is local.", writers.len(), carriers.len()));
            if pair.destination.is_personal() && (!writers.is_empty() || !carriers.is_empty()) {
                required.push("Wider access: the destination has paired Knot devices.".into());
            }
            for writer in &sync.paired_writers {
                required.push(format!("Paired Knot writer: {}", writer.key));
            }
            for carrier in &sync.paired_carriers {
                required.push(format!("Paired Knot carrier: {}", carrier.key));
            }
        }
        let version = fingerprint(&(head, &original))?;
        let destination_guard = fingerprint(&(
            destination.store().space_id(),
            to.document_heads,
            to.conflicts,
            settings,
        ))?;
        Ok((
            Plan {
                item: item(&original),
                version,
                destination: destination_guard,
                required,
                optional: vec![],
                selected: vec![],
                source_node: None,
            },
            original,
            destination,
        ))
    }
}

impl<F: Fn(Location) -> Result<PersonalVaultKeys, String> + Send + 'static> Owner for Notes<F> {
    fn catalog(&mut self, pair: Pair) -> Result<Vec<Item>, String> {
        let _ = checked(&self.existing(pair.destination)?)?;
        let source = checked(&self.existing(pair.source)?)?;
        Ok(source
            .documents
            .iter()
            .filter(|d| source.document_heads.contains_key(&d.id))
            .map(item)
            .collect())
    }
    fn plan(&mut self, pair: Pair, key: &str, selected: &[String]) -> Result<Plan, String> {
        self.prepare(pair, key, selected).map(|v| v.0)
    }
    fn install(&mut self, pair: Pair, plan: &Plan, check: Check) -> Result<Confirmed, String> {
        let (current, mut copy, destination) =
            self.prepare(pair, &plan.item.key, &plan.selected)?;
        if current != *plan {
            return Err(CHANGED.into());
        }
        copy.id = Uuid::new_v4().to_string();
        check()?;
        let (latest, _, _) = self.prepare(pair, &plan.item.key, &plan.selected)?;
        if latest != current {
            return Err(CHANGED.into());
        }
        check()?;
        destination
            .author_document(copy.clone())
            .map_err(|why| format!("Note save not confirmed. Check the notebook: {why}"))?;
        let again = checked(&destination)
            .map_err(|_| "Note written. Reopen the destination before copying again.")?;
        if !again.document_heads.contains_key(&copy.id) || !again.documents.contains(&copy) {
            return Err("Could not confirm the saved note. Inspect the destination.".into());
        }
        Ok(Confirmed {
            key: copy.id.clone(),
            node: None,
        })
    }
}
