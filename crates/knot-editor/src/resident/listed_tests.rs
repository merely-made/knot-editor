// Copyright 2026 Mark Alan Boykin
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
// SPDX-License-Identifier: MPL-2.0

//! Listed devices (dramatis persona document D54, D88, D89): two devices of
//! one persona meet at the gated door and sync, an earlier writer's log stays
//! readable, and a rotated author stops being admitted.

use std::convert::Infallible;
use std::time::Duration;

use insigne::document::Role;
use insigne::document::device::DeviceDocument;
use insigne::document::persona::PersonaDocument;
use personae::{CarrierKeypair, Ed25519Keypair, IdentityProvider, InMemoryProvider};
use tempfile::tempdir;

use super::*;
use crate::{KnotFileStoreExt as _, KnotMemoryStoreExt as _};
use crate::{KnotSyncEvent, KnotSyncStore, KnotVault, Writer};

const SPACE: [u8; 32] = [0x61; 32];
const VAULT_KEY: [u8; 32] = [0x62; 32];
const CREATED: &str = "2026-12-09T00:00:00Z";
const LATER: &str = "2026-12-10T00:00:00Z";
const MASTER: u8 = 0x63;
const TAG_A: &str = "aaaaaaaaaaaaaaaa";
const TAG_B: &str = "bbbbbbbbbbbbbbbb";

fn key(seed: u8) -> Ed25519Keypair {
    Ed25519Keypair::from_seed([seed; 32])
}

fn public(seed: u8) -> [u8; 32] {
    key(seed).public_key().to_bytes()
}

fn signer(seed: u8) -> impl FnOnce(&[u8; 64]) -> Result<[u8; 64], Infallible> {
    move |hash| Ok(key(seed).sign(hash).to_bytes())
}

/// The persona document listing both devices, each by its device root.
fn listing() -> (PersonaDocument, String) {
    let listing = PersonaDocument::new(public(MASTER))
        .with_device(TAG_A, public(0x71))
        .unwrap()
        .with_device(TAG_B, public(0x72))
        .unwrap();
    let text = serde_json::Value::Object(listing.sign(CREATED, signer(MASTER)).unwrap());
    (listing, text.to_string())
}

/// One device's document, listing `author` and `carrier` under `knot`,
/// signed by its root at `created`.
fn device_text(tag: &str, root: u8, author: [u8; 32], carrier: [u8; 32], created: &str) -> String {
    let (listing, _) = listing();
    let device = DeviceDocument::new(&listing, tag)
        .unwrap()
        .with_key(Role::Author, KNOT_DEVICE_LABEL, author)
        .unwrap()
        .with_key(Role::Carrier, KNOT_DEVICE_LABEL, carrier)
        .unwrap();
    serde_json::Value::Object(device.sign(created, signer(root)).unwrap()).to_string()
}

/// A listed device: author key `author`, a derived carrier, documents.
fn device(tag: &str, root: u8, author: u8) -> KnotDevice {
    let carrier = InMemoryProvider::from_seed([author ^ 0x20; 32])
        .derived_keypair(b"listed test carrier")
        .unwrap();
    let carrier_key = carrier.keypair().public_key().to_bytes();
    let (_, persona) = listing();
    let device = device_text(tag, root, public(author), carrier_key, CREATED);
    KnotDevice::new(
        public(MASTER),
        Writer::in_process(&key(author)),
        carrier,
        persona,
        device,
    )
}

