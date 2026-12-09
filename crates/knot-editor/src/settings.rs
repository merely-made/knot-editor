// Copyright 2026 Mark Alan Boykin
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
// SPDX-License-Identifier: MPL-2.0

//! Persisted sync settings for one persona's Knot vault.
//!
//! Scoped to the persona rather than to a machine or a profile, because that
//! is what a Knot space is scoped to: the space id derives from the persona
//! uuid, so every device carrying that persona's epoch addresses the same
//! space and needs the same answer to "who else writes here".
//!
//! Deliberately not `pandect::settings_store`, which is the app's
//! surface preferences (tab cap, theme, shellbar). Deliberately not
//! Graphshell's owner settings either: that file is keyed by Personae profile
//! and carries a graph name, lane selection, and paired *node* ids, none of
//! which mean the same thing here. The two share a shape, not a subject; if a
//! third consumer appears, the atomic-write mechanism is what to extract, not
//! the schema.
//!
//! Nothing secret lands here. Writer keys are public, and the epoch that makes
//! them useful never leaves the wallet.

use std::path::{Path, PathBuf};

use personae::PersonaId;
use serde::{Deserialize, Serialize};

/// Where a persona's Knot sync settings live: beside the vault they configure.
pub fn knot_settings_path(data_root: &Path, persona: PersonaId) -> PathBuf {
    data_root
        .join(pandect::PERSONAS_DIR)
        .join(persona.as_uuid().to_string())
        .join("knot-sync.json")
}

#[derive(Debug, thiserror::Error)]
pub enum KnotSettingsError {
    #[error("Knot sync settings at {path}: {message}")]
    File { path: String, message: String },
    #[error("Knot sync settings: {value:?} is not a 64-character hex key")]
    NotHex { value: String },
    #[error("{0}")]
    OldForm(String),
}

/// How this persona's devices reach and admit each other.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct KnotSyncSettings {
    /// Writer keys admitted by name. Before D88 each was also the device's
    /// node id and was dialled; since, they are the earlier writers whose
    /// logs stay admitted (D89), and a listed device dials carriers.
    pub paired_writers: Vec<PairedWriter>,
    /// The carrier keys of the persona's other devices, dialled to reach
    /// them (D88). The door admits a device by its documents, not by this.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub paired_carriers: Vec<PairedWriter>,
    /// Set once this device has opened listed and taken its store's
    /// earlier writers into `paired_writers` (D89).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub listed: bool,
    /// iroh relay urls. Empty leaves this device LAN-only, since p2panda
    /// registers no relay by default.
    pub relay_urls: Vec<String>,
    /// Label recorded for this machine's own device identity.
    pub device_label: String,
}

/// Everything the resident Knot host reads at start.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct KnotSettings {
    /// Absent means this persona's Knot vault does not sync on this device.
    pub sync: Option<KnotSyncSettings>,
}

impl KnotSettings {
    /// A missing file means "not configured", which is not an error. Malformed
    /// content is one: falling back to defaults would quietly unpair every
    /// device and drop the relay, and present as a device that simply stopped
    /// syncing.
    pub fn load(path: &Path) -> Result<Self, KnotSettingsError> {
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Self::default());
            }
            Err(error) => {
                return Err(KnotSettingsError::File {
                    path: path.display().to_string(),
                    message: error.to_string(),
                });
            }
        };
        let fail = |error: serde_json::Error| KnotSettingsError::File {
            path: path.display().to_string(),
            message: error.to_string(),
        };
        let value: serde_json::Value = serde_json::from_str(&text).map_err(fail)?;
        if bare_writer_keys(&value) {
            return Err(KnotSettingsError::OldForm(crate::old_form::refusal(
                path.display(),
                "paired writers as bare hex keys, before dial hints",
            )));
        }
        serde_json::from_value(value).map_err(fail)
    }

    /// Write by rename, so a crash mid-write leaves the previous file rather
    /// than a truncated one.
    pub fn save(&self, path: &Path) -> Result<(), KnotSettingsError> {
        let fail = |message: String| KnotSettingsError::File {
            path: path.display().to_string(),
            message,
        };
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|error| fail(error.to_string()))?;
        }
        let mut text =
            serde_json::to_string_pretty(self).map_err(|error| fail(error.to_string()))?;
        text.push('\n');
        let temporary = path.with_extension("json.tmp");
        std::fs::write(&temporary, text.as_bytes()).map_err(|error| fail(error.to_string()))?;
        if path.exists() {
            std::fs::remove_file(path).map_err(|error| fail(error.to_string()))?;
        }
        std::fs::rename(&temporary, path).map_err(|error| fail(error.to_string()))
    }
}

