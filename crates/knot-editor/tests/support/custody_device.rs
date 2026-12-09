// Copyright 2026 Mark Alan Boykin
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
// SPDX-License-Identifier: MPL-2.0

//! This device's Knot keys as the in-process resident's custody holds them:
//! the author and carrier the supervised child asks for through the door.

use std::path::Path;
use std::sync::Arc;

use castellan::authority::PersonaeHost;
use castellan::custody::InMemoryStorage;
use dramatis_resident::custody_host::ResidentCustody;
use knot_editor::{KNOT_DEVICE_LABEL, KnotDevice, Writer};
use personae::{IdentityProvider, InMemoryProvider, PersonaId};

/// The device, and its carrier's public key for a peer to dial. The writer
/// signs in custody; the carrier here is a stand-in, since only the child
/// binds the real one.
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
