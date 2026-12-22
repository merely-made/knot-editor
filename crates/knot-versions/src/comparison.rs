use super::*;
use std::fmt::Write;

impl Versions {
    pub(super) fn review(
        &self,
        id: &str,
        path: &Path,
        source: Snapshot,
    ) -> Result<(String, Option<String>), String> {
        let state = self.0.lock().map_err(err)?;
        let keys = state.keys.as_ref().ok_or(LOCKED)?;
        let graph = state.graph.as_ref().ok_or("Document graph unavailable")?;
        let version = keys.historical(id.parse().map_err(err)?)?;
        let journal = keys.journal()?;
        let document = journal.lookup(path)?.ok_or("Missing document binding")?;
        let (generation, _) = journal.next(document)?;
        let facets = source.draft_facets.clone();
        let (live, base, working) = graph.observe(keys, self.1, document, generation, source)?;
        let disk = vault::saved(path, base)?;
        let diff = version.compare(&live, disk)?;
        let ticket = draft::ticket(keys, id, &diff.expected, facets.as_deref())?;
        let kept = version.capture();
        let before = &kept.working.parts[&kept.working.entry].bytes;
        let after = &live.working.parts[&live.working.entry].bytes;
        let change = |different| if different { "changed" } else { "same" };
        let disk_state = if disk.is_none() {
            "missing"
        } else if disk == base {
            "matches saved base"
        } else if disk == Some(working) {
            "matches draft"
        } else {
            "externally changed"
        };
        let mut text = format!(
            "Kept → live\nDraft: {} ({} → {} bytes)\nSaved base: {}\nDisk: {}\nDocument facets: {}\nAssets: {}",
            change(diff.source_changed),
            before.len(),
            after.len(),
            change(diff.baseline_changed),
            disk_state,
            change(diff.facets_changed),
            change(diff.assets_changed)
        );
        if diff.facets_changed {
            for (label, facets) in [("Kept", &kept.owned_facets), ("Draft", &live.owned_facets)] {
                let profile = draft::profile(facets)?;
                write!(
                    text,
                    "\n{label} note profile: {}",
                    profile.map_or_else(|| "absent".into(), |p| p.to_string())
                )
                .map_err(err)?;
            }
        }
        if before != after {
            let offset = before.iter().zip(after).take_while(|(a, b)| a == b).count();
            let line = 1 + before[..offset].iter().filter(|b| **b == b'\n').count();
            write!(text, "\nFirst difference: line {line}, byte {}", offset + 1).map_err(err)?;
        }
        for (label, quads) in [
            ("Only in kept context", diff.historical_only),
            ("Only in live context", diff.live_only),
        ] {
            write!(text, "\n{label}: {}", quads.len()).map_err(err)?;
            for q in quads {
                write!(text, "\n{q} .").map_err(err)?;
            }
        }
        if !keys.live() {
            return Err(LOCKED.into());
        }
        let supported = draft::supported(kept, &live);
        if let Err(reason) = &supported {
            write!(text, "\nRestore unavailable: {reason}").map_err(err)?;
        }
        Ok((text, supported.ok().map(|()| ticket)))
    }
}
