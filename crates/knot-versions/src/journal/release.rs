use super::*;
use eidetic::custody::holds;
use pandect::document::policy::{Claim, Thinning};
pub(super) use pandect::document::history::Released;

impl Journal<'_> {
    pub(crate) fn release(&self, id: Uuid) -> Result<(), String> {
        let event = self.verified(id)?.ok_or("unknown claim")?.event;
        let mut db = &self.storage.db;
        if block_on(self.keys.owner(&mut db).status(id))? != State::Complete(event.root) {
            return Err("pending claim".into());
        }
        if !self.released(&event)? {
            let retained = event.event()?;
            let signature =
                machine::sign(self.keys.root.as_ref(), &Released::message(retained)?)?;
            self.write(
                &format!("release/{id}"),
                &Released {
                    request: id,
                    retained,
                    signature,
                },
            )?;
        }
        if !self.released(&event)? {
            return Err("release acknowledgement lost".into());
        }
        let retained = event.event()?;
        block_on(holds::release_claim(
            &self.storage.db,
            self.keys.scope(),
            event.request.claimant,
            retained,
            Hash::of(&Released::message(retained)?),
        ))
        .map_err(err)?;
        block_on(holds::collect_released(
            &self.storage.db,
            self.keys.scope(),
            &[],
        ))
        .map_err(err)?;
        Ok(())
    }
    pub(super) fn released(&self, event: &Retained) -> Result<bool, String> {
        let id = event.request.id;
        let Some(release) = self.read::<Released>(&format!("release/{id}"))? else {
            return Ok(false);
        };
        if release.request != id
            || release.retained != event.event()?
            || event.request.claimant != self.keys.scope()
        {
            return Err("release outside claim authority".into());
        }
        let message = Released::message(release.retained)?;
        machine::check(self.keys.root.as_ref(), &message, &release.signature)?;
        Ok(true)
    }
    pub(super) fn thin(&self, doc: Uuid, at: u64, policy: &Thinning) -> Result<(), String> {
        let mut db = &self.storage.db;
        let owner = self.keys.owner(&mut db);
        let mut claims = Vec::new();
        let mut ids = BTreeMap::new();
        for id in block_on(owner.requests())? {
            if let State::Complete(root) = block_on(owner.status(id))?
                && let Some(signed) = self.verified(id)?
                && signed.event.binding.document == doc
                && signed.event.root == root
                && !self.released(&signed.event)?
            {
                let event = signed.event;
                let hash = event.event()?.to_hex();
                ids.insert(hash.clone(), id);
                claims.push(Claim {
                    domain: event.binding.domain,
                    document: doc,
                    claimant: self.keys.author(),
                    event: hash,
                    root,
                    at_ms: event.request.at_ms,
                    trigger: event.request.trigger,
                });
            }
        }
        for key in policy.releases(at, &claims)? {
            self.release(ids[&key])?;
        }
        Ok(())
    }
}
