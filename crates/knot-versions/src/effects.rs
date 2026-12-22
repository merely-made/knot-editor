use super::*;
use knot_document::{KnotCheckpointEffectPartV1, KnotCheckpointEffectsV1};
use pandect::document::{Capture, Evidence, Kind, Part, Profile};

pub(super) type Outputs = BTreeMap<String, (Kind, Option<Evidence>)>;

/// One result this document could keep with its next manual version.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offered {
    pub id: String,
    pub label: String,
    pub usual: bool,
    pub chosen: bool,
}

pub(super) fn usual(profile: &Profile, kind: &Kind) -> bool {
    *kind != Kind::Incidental
        && !profile.exclude.contains(kind)
        && (profile.include.contains(kind) || profile.selected.contains(kind))
}

fn part(input: KnotCheckpointEffectPartV1) -> Part {
    Part {
        schema: schema(&input.schema),
        bytes: input.bytes,
    }
}

pub(super) fn gather(c: &Capture, effects: KnotCheckpointEffectsV1) -> Result<Outputs, String> {
    let mut outputs = Outputs::new();
    let lookups = effects
        .lexical
        .into_iter()
        .map(|(name, record)| (name, Kind::Lexical, Some(Ok(record))));
    for (name, kind, observed) in [
        ("knot.resolve".to_owned(), Kind::Inclusion, effects.resolved),
        ("knot.run".to_owned(), Kind::Computation, effects.computed),
    ]
    .into_iter()
    .chain(lookups)
    {
        let Some(result) = observed else { continue };
        let evidence = result
            .ok()
            .map(|record| {
                Ok::<_, String>(Evidence {
                    source: c.working.digest()?,
                    revision: c.context.scope().revision.clone(),
                    kind: kind.clone(),
                    extractor: record.extractor,
                    version: record.version,
                    settings: record.settings,
                    inputs: record
                        .inputs
                        .into_iter()
                        .map(|(key, value)| (key, part(value)))
                        .collect(),
                    output: part(record.output),
                })
            })
            .transpose()?;
        outputs.insert(name, (kind, evidence));
    }
    Ok(outputs)
}

pub(super) fn attach(
    c: &mut Capture,
    profile: &Profile,
    outputs: Outputs,
    extra: &BTreeSet<String>,
) -> Result<(), String> {
    c.evidence.extend(profile.select(outputs, extra)?);
    c.validate()
}

fn label(id: &str, kind: &Kind) -> String {
    let name = match kind {
        Kind::Resolution => "Cited passage",
        Kind::Verification => "Signature check",
        Kind::Computation => "Evaluated result",
        Kind::Inclusion => "Resolved include",
        Kind::Lexical => "Dictionary lookup",
        Kind::Incidental => "Incidental reading",
        Kind::Other(name) => name,
    };
    format!("{name} ({id})")
}

impl Versions {
    pub fn offered_evidence(
        &self,
        path: &Path,
        source: Snapshot,
    ) -> Result<Vec<Offered>, String> {
        let state = self.0.lock().map_err(err)?;
        let keys = state.keys.clone().ok_or(LOCKED)?;
        let graph = state.graph.as_ref().ok_or("Document graph unavailable")?;
        let journal = keys.journal()?;
        let document = journal.lookup(path)?.unwrap_or_else(Uuid::new_v4);
        let (generation, _) = journal.next(document)?;
        let (_, outputs) =
            self.observe(graph, &journal, document, generation, source, None)?;
        let extra = state.extra.get(path);
        Ok(outputs
            .into_iter()
            .filter(|(_, (kind, result))| *kind != Kind::Incidental && result.is_some())
            .map(|(id, (kind, _))| Offered {
                label: label(&id, &kind),
                usual: usual(&keys.settings.evidence, &kind),
                chosen: extra.is_some_and(|extra| extra.contains(&id)),
                id,
            })
            .collect())
    }

    pub fn choose_evidence(&self, path: &Path, id: &str, keep: bool) {
        let Ok(mut state) = self.0.lock() else { return };
        let chosen = state.extra.entry(path.to_owned()).or_default();
        if keep {
            chosen.insert(id.to_owned());
        } else {
            chosen.remove(id);
        }
    }

    /// Captures the draft with its context, and every eligible result beside it.
    /// `extra` limits the costlier producers to selected ones; `None` asks for all.
    #[allow(clippy::type_complexity)]
    pub(super) fn observe(
        &self,
        graph: &Projection,
        journal: &journal::Journal<'_>,
        document: Uuid,
        generation: u64,
        mut source: Snapshot,
        extra: Option<&BTreeSet<String>>,
    ) -> Result<((pandect::document::Capture, Option<Hash>, Hash), Outputs), String> {
        let keys = journal.keys();
        #[cfg(feature = "citations")]
        let address = source.address.clone();
        let effects = std::mem::take(&mut source.effects);
        let observed = graph.observe(keys, self.1, document, generation, source)?;
        #[allow(unused_mut)]
        let mut outputs = gather(&observed.0, effects)?;
        #[cfg(feature = "citations")]
        {
            let wanted = |kind: Kind, prefix: &str| {
                extra.is_none_or(|extra| {
                    usual(&keys.settings.evidence, &kind)
                        || extra.iter().any(|id| id.starts_with(prefix))
                })
            };
            let citations = wanted(Kind::Resolution, "citation/");
            let signatures = wanted(Kind::Verification, "signature/");
            if (citations || signatures)
                && let Some(root) = self.2.lock().map_err(err)?.as_deref()
            {
                let kept = citations::gather(root, &address, &observed.0)?;
                if signatures {
                    outputs.extend(signatures::gather(journal, &observed.0, &kept)?);
                }
                if citations {
                    outputs.extend(kept);
                }
            }
        }
        #[cfg(not(feature = "citations"))]
        let _ = extra;
        Ok((observed, outputs))
    }
}
