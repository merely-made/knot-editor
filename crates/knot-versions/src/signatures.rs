use super::effects::Outputs;
use super::*;
use pandect::document::{Capture, Evidence, Kind, Part};
use serde::{Deserialize, Serialize};

const LIMIT: usize = 64;

/// A successful signature check of one retained page, with the inputs it used.
#[derive(Clone, Serialize, Deserialize)]
pub struct Receipt {
    pub page: Hash,
    pub address: String,
    pub block: u64,
    pub controller: String,
    pub controller_document: String,
    pub method: String,
    pub issuer: Option<String>,
    pub contexts: serde_json::Value,
    pub checked_at_ms: u64,
}

fn key(page: Hash) -> String {
    format!("signature-checks/{}", page.to_hex())
}

impl Versions {
    pub fn signature_checked(&self, receipt: &Receipt) -> Result<(), String> {
        let keys = self.0.lock().map_err(err)?.keys.clone().ok_or(LOCKED)?;
        let journal = keys.journal()?;
        let mut kept: Vec<Receipt> = journal.read(&key(receipt.page))?.unwrap_or_default();
        kept.retain(|r| r.block != receipt.block);
        if kept.len() >= LIMIT {
            return Err("This page has too many signature checks to keep".into());
        }
        kept.push(receipt.clone());
        journal.write(&key(receipt.page), &kept)
    }
}

/// Checks already made of the pages this document cites. Nothing is verified again here.
pub(super) fn gather(
    journal: &journal::Journal<'_>,
    c: &Capture,
    citations: &Outputs,
) -> Result<Outputs, String> {
    let mut outputs = Outputs::new();
    let mut seen = BTreeSet::new();
    let cited = citations.values().filter_map(|(_, e)| e.as_ref());
    for page in cited.flat_map(|e| e.inputs.values()) {
        let hash = Hash::of(&page.bytes);
        if !seen.insert(hash.to_hex()) {
            continue;
        }
        let receipts: Vec<Receipt> = journal.read(&key(hash))?.unwrap_or_default();
        for receipt in receipts {
            let contexts = serde_json::to_vec(&receipt.contexts).map_err(err)?;
            let json = |bytes| Part {
                schema: schema("application/json"),
                bytes,
            };
            let verdict = serde_json::json!({
                "verified": true,
                "address": receipt.address,
                "block": receipt.block,
                "controller": receipt.controller,
                "method": receipt.method,
                "issuer": receipt.issuer,
                "checked_at_ms": receipt.checked_at_ms,
            });
            let evidence = Evidence {
                kind: Kind::Verification,
                source: c.working.digest()?,
                revision: c.context.scope().revision.clone(),
                extractor: "mere.eddsa-rdfc-2022".into(),
                version: "1".into(),
                settings: vec![],
                inputs: BTreeMap::from([
                    ("page".to_owned(), page.clone()),
                    (
                        "controller".to_owned(),
                        json(receipt.controller_document.into_bytes()),
                    ),
                    ("contexts".to_owned(), json(contexts)),
                ]),
                output: Part {
                    schema: schema("turnstone.signature-check/v1"),
                    bytes: serde_json::to_vec(&verdict).map_err(err)?,
                },
            };
            outputs.insert(
                format!("signature/{}", outputs.len()),
                (Kind::Verification, Some(evidence)),
            );
        }
    }
    Ok(outputs)
}
