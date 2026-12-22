use super::effects::Outputs;
use super::*;
use pandect::document::{Capture, Evidence, Kind, Part};
use std::io::Read;

pub(super) fn gather(root: &Path, address: &str, c: &Capture) -> Result<Outputs, String> {
    let mut records = Outputs::new();
    let source = &c.working.parts[&c.working.entry].bytes;
    let Ok(text) = std::str::from_utf8(source) else {
        return Ok(records);
    };
    let index = knot_editor::KnotClipCitationIndex::new(root);
    let citations = index.citations(address, text)?;
    let digest = c.working.digest()?;
    let mut remaining = eidetic::bundle::BundleLimits::default().max_bytes;
    for (i, resolution) in citations.into_iter().enumerate() {
        let mut inputs = BTreeMap::new();
        for (n, artifact) in resolution.citation.evidence.iter().enumerate() {
            let hash = blake3::Hash::from_bytes(*artifact.portable_content().transport.as_bytes());
            remaining = remaining
                .checked_sub(artifact.byte_size)
                .ok_or("citation inputs exceed bundle limit")?;
            let path = root.join("blake3").join(hash.to_hex().to_string());
            let mut bytes = Vec::new();
            std::fs::File::open(path)
                .map_err(err)?
                .take(artifact.byte_size + 1)
                .read_to_end(&mut bytes)
                .map_err(err)?;
            artifact.verify_bytes(&bytes)?;
            inputs.insert(
                n.to_string(),
                Part {
                    schema: schema(&artifact.media_type),
                    bytes,
                },
            );
        }
        let recorded = serde_json::to_vec(&(&resolution.record, &resolution.range)).map_err(err)?;
        let result = Evidence {
            kind: Kind::Resolution,
            source: digest,
            revision: c.context.scope().revision.clone(),
            extractor: "knot.clip-citation".into(),
            version: "1".into(),
            settings: vec![],
            inputs,
            output: Part {
                schema: schema("knot.clip-resolution/v1"),
                bytes: recorded,
            },
        };
        records.insert(format!("citation/{i}"), (Kind::Resolution, Some(result)));
    }
    Ok(records)
}
