//! Versions kept on the person's other devices, admitted here under the same signed event.
use super::*;
use pandect::document::history::{Contents, Kept, Released, file_name};

pub(super) const RECEIVED: &str = "bindings/received";

/// A history kept elsewhere that no file on this device has joined.
#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Received {
    pub name: String,
    pub seen: Hash,
    pub generation: u64,
}

impl Keys {
    fn signed_by_owner(&self, message: &[u8], signature: &[u8]) -> Result<(), String> {
        let key = self.root.derived_public_key(SALT).map_err(err)?.to_bytes();
        let key = ed25519_dalek::VerifyingKey::from_bytes(&key).map_err(err)?;
        let signature = ed25519_dalek::Signature::from_slice(signature).map_err(err)?;
        key.verify_strict(message, &signature).map_err(err)
    }

    pub fn check_kept(&self, kept: &Kept) -> Result<Hash, String> {
        let event = kept.event.event()?;
        self.signed_by_owner(event.as_bytes(), &kept.signature)?;
        Ok(event)
    }

    pub fn check_release(&self, release: &Released) -> Result<(), String> {
        self.signed_by_owner(&Released::message(release.retained)?, &release.signature)
    }

    /// Admits a complete version kept on another device.
    pub fn adopt(&self, kept: &Kept, contents: &Contents, parts: Parts) -> Result<(), String> {
        self.check_kept(kept)?;
        let log = self.journal()?;
        let binding = &kept.event.binding;
        let mut db = &log.storage.db;
        block_on(self.owner(&mut db).adopt(
            &kept.event,
            parts,
            contents.dependencies.clone(),
            &mut Gate(&log),
        ))?;
        let key = format!("generations/{}", binding.document);
        let held = log.read::<u64>(&key)?.unwrap_or_default();
        log.write(&key, &held.max(binding.generation))?;
        log.note_received(kept.event.request.id, binding)
    }
}

pub(crate) type Parts = BTreeMap<String, pandect::document::Part>;

impl Journal<'_> {
    fn note_received(&self, id: Uuid, binding: &Binding) -> Result<(), String> {
        let mut received: BTreeMap<Uuid, Received> = self.read(RECEIVED)?.unwrap_or_default();
        if received
            .get(&binding.document)
            .is_some_and(|old| old.generation > binding.generation)
        {
            return Ok(());
        }
        let signed = self.verified(id)?.ok_or("retention event missing")?;
        let mut db = &self.storage.db;
        let capture = block_on(self.keys.owner(&mut db).open(signed.event.root))?;
        let address = &capture.context.scope().selection;
        if vault::place(address).is_some() {
            return Ok(());
        }
        let name = url::Url::parse(address)
            .ok()
            .and_then(|url| {
                let last = file_name(url.path())?.to_owned();
                percent_encoding::percent_decode_str(&last)
                    .decode_utf8()
                    .ok()
                    .map(|name| name.into_owned())
            })
            .filter(|name| !name.contains(['/', '\\', ':']) && name != "..")
            .unwrap_or_else(|| "document".into());
        received.insert(
            binding.document,
            Received {
                name,
                seen: Hash::of(&capture.working.parts[&capture.working.entry].bytes),
                generation: binding.generation,
            },
        );
        self.write(RECEIVED, &received)
    }

    /// Every complete version held here, with its owner's signature.
    pub fn held(&self) -> Result<Vec<Kept>, String> {
        let mut db = &self.storage.db;
        let owner = self.keys.owner(&mut db);
        let mut held = Vec::new();
        for id in block_on(owner.requests())? {
            if let State::Complete(root) = block_on(owner.status(id))?
                && let Some(signed) = self.verified(id)?
                && signed.event.root == root
            {
                held.push(Kept {
                    event: signed.event,
                    signature: signed.signature,
                });
            }
        }
        Ok(held)
    }

    pub fn release_of(&self, kept: &Kept) -> Result<Option<Released>, String> {
        if !self.released(&kept.event)? {
            return Ok(None);
        }
        self.read(&format!("release/{}", kept.event.request.id))
    }

    pub fn members(&self, kept: &Kept) -> Result<(Parts, Contents), String> {
        let mut db = &self.storage.db;
        let (parts, dependencies) =
            block_on(self.keys.owner(&mut db).members(kept.event.root))?;
        let contents = Contents::describe(&parts, dependencies);
        Ok((parts, contents))
    }
}