fn note(id: &str) -> VaultDocument {
    VaultDocument {
        id: id.into(),
        title: id.into(),
        body: format!("# {id}\n").into_bytes(),
        media_type: "text/vnd.djot".into(),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn listed_devices_sync_at_the_gated_door_and_earlier_logs_stay_readable() {
    let roots = tempdir().unwrap();
    let (alice, bob) = (device(TAG_A, 0x71, 0x81), device(TAG_B, 0x72, 0x82));
    let earlier = [0x91u8; 32];
    let earlier_writer = *p2panda_core::SigningKey::from_bytes(&earlier)
        .verifying_key()
        .as_bytes();
    // Each store names only its own author and the earlier writer (D89);
    // the other device's author is admitted by the persona's documents.
    let alice_store = KnotSyncFileStore::open(
        roots.path().join("alice.redb"),
        SPACE,
        [alice.author(), earlier_writer],
    )
    .unwrap();
    let bob_store = KnotSyncFileStore::open(
        roots.path().join("bob.redb"),
        SPACE,
        [bob.author(), earlier_writer],
    )
    .unwrap();
    let alice_vault = KnotVault::open(roots.path().join("alice-vault"), VAULT_KEY).unwrap();
    let bob_vault = KnotVault::open(roots.path().join("bob-vault"), VAULT_KEY).unwrap();

    // A log from before the device was listed, then one from its author.
    let (before, after) = (note("before-listing"), note("listed"));
    alice_store
        .author(&earlier, &alice_vault, &KnotSyncEvent::Put(before.clone()))
        .await
        .unwrap();
    alice_store
        .author(alice.writer(), &alice_vault, &KnotSyncEvent::Put(after.clone()))
        .await
        .unwrap();
    assert_eq!(
        alice_store.authors().await.unwrap(),
        [alice.author(), earlier_writer].into_iter().collect(),
        "both logs are in the store, for the first listed open to adopt"
    );

    let config = |carrier: [u8; 32], hints: Vec<([u8; 32], String)>| KnotSyncHostConfig {
        authority: KnotSpaceAuthoritySnapshot::new(
            KnotAuthoritySource::PersonalPairing,
            [earlier_writer],
            [carrier],
            [carrier],
            hints,
        )
        .with_carriers([carrier]),
        relay_urls: vec![],
    };
    let (alice_carrier, bob_carrier) = (alice.carrier().public_key(), bob.carrier().public_key());
    let alice_host = KnotSyncHost::open(&alice_store, &alice, config(bob_carrier, vec![]))
        .await
        .unwrap();
    assert_eq!(alice_host.node_id(), alice_carrier, "a listed device binds its carrier");
    let ticket = alice_host.ticket().await.unwrap();
    let bob_host = KnotSyncHost::open(&bob_store, &bob, config(alice_carrier, vec![(alice_carrier, ticket)]))
        .await
        .unwrap();

    let documents = tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            let projection = bob_store.projection(&bob_vault).await.unwrap();
            if projection.documents.len() == 2 {
                break projection.documents;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .expect("listed devices did not sync through the gated door");
    assert!(documents.contains(&before), "the earlier writer's log is read");
    assert!(documents.contains(&after), "the listed author's log is read");
    assert!(bob_store.admits(&alice.author()), "admitted by the documents");
    assert!(
        !bob_store.admitted_writers().contains(&alice.author()),
        "never named in Bob's settings"
    );

    bob_host.close().await.unwrap();
    alice_host.close().await.unwrap();
}

#[test]
fn a_rotated_author_is_no_longer_admitted() {
    let alice = device(TAG_A, 0x71, 0x81);
    let store = KnotSyncStore::in_memory(SPACE, []);
    let door = Arc::new(gated::ListedDoor::new(&alice));
    let judged = door.clone();
    store.admit_listed(move |author| judged.lists_author(author));
    assert!(store.admits(&alice.author()), "its own listing admits it");
    assert_eq!(door.carriers(), [alice.carrier().public_key()].into_iter().collect());

    // The device rotates its author: a later document lists another key.
    let carrier = alice.carrier().public_key();
    let rotated = device_text(TAG_A, 0x71, public(0x83), carrier, LATER);
    assert!(door.gate.take_device(&rotated).unwrap());
    assert!(!store.admits(&alice.author()), "the old author leaves");
    assert!(store.admits(&public(0x83)), "the new one is admitted");
}
