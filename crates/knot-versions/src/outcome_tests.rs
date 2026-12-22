//! What the person is told, and what survives, when keeping goes wrong or is chosen by hand.
use super::fixture::{connect_as, plain};
use super::*;

const SEED: [u8; 32] = [14; 32];

fn file(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, bytes).unwrap();
    path
}

fn edited(path: &Path, base: &[u8], working: &[u8]) -> Snapshot {
    Snapshot {
        baseline: Base::Distinct(base.to_vec()),
        ..plain(path, working)
    }
}

fn keep(bridge: &Versions, path: &Path, source: Snapshot) -> Uuid {
    let (id, keys) = bridge.prepare(path, source, Trigger::Manual).unwrap();
    keys.complete(id).unwrap();
    id
}

#[test]
fn two_simultaneous_first_edits_share_one_document() {
    let dir = tempfile::tempdir().unwrap();
    let path = file(dir.path(), "note.md", b"one");
    let (bridge, keys) = connect_as(dir.path(), SEED);
    let start = std::sync::Barrier::new(2);
    std::thread::scope(|s| {
        for _ in 0..2 {
            s.spawn(|| {
                start.wait();
                bridge.accepted_edit(&path).unwrap();
            });
        }
    });
    let document = keys.journal().unwrap().lookup(&path).unwrap().unwrap();
    let id = keep(&bridge, &path, plain(&path, b"one"));
    let kept = keys.historical(id).unwrap();
    assert_eq!(kept.capture().binding.document, document);
}

#[test]
fn a_failed_save_as_leaves_the_original_and_its_history() {
    let dir = tempfile::tempdir().unwrap();
    let path = file(dir.path(), "note.md", b"one");
    let (bridge, keys) = connect_as(dir.path(), SEED);
    keep(&bridge, &path, plain(&path, b"one"));
    let document = keys.journal().unwrap().lookup(&path).unwrap();
    let missing = dir.path().join("missing.md");
    let altered = file(dir.path(), "altered.md", b"someone else's");
    for destination in [&missing, &altered, &path] {
        assert!(bridge.saved_copy(&path, destination, plain(&path, b"one")).is_err());
    }
    let log = keys.journal().unwrap();
    assert_eq!(log.lookup(&path).unwrap(), document);
    assert_eq!(log.versions(&path).unwrap().len(), 1);
    assert_eq!(log.lookup(&altered).unwrap(), None);
    assert!(log.lineage(&path).unwrap().is_empty());
}

#[test]
fn closing_a_dirty_tile_keeps_the_draft_through_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let path = file(dir.path(), "note.md", b"base");
    let id = {
        let (bridge, _) = connect_as(dir.path(), SEED);
        let source = edited(&path, b"base", b"unsaved");
        bridge.prepare(&path, source, Trigger::DirtyClose).unwrap().0
    };
    std::fs::write(&path, b"changed elsewhere").unwrap();
    let (_, keys) = connect_as(dir.path(), SEED);
    let jobs = keys.recover(keys.outstanding().unwrap(), None).unwrap();
    assert_eq!(jobs, [(id, path.clone())]);
    keys.complete(id).unwrap();
    keys.complete(id).unwrap();
    assert_eq!(keys.open(id).unwrap().0, b"unsaved");
    assert_eq!(keys.journal().unwrap().versions(&path).unwrap().len(), 1);
    assert_eq!(std::fs::read(&path).unwrap(), b"changed elsewhere");
}

#[test]
fn a_clean_close_keeps_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let path = file(dir.path(), "note.md", b"base");
    let (bridge, _) = connect_as(dir.path(), SEED);
    let said = bridge.keep(&path, plain(&path, b"base"), "dirty-close").unwrap();
    assert_eq!(said, "Automatic capture disabled");
    assert!(bridge.versions(&path).unwrap().is_empty());
}

