// Copyright 2026 Mark Alan Boykin
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
// SPDX-License-Identifier: MPL-2.0

//! How a host binds and meets its peers (dramatis persona document D88): a
//! seed, ungated as before; or a listed device, bound at its carrier and met
//! at a gated door whose directory also says which authors the store admits.

use std::sync::Mutex;

use super::*;

/// What a host binds and how it meets its peers: a seed that is both node id
/// and writer, ungated, as before D88; or a listed device, bound at its
/// carrier and met at a gated door.
#[derive(Clone, Copy)]
pub enum KnotBinding<'a> {
    Seed(&'a [u8; 32]),
    Listed(&'a KnotDevice),
}

impl<'a> From<&'a [u8; 32]> for KnotBinding<'a> {
    fn from(seed: &'a [u8; 32]) -> Self {
        Self::Seed(seed)
    }
}

impl<'a> From<&'a Zeroizing<[u8; 32]>> for KnotBinding<'a> {
    fn from(seed: &'a Zeroizing<[u8; 32]>) -> Self {
        Self::Seed(seed)
    }
}

impl<'a> From<&'a KnotDevice> for KnotBinding<'a> {
    fn from(device: &'a KnotDevice) -> Self {
        Self::Listed(device)
    }
}

impl KnotBinding<'_> {
    /// The transport this binding binds: the seed, or the carrier.
    pub(super) fn builder(self) -> transport::IrohTransportBuilder<'static> {
        // Borrowed into the builder's one cleared copy (Mere vault lock ruling 49).
        match self {
            Self::Seed(seed) => IrohTransport::builder_from_seed_ref(seed),
            Self::Listed(device) => match device.carrier() {
                KnotCarrier::Device(key) => IrohTransport::builder_for(key),
                KnotCarrier::Derived(key) => IrohTransport::builder_for(key),
            },
        }
    }
}

/// A listed device's door: its gate, its persona, and the listed carriers
/// last given evidence access.
pub(super) struct ListedDoor {
    pub(super) gate: Arc<DocumentGate>,
    pub(super) persona: Uuid,
    applied: Mutex<Option<BTreeSet<[u8; 32]>>>,
}

impl ListedDoor {
    /// The gate offers this device's documents and admits carriers its own
    /// persona lists; it holds this device's documents from the start.
    pub(super) fn new(device: &KnotDevice) -> Self {
        let own = device.master();
        let persona = *personae::PersonaId::for_master(&own).as_uuid();
        let (persona_text, device_text) = device.documents();
        let offered = Offered::Documents(Presented {
            persona: persona_text.to_owned(),
            device: device_text.to_owned(),
        });
        let gate = DocumentGate::new(
            Directory::new(),
            move |_, master| *master == own,
            move || offered.clone(),
        );
        if gate.take_persona(persona_text).is_ok() {
            let _ = gate.take_device(device_text);
        }
        Self {
            gate: Arc::new(gate),
            persona,
            applied: Mutex::new(None),
        }
    }

    /// Whether the persona lists `author` under `knot`, as the directory
    /// now holds it.
    pub(super) fn lists_author(&self, author: &[u8; 32]) -> bool {
        self.gate.with_directory(|held| {
            held.author_of(&self.persona, author)
                .is_ok_and(|place| place.label() == KNOT_DEVICE_LABEL)
        })
    }

    /// Carriers the persona lists under `knot`.
    pub(super) fn carriers(&self) -> BTreeSet<[u8; 32]> {
        self.gate.with_directory(|held| {
            held.devices(&self.persona)
                .filter_map(|(_, device)| {
                    device
                        .document()
                        .keys(insigne::document::Role::Carrier)
                        .get(KNOT_DEVICE_LABEL)
                        .copied()
                })
                .collect()
        })
    }
}

impl KnotSyncHost {
    /// Join `store`'s space: ungated for a seed, at the door for a listed
    /// device, whose store then admits the authors its persona lists.
    pub(super) async fn join_space(
        store: &KnotSyncFileStore,
        host: &murm_sync::SpaceHost,
        peers: &impl murm_sync::PeerSource,
        listed: Option<&Arc<ListedDoor>>,
    ) -> Result<JoinedSpace<KnotSyncExt>, KnotSyncHostError> {
        let Some(door) = listed else {
            return Ok(store.join(host, peers).await?);
        };
        let judged = door.clone();
        store.admit_listed(move |author| judged.lists_author(author));
        Ok(store.join_gated(host, peers, door.gate.clone()).await?)
    }

    /// The keys dialled under `view`: carriers for a listed device, writers
    /// for a seed.
    pub(super) fn dialled(&self, view: &KnotSpaceAuthoritySnapshot) -> BTreeSet<[u8; 32]> {
        match self.listed {
            Some(_) => view.carriers().collect(),
            None => view.writers().collect(),
        }
    }

    /// Serve and fetch evidence with every carrier the persona lists, as the
    /// gate's directory now holds them, when that has changed. Nothing for a
    /// seed binding.
    pub async fn refresh_listed(&self) -> Result<(), KnotSyncHostError> {
        self.apply_listed(false).await
    }

    /// [`Self::refresh_listed`]; `force` after the base readers changed.
    pub(super) async fn apply_listed(&self, force: bool) -> Result<(), KnotSyncHostError> {
        let (Some(door), Some(evidence)) = (&self.listed, &self.evidence) else {
            return Ok(());
        };
        let carriers = door.carriers();
        {
            let mut applied = door.applied.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if !force && applied.as_ref() == Some(&carriers) {
                return Ok(());
            }
            *applied = Some(carriers.clone());
        }
        let readers: BTreeSet<_> =
            self.authority.evidence_readers().chain(carriers.iter().copied()).collect();
        let sources: BTreeSet<_> = self.authority.evidence_sources().chain(carriers).collect();
        evidence
            .replace_readers(readers)
            .await
            .map_err(KnotSyncHostError::EvidenceBlob)?;
        evidence.sources.replace(sources);
        Ok(())
    }
}
