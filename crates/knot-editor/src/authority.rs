use std::collections::{BTreeMap, BTreeSet};

use servitor::cap::{Cap, Mode};
use servitor::{AuthorityProvider, Subject};

use crate::{KnotSettingsError, KnotSyncSettings};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum KnotAuthoritySource {
    PersonalPairing,
    GemotCapabilities,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct KnotSpaceAuthoritySnapshot {
    source: KnotAuthoritySource,
    revision: [u8; 32],
    writers: BTreeSet<[u8; 32]>,
    evidence_readers: BTreeSet<[u8; 32]>,
    evidence_sources: BTreeSet<[u8; 32]>,
    route_hints: BTreeMap<[u8; 32], String>,
    carriers: BTreeSet<[u8; 32]>,
}

impl Default for KnotSpaceAuthoritySnapshot {
    fn default() -> Self {
        Self::new(KnotAuthoritySource::PersonalPairing, [], [], [], [])
    }
}

impl KnotSpaceAuthoritySnapshot {
    pub fn new(
        source: KnotAuthoritySource,
        writers: impl IntoIterator<Item = [u8; 32]>,
        evidence_readers: impl IntoIterator<Item = [u8; 32]>,
        evidence_sources: impl IntoIterator<Item = [u8; 32]>,
        route_hints: impl IntoIterator<Item = ([u8; 32], String)>,
    ) -> Self {
        let writers = writers.into_iter().collect::<BTreeSet<_>>();
        let evidence_readers = evidence_readers.into_iter().collect::<BTreeSet<_>>();
        let evidence_sources = evidence_sources.into_iter().collect::<BTreeSet<_>>();
        let route_hints = route_hints.into_iter().collect::<BTreeMap<_, _>>();
        let mut snapshot = Self {
            source,
            revision: [0; 32],
            writers,
            evidence_readers,
            evidence_sources,
            route_hints,
            carriers: BTreeSet::new(),
        };
        snapshot.revision = authority_revision(&snapshot);
        snapshot
    }

    #[must_use]
    pub fn with_carriers(mut self, carriers: impl IntoIterator<Item = [u8; 32]>) -> Self {
        self.carriers = carriers.into_iter().collect();
        self.revision = authority_revision(&self);
        self
    }

    pub fn from_personal_settings(settings: &KnotSyncSettings) -> Result<Self, KnotSettingsError> {
        let writers = settings.paired_writer_keys()?;
        let carriers = settings.paired_carrier_keys()?;
        let peers = writers.iter().chain(&carriers).copied().collect::<BTreeSet<_>>();
        let route_hints = peers
            .iter()
            .filter_map(|peer| {
                settings
                    .endpoint_for(peer)
                    .map(|ticket| (*peer, ticket.to_string()))
            })
            .collect::<Vec<_>>();
        Ok(Self::new(
            KnotAuthoritySource::PersonalPairing,
            writers.iter().copied(),
            peers.iter().copied(),
            peers.iter().copied(),
            route_hints,
        )
        .with_carriers(carriers))
    }

    pub fn from_gemot_authority(
        authority: &impl AuthorityProvider,
        space_id: [u8; 32],
        candidates: impl IntoIterator<Item = [u8; 32]>,
        route_hints: impl IntoIterator<Item = ([u8; 32], String)>,
    ) -> Result<Self, String> {
        let scope = format!("knot/{}", crate::hex32(&space_id));
        let document = Cap::scope(&format!("{scope}/document"))
            .map_err(|error| format!("invalid Knot document capability: {error}"))?;
        let evidence_read = Cap::scope(&format!("{scope}/evidence/read"))
            .map_err(|error| format!("invalid Knot evidence-read capability: {error}"))?;
        let evidence_source = Cap::scope(&format!("{scope}/evidence/source"))
            .map_err(|error| format!("invalid Knot evidence-source capability: {error}"))?;
        let candidates = candidates.into_iter().collect::<BTreeSet<_>>();
        let writers = candidates
            .iter()
            .copied()
            .filter(|peer| authority.covers(Subject(*peer), &document, Mode::Write));
        let evidence_readers = candidates
            .iter()
            .copied()
            .filter(|peer| authority.covers(Subject(*peer), &evidence_read, Mode::Read));
        let evidence_sources = candidates
            .iter()
            .copied()
            .filter(|peer| authority.covers(Subject(*peer), &evidence_source, Mode::Write));
        Ok(Self::new(
            KnotAuthoritySource::GemotCapabilities,
            writers,
            evidence_readers,
            evidence_sources,
            route_hints,
        ))
    }

    pub const fn source(&self) -> KnotAuthoritySource {
        self.source
    }

    pub const fn revision(&self) -> [u8; 32] {
        self.revision
    }

    pub fn writers(&self) -> impl Iterator<Item = [u8; 32]> + '_ {
        self.writers.iter().copied()
    }

    pub fn carriers(&self) -> impl Iterator<Item = [u8; 32]> + '_ {
        self.carriers.iter().copied()
    }

    pub fn evidence_readers(&self) -> impl Iterator<Item = [u8; 32]> + '_ {
        self.evidence_readers.iter().copied()
    }

    pub fn evidence_sources(&self) -> impl Iterator<Item = [u8; 32]> + '_ {
        self.evidence_sources.iter().copied()
    }

    pub fn route_hints(&self) -> impl Iterator<Item = (&[u8; 32], &str)> {
        self.route_hints
            .iter()
            .map(|(peer, ticket)| (peer, ticket.as_str()))
    }

    pub fn route_hint(&self, peer: &[u8; 32]) -> Option<&str> {
        self.route_hints.get(peer).map(String::as_str)
    }
}

