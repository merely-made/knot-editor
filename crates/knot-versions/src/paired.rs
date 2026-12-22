use super::*;
use pandect::document::{
    Capture,
    review::{
        Applied, Proposal, Review,
        paired::{DraftEdit, GrantOffer, selected_decision},
        signed::{Actor, Audience},
    },
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Serialize, Deserialize)]
struct StoredGrant {
    offer: GrantOffer,
    revoked: bool,
}

#[derive(Clone, Serialize, Deserialize)]
struct Application {
    document: Uuid,
    receipt: Applied,
    draft: (String, Option<Vec<u8>>),
    applied: bool,
}

fn grant_slot(id: Uuid) -> String {
    format!("review-grant/v1/{id}")
}
fn application_slot(digest: Hash) -> String {
    format!("review-application/v1/{}", digest.to_hex())
}

fn owns(keys: &Keys, local: Actor) -> bool {
    local.device != [0; 32] && keys.scope() == CustodyScope::Persona(local.principal) && keys.live()
}

pub fn petition(
    bridge: &Versions,
    offer: &GrantOffer,
    local: Actor,
    draft: Source,
) -> Result<Proposal, String> {
    let keys = bridge.0.lock().map_err(err)?.keys.clone().ok_or(LOCKED)?;
    if !owns(&keys, local) {
        return Err("the current editor and resident belong to different profiles".into());
    }
    let proposal = offer.petition(keys.root.as_ref(), local.device, draft, None)?;
    let state = bridge.0.lock().map_err(err)?;
    if !state
        .keys
        .as_ref()
        .is_some_and(|active| Arc::ptr_eq(&keys.bound, &active.bound) && owns(active, local))
    {
        return Err(LOCKED.into());
    }
    Ok(proposal)
}

fn observed(
    keys: &Keys,
    graph: &Projection,
    tile: Option<Uuid>,
    log: &journal::Journal<'_>,
    path: &Path,
    live: Snapshot,
) -> Result<(Capture, String, Option<Hash>), String> {
    let document = log
        .lookup(path)?
        .ok_or("this file has no retained document identity")?;
    let (generation, _) = log.next(document)?;
    let saved_facets = live.saved_facets.as_deref().map(Hash::of);
    let (capture, saved, working) = graph.observe(keys, tile, document, generation, live)?;
    let disk = vault::saved(path, saved)?;
    let basis = eidetic::pack::to_canonical(&(
        "turnstone.paired-draft/v1",
        &capture.binding,
        working,
        saved.as_slice(),
        disk.as_slice(),
        &capture.owned_facets,
        saved_facets.as_slice(),
    ))
    .map_err(err)?;
    Ok((capture, Hash::of(&basis).to_hex(), disk))
}

pub fn grant(
    bridge: &Versions,
    path: &Path,
    live: Snapshot,
    audience: Audience,
    local: Actor,
    petitioner: [u8; 32],
) -> Result<GrantOffer, String> {
    let state = bridge.0.lock().map_err(err)?;
    let keys = state.keys.as_ref().ok_or(LOCKED)?;
    if !owns(keys, local) || petitioner == local.principal || petitioner == [0; 32] {
        return Err("a draft review grant must name another authenticated principal".into());
    }
    let graph = state.graph.as_ref().ok_or("Document graph unavailable")?;
    let mut log = keys.journal()?;
    log.bind_edit(path)?;
    let (capture, revision, _) = observed(keys, graph, bridge.1, &log, path, live)?;
    let offer = GrantOffer {
        id: Uuid::new_v4(),
        audience: audience.0,
        owner: local,
        petitioner,
        document: capture.binding.document,
        revision,
    };
    log.write(
        &grant_slot(offer.id),
        &StoredGrant {
            offer: offer.clone(),
            revoked: false,
        },
    )?;
    Ok(offer)
}

pub fn revoke(bridge: &Versions, id: Uuid) -> Result<(), String> {
    let state = bridge.0.lock().map_err(err)?;
    let keys = state.keys.as_ref().ok_or(LOCKED)?;
    let log = keys.journal()?;
    let slot = grant_slot(id);
    let mut grant: StoredGrant = log.read(&slot)?.ok_or("review grant unavailable")?;
    grant.revoked = true;
    log.write(&slot, &grant)
}

fn prepare_draft(
    edit: &DraftEdit,
    current: &Capture,
    override_bytes: Option<Vec<u8>>,
) -> Result<(String, Option<Vec<u8>>), String> {
    if edit.source.entry != current.working.entry || edit.source.parts.len() != 1 {
        return Err("this document editor requires one native source entry".into());
    }
    let part = &edit.source.parts[&edit.source.entry];
    if part.schema != current.working.parts[&current.working.entry].schema {
        return Err("the proposal changes the native file format".into());
    }
    let text = String::from_utf8(part.bytes.clone()).map_err(err)?;
    let facets = match &edit.facets {
        Some(facets) if *facets != current.owned_facets => {
            draft::profile(facets)?;
            Some(serde_json::to_vec(&(1u8, current.binding.document, facets)).map_err(err)?)
        },
        _ => override_bytes,
    };
    Ok((text, facets))
}