/// One paired key, writer or carrier, and a disposable hint for reaching
/// its device.
///
/// The split is the point. `key` is identity and is never guessed at; the
/// hint is a route that was true once. A stale hint costs a failed dial
/// candidate, never a wrong belief about who someone is, which is why a hint
/// that fails to parse or dial is skipped rather than fatal.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PairedWriter {
    /// The key, 64-hex.
    pub key: String,
    /// The peer's last known endpoint ticket, seeded at open as a best-effort
    /// dial candidate. `None` until this device has connected once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_endpoint: Option<String>,
}

impl PairedWriter {
    /// A newly paired device, with no route learned yet.
    pub fn new(key: String) -> Self {
        Self {
            key,
            last_endpoint: None,
        }
    }
}

/// Whether the file lists a paired writer as a bare hex string, the form
/// written before dial hints existed.
fn bare_writer_keys(value: &serde_json::Value) -> bool {
    value
        .pointer("/sync/paired_writers")
        .and_then(serde_json::Value::as_array)
        .is_some_and(|writers| writers.iter().any(serde_json::Value::is_string))
}

fn keys(paired: &[PairedWriter]) -> Result<Vec<[u8; 32]>, KnotSettingsError> {
    paired.iter().map(|known| parse_hex32(&known.key)).collect()
}

fn find<'a>(paired: &'a [PairedWriter], key: &[u8; 32]) -> Option<&'a PairedWriter> {
    let key = hex32(key);
    paired.iter().find(|known| known.key.eq_ignore_ascii_case(&key))
}

fn add(paired: &mut Vec<PairedWriter>, key: [u8; 32]) -> bool {
    if find(paired, &key).is_some() {
        return false;
    }
    paired.push(PairedWriter::new(hex32(&key)));
    true
}

fn remove(paired: &mut Vec<PairedWriter>, key: [u8; 32]) -> bool {
    let key = hex32(&key);
    let before = paired.len();
    paired.retain(|known| !known.key.eq_ignore_ascii_case(&key));
    paired.len() != before
}

impl KnotSyncSettings {
    /// The paired writers as raw keys.
    pub fn paired_writer_keys(&self) -> Result<Vec<[u8; 32]>, KnotSettingsError> {
        keys(&self.paired_writers)
    }

    /// The paired carriers as raw keys.
    pub fn paired_carrier_keys(&self) -> Result<Vec<[u8; 32]>, KnotSettingsError> {
        keys(&self.paired_carriers)
    }

    /// Every dial hint recorded so far, for seeding at open.
    pub fn dial_hints(&self) -> Vec<String> {
        self.paired_writers
            .iter()
            .chain(&self.paired_carriers)
            .filter_map(|known| known.last_endpoint.clone())
            .collect()
    }

    /// The hint recorded for one device, writer or carrier, if any.
    pub fn endpoint_for(&self, key: &[u8; 32]) -> Option<&str> {
        find(&self.paired_carriers, key)
            .or_else(|| find(&self.paired_writers, key))
            .and_then(|known| known.last_endpoint.as_deref())
    }

    /// Pair another device by its carrier key (D88). False when present.
    pub fn pair_carrier(&mut self, carrier: [u8; 32]) -> bool {
        add(&mut self.paired_carriers, carrier)
    }

    /// Forget a carrier and its hint. False when it was not paired.
    pub fn unpair_carrier(&mut self, carrier: [u8; 32]) -> bool {
        remove(&mut self.paired_carriers, carrier)
    }

    /// Take a listed device's earlier writers once (D89): every author with
    /// a log here but `own`. Whether anything changed.
    pub fn adopt_earlier_writers(
        &mut self,
        authors: impl IntoIterator<Item = [u8; 32]>,
        own: [u8; 32],
    ) -> bool {
        if self.listed {
            return false;
        }
        for author in authors.into_iter().filter(|author| *author != own) {
            add(&mut self.paired_writers, author);
        }
        self.listed = true;
        true
    }

