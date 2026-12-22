use super::*;
use pandect::document::{Capture, Part, disclose::Disclosure, restore::Historical};
use std::{fmt::Write as _, io::Write as _};

struct Reviewed<'a>(&'a Capture);
impl Disclosure for Reviewed<'_> {
    fn header(&self, binding: &Binding, scope: &Scope) -> bool {
        &self.0.binding == binding && self.0.context.scope() == scope
    }
    fn statement(&self, _: &oxrdf::Quad) -> bool {
        true
    }
    fn member(&self, _: &str, _: &Part) -> bool {
        true
    }
}

enum Output {
    Bytes(Vec<u8>),
    Context(eidetic::ManifestId),
}
struct Preview {
    text: String,
    output: Output,
    guard: String,
}

fn source_text(source: &Source) -> Result<&str, String> {
    if source.parts.len() != 1 || source.entry != "source" {
        return Err("Multipart document: export the complete selection instead".into());
    }
    std::str::from_utf8(&source.parts["source"].bytes).map_err(err)
}

fn show_part(text: &mut String, role: &str, part: &Part) -> Result<(), String> {
    let value = std::str::from_utf8(&part.bytes)
        .map_err(|_| format!("Cannot review binary {role} for disclosure"))?;
    writeln!(text, "{role} ({}) {value:?}", part.schema).map_err(err)
}

fn show_context(c: &Capture) -> Result<String, String> {
    let mut text = format!(
        "Exact public bundle. May include private paths and unsaved text. Anyone with the folder can read all contents.\nDocument: {:?}\nScope: {:?}\nEvidence profile: {:?}\n",
        c.binding,
        c.context.scope(),
        c.evidence_profile
    );
    writeln!(
        text,
        "Working source: {:?}\nSaved baseline:",
        source_text(&c.working)?
    )
    .map_err(err)?;
    match &c.baseline {
        Baseline::SameAsWorking => text.push_str("Same as working source\n"),
        Baseline::NeverSaved => text.push_str("Never saved\n"),
        Baseline::Distinct(s) => writeln!(text, "{:?}", source_text(s)?).map_err(err)?,
    }
    for (id, part) in c.owned_facets.iter().chain(c.assets.iter()) {
        show_part(&mut text, id, part)?;
    }
    for (id, item) in &c.evidence {
        let settings = std::str::from_utf8(&item.settings)
            .map_err(|_| "Cannot review binary interpretation settings")?;
        writeln!(
            text,
            "{id:?}: {:?}, {:?} {:?}, settings {settings:?}, revision {:?}, source {:?}",
            item.kind, item.extractor, item.version, item.revision, item.source
        )
        .map_err(err)?;
        for (role, part) in &item.inputs {
            show_part(&mut text, role, part)?;
        }
        show_part(&mut text, "Recorded output", &item.output)?;
    }
    writeln!(
        text,
        "Graphs: {:?}\n{}",
        c.context.graphs(),
        c.context.export_rdf(Syntax::TriG)?
    )
    .map_err(err)?;
    text.push_str(
        "Excluded: live document, journal, grants and keys. External dependencies: none.",
    );
    Ok(text)
}

struct Portable<'a>(&'a Capture);
impl Disclosure for Portable<'_> {
    fn header(&self, b: &Binding, s: &Scope) -> bool {
        Reviewed(self.0).header(b, s)
    }
    fn statement(&self, _: &oxrdf::Quad) -> bool {
        false
    }
    fn member(&self, role: &str, part: &Part) -> bool {
        match role {
            "working/source" => true,
            "facet/note.document" if part.schema == schema(crate::note::SCHEMA) => {
                let Ok(value) = serde_json::from_slice::<serde_json::Value>(&part.bytes) else {
                    return false;
                };
                value.as_object().is_some_and(|obj| obj.len() == 2)
                    && value["version"] == 1
                    && matches!(
                        value["format"].as_str(),
                        Some("text/markdown" | "text/djot")
                    )
            },
            _ => false,
        }
    }
}

fn preview(
    keys: &Keys,
    id: &str,
    version: &Historical,
    kind: &str,
    nonce: Uuid,
) -> Result<Preview, String> {
    let c = version.capture();
    let policy = Reviewed(c);
    let (text, output) = match kind {
        "file" => {
            let source = version.native(&policy)?;
            let body = source_text(&source)?;
            (
                format!(
                    "Export retained native file only ({}). Includes the kept working text, even if unsaved. Excludes separate baseline, facets, evidence and graph.\n{body}",
                    c.binding.format
                ),
                Output::Bytes(body.as_bytes().to_vec()),
            )
        },
        "trig" | "nquads" => {
            let syntax = if kind == "trig" {
                Syntax::TriG
            } else {
                Syntax::NQuads
            };
            let body = version.rdf(syntax, &policy)?;
            (
                format!(
                    "Export the entire retained RDF dataset, including attribution and any private file identifiers below. Excludes separate source, saved base, facets and evidence.\n{body}"
                ),
                Output::Bytes(body.into_bytes()),
            )
        },
        "portable" => {
            let reduced = version.portable_document(nonce, &Portable(c))?;
            let mut text = format!(
                "Reduced portable selection. New identity; source text and native note profile only. The text itself may contain private information.\nOmitted: original file identifiers, saved base, all {} graph statements and their attribution, {} interpretations and inputs, {} assets, {} dependencies, {} other facets, journal, grants and keys.\nSource: {:?}\n",
                c.context.quads().len(),
                c.evidence.len(),
                c.assets.len(),
                c.dependencies.len(),
                c.owned_facets.len() - reduced.owned_facets.len(),
                source_text(&reduced.working)?
            );
            for (name, part) in &reduced.owned_facets {
                show_part(&mut text, name, part)?;
            }
            let root = block_on(version.disclose_portable(
                nonce,
                &mut eidetic::MemoryBackend::default(),
                &Portable(c),
                &Reviewed(&reduced),
            ))?;
            (text, Output::Context(root))
        },
        "context" => {
            let text = show_context(c)?;
            let root = block_on(version.disclose(
                &mut eidetic::MemoryBackend::default(),
                BTreeMap::new(),
                &policy,
            ))?;
            (text, Output::Context(root))
        },
        _ => return Err("Unknown export selection".into()),
    };
    let digest = match &output {
        Output::Bytes(bytes) => Hash::of(bytes),
        Output::Context(root) => root.0,
    };
    let guard = Hash::of(
        &eidetic::pack::to_canonical(&(
            "turnstone.review-export/v1",
            keys.author(),
            keys.bound.epoch().ok_or(LOCKED)?,
            id,
            version.root(),
            kind,
            digest,
            Hash::of(text.as_bytes()),
        ))
        .map_err(err)?,
    )
    .to_hex();
    Ok(Preview {
        text,
        output,
        guard,
    })
}