#[test]
fn a_full_quota_reports_the_save_and_spares_chosen_versions() {
    let dir = tempfile::tempdir().unwrap();
    let path = file(dir.path(), "note.md", b"one");
    let (bridge, keys) = connect_as(dir.path(), SEED);
    let chosen = keep(&bridge, &path, plain(&path, b"one"));
    bridge.0.lock().unwrap().keys.as_mut().unwrap().settings.quota_bytes = Some(1);
    let ticket = bridge.prepare_save(&path, edited(&path, b"one", b"two")).unwrap();
    std::fs::write(&path, b"two").unwrap();
    let said = bridge.finish_save(&ticket, true).unwrap();
    assert!(said.starts_with(PARTIAL), "{said}");
    let (id, limited) = bridge.prepare(&path, plain(&path, b"two"), Trigger::Manual).unwrap();
    assert!(limited.complete(id).is_err());
    assert_eq!(keys.open(chosen).unwrap().0, b"one");
    // With room again the same capture completes, without a second save.
    let waiting: Uuid = ticket.parse().unwrap();
    keys.complete(waiting).unwrap();
    assert_eq!(keys.open(waiting).unwrap().0, b"two");
}

#[test]
fn a_save_goes_ahead_while_the_files_identity_is_unsettled() {
    let dir = tempfile::tempdir().unwrap();
    let path = file(dir.path(), "note.md", b"one");
    let (bridge, _) = connect_as(dir.path(), SEED);
    keep(&bridge, &path, plain(&path, b"one"));
    let other = file(dir.path(), "other", b"replaced");
    std::fs::rename(other, &path).unwrap();
    let ticket = bridge.prepare_save(&path, edited(&path, b"replaced", b"two")).unwrap();
    std::fs::write(&path, b"two").unwrap();
    let said = bridge.finish_save(&ticket, true).unwrap();
    assert!(said.starts_with(PARTIAL), "{said}");
    assert!(!bridge.earlier_histories(&path).unwrap().is_empty());
}

#[test]
fn a_later_save_finishing_first_loses_neither() {
    let dir = tempfile::tempdir().unwrap();
    let path = file(dir.path(), "note.md", b"one");
    let (bridge, keys) = connect_as(dir.path(), SEED);
    let mut ids = Vec::new();
    for (base, working) in [(b"one", b"two"), (b"two", b"six")] {
        let (id, _) = bridge
            .prepare(&path, edited(&path, base, working), Trigger::Save)
            .unwrap();
        std::fs::write(&path, working).unwrap();
        keys.written(id, true, &path).unwrap();
        ids.push(id);
    }
    for id in ids.iter().rev().chain(&ids) {
        keys.complete(*id).unwrap();
    }
    assert_eq!(keys.open(ids[0]).unwrap().0, b"two");
    assert_eq!(keys.open(ids[1]).unwrap().0, b"six");
    assert_eq!(keys.journal().unwrap().versions(&path).unwrap().len(), 2);
}

#[test]
fn a_chosen_result_joins_only_the_next_version_kept_by_hand() {
    use knot_document::{
        KnotCheckpointEffectPartV1 as Part, KnotCheckpointInterpretationV1 as Computed,
    };
    let dir = tempfile::tempdir().unwrap();
    let path = file(dir.path(), "note.md", b"one");
    let (bridge, keys) = connect_as(dir.path(), SEED);
    let part = |bytes: &[u8]| Part {
        schema: "text/plain".into(),
        bytes: bytes.to_vec(),
    };
    let mut source = plain(&path, b"one");
    source.effects.computed = Some(Ok(Computed {
        extractor: "test".into(),
        version: "v1".into(),
        settings: vec![],
        inputs: BTreeMap::from([("input/0".into(), part(b"one"))]),
        output: part(b"42"),
    }));
    {
        let mut state = bridge.0.lock().unwrap();
        let evidence = &mut state.keys.as_mut().unwrap().settings.evidence;
        evidence.include.clear();
        evidence.selected.clear();
    }
    let offered = bridge.offered_evidence(&path, source.clone()).unwrap();
    assert_eq!(offered.len(), 1);
    assert!(!offered[0].usual && !offered[0].chosen);
    bridge.choose_evidence(&path, &offered[0].id, true);
    assert!(bridge.offered_evidence(&path, source.clone()).unwrap()[0].chosen);
    let first = keep(&bridge, &path, source.clone());
    let second = keep(&bridge, &path, source);
    let count = |id| keys.historical(id).unwrap().capture().evidence.len();
    assert_eq!((count(first), count(second)), (1, 0));
}

