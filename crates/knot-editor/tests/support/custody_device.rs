use std::path::Path;
use std::sync::Arc;

use castellan::authority::PersonaeHost;
use castellan::custody::InMemoryStorage;
use dramatis_resident::custody_host::ResidentCustody;
use knot_editor::{KNOT_DEVICE_LABEL, KnotDevice, Writer};
use personae::{IdentityProvider, InMemoryProvider, PersonaId};

pub fn custody_device(
    host: Arc<PersonaeHost<InMemoryStorage>>,
    root: &Path,
    persona: PersonaId,
    device: &str,
    master: [u8; 32],
) -> (KnotDevice, [u8; 32]) {
    let label = KNOT_DEVICE_LABEL.as_bytes();
    let author = host.device_author_key(root, persona, Some(device), label).unwrap();
    let carrier = host.device_carrier_key(root, persona, Some(device), label).unwrap().public_key;
    let (root, device) = (root.to_path_buf(), device.to_string());
    let writer = Writer::elsewhere(author, master, move |message| {
        let (_, signature) = host
            .device_author_sign(&root, persona, Some(&device), KNOT_DEVICE_LABEL.as_bytes(), message)
            .map_err(|refusal| format!("{refusal:?}"))?;
        signature.try_into().map_err(|_| "a signature is 64 bytes".to_string())
    });
    let stand_in = InMemoryProvider::from_seed([0xca; 32])
        .derived_keypair(b"stand-in carrier")
        .unwrap();
    (KnotDevice::new(master, writer, stand_in, String::new(), String::new()), carrier)
}