fn group_selection(
    keys: &Keys,
    id: &str,
    destination: &str,
) -> Result<(Uuid, Hash, Vec<u8>, String, String), String> {
    if destination.trim().is_empty() {
        return Err("Select a Place and recipient".into());
    }
    let event = Uuid::parse_str(id).map_err(err)?;
    let version = keys.historical(event)?;
    let c = version.capture();
    let mut text = show_context(c)?
        .replacen("Exact public bundle.", "Exact group version.", 1)
        .replacen(
            "Anyone with the folder can read all contents.",
            "Authorized readers can see all included contents.",
            1,
        );
    writeln!(text, "\nPlace and recipient: {destination:?}").map_err(err)?;
    let (hash, bytes) = version.group_copy(&Reviewed(c))?;
    let guard = Hash::of(
        &eidetic::pack::to_canonical(&(
            "turnstone.review-group/v1",
            keys.author(),
            keys.bound.epoch().ok_or(LOCKED)?,
            event,
            version.root(),
            destination,
            hash,
            Hash::of(text.as_bytes()),
        ))
        .map_err(err)?,
    )
    .to_hex();
    Ok((event, hash, bytes, text, guard))
}

impl Versions {
    pub fn preview_group(
        &self,
        id: &str,
        destination: &str,
    ) -> Result<(String, String), String> {
        let state = self.0.lock().map_err(err)?;
        let keys = state.keys.as_ref().ok_or(LOCKED)?;
        let (_, _, _, text, guard) = group_selection(keys, id, destination)?;
        if !keys.live() {
            return Err(LOCKED.into());
        }
        Ok((text, guard))
    }
    pub fn group_copy(
        &self,
        id: &str,
        destination: &str,
        guard: &str,
    ) -> Result<(Uuid, Hash, Vec<u8>), String> {
        let state = self.0.lock().map_err(err)?;
        let keys = state.keys.as_ref().ok_or(LOCKED)?;
        let (event, digest, bytes, _, review) = group_selection(keys, id, destination)?;
        if !keys.live() || guard != review {
            return Err("Review this destination and version again".into());
        }
        Ok((event, digest, bytes))
    }

    pub(super) fn preview_disclosure(
        &self,
        id: &str,
        kind: &str,
    ) -> Result<(String, String), String> {
        let state = self.0.lock().map_err(err)?;
        let keys = state.keys.as_ref().ok_or(LOCKED)?;
        let version = keys.historical(id.parse().map_err(err)?)?;
        let nonce = Uuid::new_v4();
        let review = preview(keys, id, &version, kind, nonce)?;
        if !keys.live() {
            return Err(LOCKED.into());
        }
        Ok((review.text, format!("{nonce}:{}", review.guard)))
    }

    pub(super) fn disclose_to(
        &self,
        id: &str,
        path: &Path,
        kind: &str,
        guard: &str,
    ) -> Result<String, String> {
        let state = self.0.lock().map_err(err)?;
        let keys = state.keys.as_ref().ok_or(LOCKED)?;
        let version = keys.historical(id.parse().map_err(err)?)?;
        let (nonce, guard) = guard.split_once(':').ok_or("Invalid export review")?;
        let nonce = Uuid::parse_str(nonce).map_err(err)?;
        let review = preview(keys, id, &version, kind, nonce)?;
        if review.guard != guard {
            return Err("Export selection changed. Review it again.".into());
        }
        let _claim = keys.bound.claim().ok_or(LOCKED)?;
        match review.output {
            Output::Bytes(bytes) => {
                let mut out = std::fs::File::create_new(path).map_err(err)?;
                out.write_all(&bytes)
                    .and_then(|_| out.sync_all())
                    .map_err(err)?;
            },
            Output::Context(expected) => {
                std::fs::create_dir(path).map_err(err)?;
                let store = DirectoryBackend::open(path.join("members")).map_err(err)?;
                let root = if kind == "portable" {
                    let policy = Portable(version.capture());
                    let reduced = version.portable_document(nonce, &policy)?;
                    block_on(version.disclose_portable(
                        nonce,
                        &mut &store,
                        &policy,
                        &Reviewed(&reduced),
                    ))?
                } else {
                    block_on(version.disclose(
                        &mut &store,
                        BTreeMap::new(),
                        &Reviewed(version.capture()),
                    ))?
                };
                if root != expected {
                    return Err("Export differs from review".into());
                }
                let mut marker = std::fs::File::create_new(path.join("root")).map_err(err)?;
                writeln!(marker, "{}", root.0.to_hex())
                    .and_then(|_| marker.sync_all())
                    .map_err(err)?;
            },
        }
        Ok(format!("Exported to {}", path.display()))
    }
}