fn check_grant(
    log: &journal::Journal<'_>,
    proposal: &Proposal,
    revision: String,
    audience: Audience,
    local: Actor,
) -> Result<(), String> {
    let actor = proposal.authenticate(audience)?;
    let id = proposal.grant.parse().map_err(err)?;
    let granted: StoredGrant = log
        .read(&grant_slot(id))?
        .ok_or("the owner has not granted this proposal")?;
    if granted.revoked
        || granted.offer
            != (GrantOffer {
                id,
                audience: audience.0,
                owner: local,
                petitioner: actor.principal,
                document: proposal.document,
                revision: proposal.revision.clone(),
            })
        || proposal.revision != revision
    {
        return Err("the proposal grant or guarded draft revision is no longer current".into());
    }
    Ok(())
}

pub fn compare(
    bridge: &Versions,
    path: &Path,
    live: Snapshot,
    review: &Review,
    audience: Audience,
    local: Actor,
) -> Result<(String, bool), String> {
    let state = bridge.0.lock().map_err(err)?;
    let keys = state.keys.as_ref().ok_or(LOCKED)?;
    if !owns(keys, local) {
        return Err("only the document owner can compare the current draft".into());
    }
    selected_decision(review, local)?;
    let log = keys.journal()?;
    let proposal = review.proposal();
    if log.lookup(path)? != Some(proposal.document) {
        return Err("this tile is not the proposed document".into());
    }
    let graph = state.graph.as_ref().ok_or("Document graph unavailable")?;
    let prior_facets = live.draft_facets.clone();
    let source = String::from_utf8(live.working.clone()).map_err(err)?;
    let (capture, revision, _) = observed(keys, graph, bridge.1, &log, path, live)?;
    check_grant(&log, proposal, revision, audience, local)?;
    let (_, changed_facets) =
        prepare_draft(&proposal.draft_edit()?, &capture, prior_facets.clone())?;
    Ok((source, changed_facets != prior_facets))
}

pub fn receipt(
    bridge: &Versions,
    path: &Path,
    review: &Review,
    local: Actor,
) -> Result<Applied, String> {
    let state = bridge.0.lock().map_err(err)?;
    let keys = state.keys.as_ref().ok_or(LOCKED)?;
    let proposal = review.proposal();
    if proposal.draft_edit()?.owner != local || !owns(keys, local) {
        return Err("not the owning device".into());
    }
    let log = keys.journal()?;
    if log.lookup(path)? != Some(proposal.document) {
        return Err("this tile is not the proposed document".into());
    }
    let digest = proposal.digest()?;
    let record: Application = log
        .read(&application_slot(digest))?
        .ok_or("no local edit receipt to resend")?;
    if !record.applied || record.document != proposal.document || record.receipt.proposal != digest
    {
        return Err("the exact local edit has not been confirmed".into());
    }
    Ok(record.receipt)
}

pub fn apply(
    bridge: &Versions,
    path: &Path,
    live: Snapshot,
    review: &Review,
    audience: Audience,
    local: Actor,
    materialize: impl FnOnce(String, Option<Vec<u8>>) -> Result<(), String>,
) -> Result<Applied, String> {
    let state = bridge.0.lock().map_err(err)?;
    let keys = state.keys.as_ref().ok_or(LOCKED)?;
    let proposal = review.proposal();
    let edit = proposal.draft_edit()?;
    if edit.owner != local || !owns(keys, local) {
        return Err("only the owning device can apply this proposal".into());
    }
    let log = keys.journal()?;
    if log.lookup(path)? != Some(proposal.document) {
        return Err("this tile is not the proposed document".into());
    }
    let digest = proposal.digest()?;
    let slot = application_slot(digest);
    let prior: Option<Application> = log.read(&slot)?;
    if let Some(prior) = &prior {
        if prior.document != proposal.document || prior.receipt.proposal != digest {
            return Err("retained application addresses another proposal".into());
        }
        if prior.applied {
            return Ok(prior.receipt.clone());
        }
    }
    if let Some(remote) = review.receipts().next() {
        return Err(format!(
            "the review already has an application {}",
            remote.operation
        ));
    }
    let (decision, _) = selected_decision(review, local)?;
    let graph = state.graph.as_ref().ok_or("Document graph unavailable")?;
    let override_bytes = live.draft_facets.clone();
    let (current, revision, disk) = observed(keys, graph, bridge.1, &log, path, live)?;
    check_grant(&log, proposal, revision, audience, local)?;
    let draft = prepare_draft(&edit, &current, override_bytes)?;
    let mut application = if let Some(mut prior) = prior {
        if prior.draft != draft {
            return Err("the pending draft does not match the approved change".into());
        }
        prior.receipt.decision = decision.into();
        prior
    } else {
        let operation = Hash::of(
            &eidetic::pack::to_canonical(&(
                "turnstone.review-application/v1",
                digest,
                local,
                &current.binding,
            ))
            .map_err(err)?,
        );
        Application {
            document: proposal.document,
            receipt: Applied {
                proposal: digest,
                decision: decision.into(),
                operation,
            },
            draft,
            applied: false,
        }
    };
    log.write(&slot, &application)?;
    if !keys.live() {
        return Err(LOCKED.into());
    }
    if vault::saved(path, disk)? != disk {
        return Err("the file changed while preparing the proposed edit".into());
    }
    let (text, facets) = application.draft.clone();
    materialize(text, facets)?;
    application.applied = true;
    log.write(&slot, &application)?;
    Ok(application.receipt)
}

#[cfg(test)]
#[path = "paired_tests.rs"]
mod tests;