#[test]
fn each_changed_relationship_is_offered_alone_and_rechecked() {
    use kernel::graph::{Graph, RelationClaim, apply};
    use relations::{Change, Side};
    let dir = tempfile::tempdir().unwrap();
    let path = file(dir.path(), "note.md", b"one");
    let source = plain(&path, b"one");
    let (bridge, _) = connect_as(dir.path(), SEED);
    let session = Uuid::from_u128(7);
    let (own, peer) = (Uuid::from_u128(1), Uuid::from_u128(2));
    let mut bare = Graph::new();
    apply::add_node(&mut bare, Some(own), source.address.clone(), Default::default());
    apply::add_node(&mut bare, Some(peer), "https://example.test/b".into(), Default::default());
    let linked = |incoming: bool| {
        let mut graph = bare.clone();
        let a = graph.get_node_key_by_id(own).unwrap();
        let b = graph.get_node_key_by_id(peer).unwrap();
        let (from, to) = if incoming { (b, a) } else { (a, b) };
        let claim = RelationClaim::of(mere::profile::core::ids::REL_CITES);
        apply::assert_relation(&mut graph, from, to, claim).unwrap();
        graph
    };
    bridge.project(session, &linked(false));
    let id = keep(&bridge, &path, source.clone()).to_string();
    assert!(bridge.relation_differences(&id, &path, source.clone()).unwrap().is_empty());

    bridge.project(session, &linked(true));
    let found = bridge.relation_differences(&id, &path, source.clone()).unwrap();
    assert_eq!(found.len(), 2);
    let gone = found.iter().find(|d| d.side == Side::Outgoing).unwrap();
    let new = found.iter().find(|d| d.side == Side::Incoming).unwrap();
    assert_eq!(gone.choice.as_ref().unwrap().change, Change::PutBack);
    assert!(matches!(new.choice.as_ref().unwrap().change, Change::Remove { .. }));
    let choice = bridge.confirm_relation(&id, &path, source.clone(), gone).unwrap();
    assert_eq!((choice.member, choice.incoming), (peer, false));

    bridge.project(session, &linked(false));
    assert!(bridge.confirm_relation(&id, &path, source, gone).is_err(), "the review is stale");
}

#[test]
fn a_kept_signature_check_carries_the_page_and_the_key_document() {
    use pandect::document::{Evidence, Kind, Part};
    let dir = tempfile::tempdir().unwrap();
    let path = file(dir.path(), "note.md", b"one");
    let (bridge, keys) = connect_as(dir.path(), SEED);
    let id = keep(&bridge, &path, plain(&path, b"one"));
    let kept = keys.historical(id).unwrap();
    let c = kept.capture();
    let page = b"<p>signed</p>".to_vec();
    let cited = effects::Outputs::from([(
        "citation/0".to_owned(),
        (
            Kind::Resolution,
            Some(Evidence {
                kind: Kind::Resolution,
                source: c.working.digest().unwrap(),
                revision: c.context.scope().revision.clone(),
                extractor: "knot.clip-citation".into(),
                version: "1".into(),
                settings: vec![],
                inputs: BTreeMap::from([(
                    "0".to_owned(),
                    Part { schema: schema("text/html"), bytes: page.clone() },
                )]),
                output: Part { schema: schema("knot.clip-resolution/v1"), bytes: b"{}".to_vec() },
            }),
        ),
    )]);
    let gather = || signatures::gather(&keys.journal().unwrap(), c, &cited).unwrap();
    assert!(gather().is_empty(), "nothing is verified on the person's behalf");
    let receipt = signatures::Receipt {
        page: Hash::of(&page),
        address: "https://example.test/a".into(),
        block: 0,
        controller: "did:web:example.test".into(),
        controller_document: "{\"id\":\"did:web:example.test\"}".into(),
        method: "did:web:example.test#key".into(),
        issuer: None,
        contexts: serde_json::json!({}),
        checked_at_ms: 5,
    };
    bridge.signature_checked(&receipt).unwrap();
    bridge.signature_checked(&receipt).unwrap();
    let found = gather();
    assert_eq!(found.len(), 1);
    let (kind, evidence) = &found["signature/0"];
    let evidence = evidence.as_ref().unwrap();
    assert_eq!(*kind, Kind::Verification);
    assert_eq!(evidence.inputs["page"].bytes, page);
    assert_eq!(evidence.inputs["controller"].bytes, receipt.controller_document.as_bytes());
}