    /// Record where a device was last reachable. Returns whether anything
    /// changed, so a caller only pays a settings write when it did.
    ///
    /// Pairing is not implied: a hint for an unpaired device is ignored,
    /// because a route may never create an admission.
    pub fn remember_endpoint(&mut self, writer: [u8; 32], ticket: &str) -> bool {
        let writer = hex32(&writer);
        let Some(known) = self
            .paired_carriers
            .iter_mut()
            .chain(self.paired_writers.iter_mut())
            .find(|known| known.key.eq_ignore_ascii_case(&writer))
        else {
            return false;
        };
        if known.last_endpoint.as_deref() == Some(ticket) {
            return false;
        }
        known.last_endpoint = Some(ticket.to_string());
        true
    }

    /// Record another device. False when already present, so re-pairing does
    /// not accumulate duplicates or discard a learned route.
    pub fn pair(&mut self, writer: [u8; 32]) -> bool {
        add(&mut self.paired_writers, writer)
    }

    /// Forget a device. False when it was not paired, so unpairing twice is
    /// not an error. The hint goes with it: an unpaired device's route is not
    /// ours to keep.
    pub fn unpair(&mut self, writer: [u8; 32]) -> bool {
        remove(&mut self.paired_writers, writer)
    }
}

pub fn parse_hex32(value: &str) -> Result<[u8; 32], KnotSettingsError> {
    let value = value.trim();
    if value.len() != 64 || !value.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(KnotSettingsError::NotHex {
            value: value.to_string(),
        });
    }
    let mut out = [0u8; 32];
    for (index, slot) in out.iter_mut().enumerate() {
        *slot = u8::from_str_radix(&value[index * 2..index * 2 + 2], 16).map_err(|_| {
            KnotSettingsError::NotHex {
                value: value.to_string(),
            }
        })?;
    }
    Ok(out)
}

