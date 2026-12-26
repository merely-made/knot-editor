//! A machine signs what it keeps with its own key, and others check that key against the person's list.
use crate::{SIGNING_LABEL, SIGNING_SALT, custody::Root, err};
use insigne::document::{Role, device::DeviceDocument, persona::PersonaDocument};
use serde::{Deserialize, Serialize};

/// The length of a signature by the main key, which names no signer.
const MAIN: usize = 64;

/// A machine's signature and the document that names its key.
/// It stands where a main-key signature's 64 bytes would, and is always longer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MachineSignature {
    pub signer: [u8; 32],
    #[serde(with = "serde_bytes")]
    pub signature: Vec<u8>,
    pub device: String,
}

impl MachineSignature {
    fn read(bytes: &[u8]) -> Result<Option<Self>, String> {
        (bytes.len() != MAIN)
            .then(|| eidetic::pack::from_canonical(bytes).map_err(err))
            .transpose()
    }

    fn listed(&self, list: &PersonaDocument) -> Result<(), String> {
        let device = DeviceDocument::parse_signed(list, &self.device).map_err(err)?;
        match device.document().keys(Role::Author).get(SIGNING_LABEL) == Some(&self.signer) {
            true => Ok(()),
            false => Err("the machine's document does not name the key that signed".into()),
        }
    }
}

/// This machine's document in `held`, if it lists `author` for kept versions.
pub fn device_document(persona: &str, held: &[String], author: &[u8; 32]) -> Option<String> {
    let list = PersonaDocument::parse_signed(persona).ok()?;
    held.iter()
        .find(|text| {
            DeviceDocument::parse_signed(list.document(), text).is_ok_and(|device| {
                device.document().keys(Role::Author).get(SIGNING_LABEL) == Some(author)
            })
        })
        .cloned()
}

/// Signs as this machine. The main key signs only where custody holds it and gives no machine key.
pub(crate) fn sign(root: &dyn Root, message: &[u8]) -> Result<Vec<u8>, String> {
    sign_as_machine(root, message).or_else(|refused| {
        let (_, signature) = root
            .sign_derived(SIGNING_SALT.as_bytes(), message)
            .map_err(|_| refused.clone())?;
        tracing::warn!(%refused, "kept with the main key, which other machines cannot check");
        Ok(signature.to_vec())
    })
}

fn sign_as_machine(root: &dyn Root, message: &[u8]) -> Result<Vec<u8>, String> {
    eidetic::pack::to_canonical(&root.sign_as_machine(message)?).map_err(err)
}

/// The same signature, or this machine's own in place of one only the main key's holder can check.
pub(crate) fn portable(root: &dyn Root, message: &[u8], signature: Vec<u8>) -> Vec<u8> {
    match signature.len() {
        MAIN => sign_as_machine(root, message).unwrap_or(signature),
        _ => signature,
    }
}

/// Checks who signed. Whether that machine is still listed is asked once, on arrival.
pub(crate) fn check(root: &dyn Root, message: &[u8], signature: &[u8]) -> Result<(), String> {
    match MachineSignature::read(signature)? {
        Some(made) => verify(&made.signer, message, &made.signature),
        None => {
            let key = root.derived_public_key(SIGNING_SALT.as_bytes()).map_err(err)?;
            verify(&key.to_bytes(), message, signature)
        },
    }
}

pub(crate) fn check_arrival(
    root: &dyn Root,
    list: &PersonaDocument,
    message: &[u8],
    signature: &[u8],
) -> Result<(), String> {
    if let Some(made) = MachineSignature::read(signature)? {
        made.listed(list)?;
    }
    check(root, message, signature)
}

/// The list custody holds now of this person's machines.
pub(crate) fn list(root: &dyn Root, principal: &[u8; 32]) -> Result<PersonaDocument, String> {
    let text = root.persona_document()?;
    let list = PersonaDocument::parse_signed(&text).map_err(err)?.into_document();
    match list.controller() == principal {
        true => Ok(list),
        false => Err("custody's list of machines belongs to another person".into()),
    }
}

fn verify(key: &[u8; 32], message: &[u8], signature: &[u8]) -> Result<(), String> {
    let key = ed25519_dalek::VerifyingKey::from_bytes(key).map_err(err)?;
    let signature = ed25519_dalek::Signature::from_slice(signature).map_err(err)?;
    key.verify_strict(message, &signature).map_err(err)
}
