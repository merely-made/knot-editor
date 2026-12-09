// Copyright 2026 Mark Alan Boykin
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
// SPDX-License-Identifier: MPL-2.0

//! This device as its persona's Knot writer (dramatis persona document D54,
//! D88 to D90): an author key that signs in custody and a carrier key the
//! transport binds, both under the label `knot`, with the documents that
//! list them.

use std::sync::Arc;

use castellan_client::custody::{DeviceEntry, PersonaDocuments};
use castellan_client::custody_identity::CustodyIdentity;
use insigne::document::Role;
use insigne::document::device::DeviceDocument;
use insigne::document::persona::PersonaDocument;
use knot_sync::Writer;
use personae::{
    CarrierKeypair, DerivedKeypair, DeviceKeyProvider, DeviceKeypair, Ed25519Keypair,
    IdentityError, IdentityProvider, InMemoryProvider, PersonaId,
};

/// The label Knot's device keys sit under (D88).
pub const KNOT_DEVICE_LABEL: &str = "knot";

/// The key a Knot transport binds: custody's device carrier, or a derived
/// key for tests and fixtures.
pub enum KnotCarrier {
    Device(DeviceKeypair),
    Derived(DerivedKeypair),
}

impl KnotCarrier {
    /// The keypair, for a transport or a publishing identity.
    pub fn keypair(&self) -> &Ed25519Keypair {
        match self {
            Self::Device(key) => key.keypair(),
            Self::Derived(key) => key.keypair(),
        }
    }

    /// The node id this carrier binds.
    pub fn public_key(&self) -> [u8; 32] {
        self.keypair().public_key().to_bytes()
    }
}

impl From<DeviceKeypair> for KnotCarrier {
    fn from(key: DeviceKeypair) -> Self {
        Self::Device(key)
    }
}

impl From<DerivedKeypair> for KnotCarrier {
    fn from(key: DerivedKeypair) -> Self {
        Self::Derived(key)
    }
}

/// This device's Knot keys and the documents listing them.
pub struct KnotDevice {
    master: [u8; 32],
    writer: Writer,
    carrier: KnotCarrier,
    persona: String,
    device: String,
}

impl KnotDevice {
    /// From parts, for tests and fixtures. `persona` and `device` are the
    /// signed document texts, empty when nothing will be presented.
    pub fn new(
        master: [u8; 32],
        writer: Writer,
        carrier: impl Into<KnotCarrier>,
        persona: String,
        device: String,
    ) -> Self {
        Self {
            master,
            writer,
            carrier: carrier.into(),
            persona,
            device,
        }
    }

    /// A device made from one seed alone, for tests and fixtures with no
    /// custody: an in-process writer, a derived carrier, and no documents.
    pub fn fixture(seed: [u8; 32]) -> Self {
        let provider = InMemoryProvider::from_seed(seed);
        let carrier = provider
            .derived_keypair(b"knot-fixture-carrier")
            .expect("an in-memory provider derives");
        let writer = Writer::in_process(&Ed25519Keypair::from_seed(blake3::derive_key(
            "knot fixture writer v1",
            &seed,
        )));
        let master = provider.master_public_key().to_bytes();
        Self::new(master, writer, carrier, String::new(), String::new())
    }

    /// Ask custody for this device's Knot keys under `persona`, listing
    /// them in the device document if no held document does yet. Blocks:
    /// custody answers on its own thread. `device_name` names this machine
    /// only if it has no device identity yet.
    ///
    /// # Errors
    ///
    /// Custody's refusal, as text (D90).
    pub fn from_custody(
        identity: Arc<CustodyIdentity>,
        persona: PersonaId,
        device_name: Option<String>,
    ) -> Result<Self, String> {
        let master = identity.master_public_key().to_bytes();
        let label = KNOT_DEVICE_LABEL.as_bytes();
        let keys = identity.device_keys(device_name.clone());
        let author = keys
            .author_public_key(persona, label)
            .map_err(refused)?
            .to_bytes();
        let carrier = keys.device_carrier(persona, label).map_err(refused)?;
        let carrier_key = carrier.keypair().public_key().to_bytes();
        let uuid = *persona.as_uuid();
        let held = identity.documents(Some(uuid)).map_err(|e| e.to_string())?;
        let (persona_text, device_text) = match listing(&master, &author, &carrier_key, &held) {
            Some(found) => found,
            None => {
                let entry = DeviceEntry {
                    label: KNOT_DEVICE_LABEL.into(),
                    author: true,
                    carrier: true,
                    agree: false,
                    services: Vec::new(),
                };
                let published = identity
                    .publish_device_entries(uuid, device_name.clone(), vec![entry])
                    .map_err(|e| e.to_string())?;
                listing(&master, &author, &carrier_key, &published)
                    .ok_or("custody's documents do not list this device's Knot keys")?
            },
        };
        let writer = Writer::elsewhere(author, master, move |bytes| {
            identity
                .device_keys(device_name.clone())
                .author_sign(persona, KNOT_DEVICE_LABEL.as_bytes(), bytes)
                .map(|signature| signature.to_bytes())
                .map_err(|error| error.to_string())
        });
        Ok(Self::new(
            master,
            writer,
            carrier,
            persona_text,
            device_text,
        ))
    }

    /// [`Self::from_custody`] at djinn's configured endpoint, under Knot's
    /// declaration; any refusal leaves the persona pending (D90).
    pub(crate) fn from_djinn(persona: PersonaId, device_name: Option<String>) -> Result<Self, String> {
        let identity = CustodyIdentity::connect_declared_as(
            crate::KNOT_APP_ID,
            crate::declaration::app_declaration(),
            None,
        )
        .map_err(crate::startup::custody_error)?;
        Self::from_custody(Arc::new(identity), persona, device_name).map_err(|reason| {
            format!("the Knot persona is pending until custody lists this device's Knot keys: {reason}")
        })
    }

    /// The persona's master key.
    pub fn master(&self) -> [u8; 32] {
        self.master
    }

    /// The writer: the author key, signing where it is.
    pub fn writer(&self) -> &Writer {
        &self.writer
    }

    /// The author key, what the store admits.
    pub fn author(&self) -> [u8; 32] {
        self.writer.public_key()
    }

    /// The carrier, what the transport binds and peers dial.
    pub fn carrier(&self) -> &KnotCarrier {
        &self.carrier
    }

    /// The signed persona and device documents, presented at the door.
    pub fn documents(&self) -> (&str, &str) {
        (&self.persona, &self.device)
    }
}

fn refused(error: IdentityError) -> String {
    error.to_string()
}

/// The held persona document, if it is `master`'s, and the one device
/// document listing both keys under `knot`.
fn listing(
    master: &[u8; 32],
    author: &[u8; 32],
    carrier: &[u8; 32],
    held: &PersonaDocuments,
) -> Option<(String, String)> {
    let text = held.persona.as_ref()?;
    let persona = PersonaDocument::parse_signed(text).ok()?;
    if persona.document().controller() != master {
        return None;
    }
    let mut found = held.devices.iter().filter(|device| {
        DeviceDocument::parse_signed(persona.document(), device).is_ok_and(|device| {
            let device = device.document();
            device.keys(Role::Author).get(KNOT_DEVICE_LABEL) == Some(author)
                && device.keys(Role::Carrier).get(KNOT_DEVICE_LABEL) == Some(carrier)
        })
    });
    let device = found.next()?;
    found.next().is_none().then(|| (text.clone(), device.clone()))
}