pub use knot_sync::hex32;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_file_is_unconfigured_but_a_malformed_one_is_an_error() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("knot-sync.json");
        assert_eq!(KnotSettings::load(&path).unwrap(), KnotSettings::default());

        std::fs::write(&path, b"{ not json").unwrap();
        assert!(
            KnotSettings::load(&path).is_err(),
            "reading a malformed file as defaults would unpair every device \
             and present as a machine that just stopped syncing"
        );
    }

    #[test]
    fn a_misspelled_key_is_refused_rather_than_ignored() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("knot-sync.json");
        std::fs::write(&path, br#"{"sync":{"paired_writer":[]}}"#).unwrap();
        assert!(KnotSettings::load(&path).is_err());
    }

    #[test]
    fn pairing_round_trips_and_is_idempotent() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("knot-sync.json");
        let mut sync = KnotSyncSettings {
            relay_urls: vec!["https://relay.example/".into()],
            device_label: "o-pc".into(),
            ..KnotSyncSettings::default()
        };
        assert!(sync.pair([0x11; 32]));
        assert!(!sync.pair([0x11; 32]));
        assert!(sync.pair([0x22; 32]));

        KnotSettings {
            sync: Some(sync.clone()),
        }
        .save(&path)
        .unwrap();
        let reloaded = KnotSettings::load(&path).unwrap().sync.unwrap();
        assert_eq!(reloaded, sync);
        assert_eq!(
            reloaded.paired_writer_keys().unwrap(),
            vec![[0x11; 32], [0x22; 32]]
        );
        assert!(
            !path.with_extension("json.tmp").exists(),
            "the temporary file must not survive a successful write"
        );
    }

    #[test]
    fn unpairing_removes_one_and_twice_is_not_an_error() {
        let mut sync = KnotSyncSettings::default();
        sync.pair([0x31; 32]);
        sync.pair([0x32; 32]);
        assert!(sync.unpair([0x31; 32]));
        assert!(!sync.unpair([0x31; 32]));
        assert_eq!(sync.paired_writer_keys().unwrap(), vec![[0x32; 32]]);
    }

    #[test]
    fn settings_sit_beside_the_vault_they_configure() {
        let persona = PersonaId::new();
        let path = knot_settings_path(Path::new("/data"), persona);
        assert_eq!(
            path.parent(),
            crate::persona_vault_root(Path::new("/data"), persona).parent(),
            "a persona's Knot settings and its vault must not drift apart"
        );
    }

    #[test]
    fn an_older_flat_writer_list_is_refused_by_name() {
        // The form written before dial hints existed: named, never read as
        // unpaired, and left as it is.
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("knot.json");
        let json = r#"{"sync":{"paired_writers":["6161616161616161616161616161616161616161616161616161616161616161"],"relay_urls":[],"device_label":""}}"#;
        std::fs::write(&path, json).unwrap();

        let error = KnotSettings::load(&path).unwrap_err().to_string();
        assert!(
            error.starts_with(&format!(
                "{} is in an old form this build does not read",
                path.display()
            )),
            "{error}"
        );
        assert!(error.contains("bare hex keys"), "{error}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), json);
    }

    #[test]
    fn the_new_form_round_trips_through_a_save_and_load() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("knot.json");

        let mut sync = KnotSyncSettings::default();
        assert!(sync.pair([0xAB; 32]));
        assert!(sync.remember_endpoint([0xAB; 32], "ticket-one"));
        let settings = KnotSettings { sync: Some(sync) };
        settings.save(&path).unwrap();

        let loaded = KnotSettings::load(&path).unwrap().sync.unwrap();
        assert_eq!(loaded.endpoint_for(&[0xAB; 32]), Some("ticket-one"));
        assert_eq!(loaded.dial_hints(), vec!["ticket-one".to_string()]);
    }

    #[test]
    fn a_hint_is_only_written_when_it_changes() {
        // The caller pays a settings write only on change, so an unchanged
        // refresh must report false.
        let mut sync = KnotSyncSettings::default();
        sync.pair([0x01; 32]);

        assert!(sync.remember_endpoint([0x01; 32], "first"));
        assert!(!sync.remember_endpoint([0x01; 32], "first"), "unchanged");
        assert!(sync.remember_endpoint([0x01; 32], "second"), "changed");
        assert_eq!(sync.endpoint_for(&[0x01; 32]), Some("second"));
    }

    #[test]
    fn a_route_never_creates_an_admission() {
        // A hint for a device that was never paired is ignored: routes do not
        // grant write access.
        let mut sync = KnotSyncSettings::default();
        assert!(!sync.remember_endpoint([0x09; 32], "uninvited"));
        assert!(sync.paired_writers.is_empty());
        assert_eq!(sync.endpoint_for(&[0x09; 32]), None);
    }

    #[test]
    fn re_pairing_keeps_a_learned_route_and_unpairing_drops_it() {
        let mut sync = KnotSyncSettings::default();
        sync.pair([0x02; 32]);
        sync.remember_endpoint([0x02; 32], "learned");

        assert!(!sync.pair([0x02; 32]), "already paired");
        assert_eq!(
            sync.endpoint_for(&[0x02; 32]),
            Some("learned"),
            "re-pairing must not discard the route"
        );

        assert!(sync.unpair([0x02; 32]));
        assert_eq!(sync.endpoint_for(&[0x02; 32]), None);
        assert!(sync.dial_hints().is_empty());
    }

    #[test]
    fn a_listed_device_adopts_its_earlier_writers_once() {
        let mut sync = KnotSyncSettings::default();
        sync.pair([0x41; 32]);
        assert!(sync.pair_carrier([0x51; 32]));
        assert!(!sync.pair_carrier([0x51; 32]));
        assert!(sync.adopt_earlier_writers([[0x41; 32], [0x42; 32], [0x43; 32]], [0x43; 32]));
        assert_eq!(sync.paired_writer_keys().unwrap(), vec![[0x41; 32], [0x42; 32]]);
        assert!(!sync.adopt_earlier_writers([[0x44; 32]], [0x43; 32]), "once only");
        assert!(sync.remember_endpoint([0x51; 32], "carrier-route"));
        assert_eq!(sync.endpoint_for(&[0x51; 32]), Some("carrier-route"));
        assert!(sync.unpair_carrier([0x51; 32]));
        assert!(sync.dial_hints().is_empty());
    }

    #[test]
    fn hints_are_absent_until_a_device_has_connected() {
        let mut sync = KnotSyncSettings::default();
        sync.pair([0x03; 32]);
        assert!(
            sync.dial_hints().is_empty(),
            "a freshly paired device has no route yet"
        );
    }
}