fn authority_revision(view: &KnotSpaceAuthoritySnapshot) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"knot.space-authority/v1\0");
    hasher.update(&[match view.source {
        KnotAuthoritySource::PersonalPairing => 1,
        KnotAuthoritySource::GemotCapabilities => 2,
    }]);
    hash_peers(&mut hasher, b"writers", &view.writers);
    hash_peers(&mut hasher, b"evidence-readers", &view.evidence_readers);
    hash_peers(&mut hasher, b"evidence-sources", &view.evidence_sources);
    hasher.update(b"route-hints");
    hasher.update(&(view.route_hints.len() as u64).to_be_bytes());
    for (peer, ticket) in &view.route_hints {
        hasher.update(peer);
        hasher.update(&(ticket.len() as u64).to_be_bytes());
        hasher.update(ticket.as_bytes());
    }
    if !view.carriers.is_empty() {
        hash_peers(&mut hasher, b"carriers", &view.carriers);
    }
    *hasher.finalize().as_bytes()
}

fn hash_peers(hasher: &mut blake3::Hasher, label: &[u8], peers: &BTreeSet<[u8; 32]>) {
    hasher.update(label);
    hasher.update(&(peers.len() as u64).to_be_bytes());
    for peer in peers {
        hasher.update(peer);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn revision_covers_each_independent_dimension_but_not_input_order() {
        let base = KnotSpaceAuthoritySnapshot::new(
            KnotAuthoritySource::GemotCapabilities,
            [[1; 32], [2; 32]],
            [[3; 32]],
            [[4; 32]],
            [([4; 32], "route-a".into())],
        );
        let reordered = KnotSpaceAuthoritySnapshot::new(
            KnotAuthoritySource::GemotCapabilities,
            [[2; 32], [1; 32]],
            [[3; 32]],
            [[4; 32]],
            [([4; 32], "route-a".into())],
        );
        assert_eq!(base.revision(), reordered.revision());

        let changed_reader = KnotSpaceAuthoritySnapshot::new(
            KnotAuthoritySource::GemotCapabilities,
            [[1; 32], [2; 32]],
            [[5; 32]],
            [[4; 32]],
            [([4; 32], "route-a".into())],
        );
        let changed_route = KnotSpaceAuthoritySnapshot::new(
            KnotAuthoritySource::GemotCapabilities,
            [[1; 32], [2; 32]],
            [[3; 32]],
            [[4; 32]],
            [([4; 32], "route-b".into())],
        );
        assert_ne!(base.revision(), changed_reader.revision());
        assert_ne!(base.revision(), changed_route.revision());
    }

    #[test]
    fn losing_a_route_changes_reachability_materialization_not_rights() {
        let routed = KnotSpaceAuthoritySnapshot::new(
            KnotAuthoritySource::GemotCapabilities,
            [[1; 32]],
            [[2; 32]],
            [[3; 32]],
            [([3; 32], "route".into())],
        );
        let route_lost = KnotSpaceAuthoritySnapshot::new(
            KnotAuthoritySource::GemotCapabilities,
            [[1; 32]],
            [[2; 32]],
            [[3; 32]],
            [],
        );

        assert_eq!(
            routed.writers().collect::<Vec<_>>(),
            route_lost.writers().collect::<Vec<_>>()
        );
        assert_eq!(
            routed.evidence_readers().collect::<Vec<_>>(),
            route_lost.evidence_readers().collect::<Vec<_>>()
        );
        assert_eq!(
            routed.evidence_sources().collect::<Vec<_>>(),
            route_lost.evidence_sources().collect::<Vec<_>>()
        );
        assert_ne!(routed.revision(), route_lost.revision());
    }
}
