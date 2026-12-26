use super::*;
use crate::fixture::{Household, connect_as, connect_at, plain};
use pandect::document::history::{Ledger, Record};

/// Two devices' views of one shared log, without the network between them.
#[derive(Default)]
pub(crate) struct Shared {
    records: Vec<Record>,
    bodies: BTreeMap<Piece, Vec<u8>>,
}

struct Device<'a> {
    shared: &'a mut Shared,
    person: [u8; 32],
    id: u8,
    reachable: bool,
}

impl Device<'_> {
    fn ledger(&self) -> Ledger {
        let mut ledger = Ledger::default();
        for record in &self.shared.records {
            ledger.record(self.person, record.clone()).unwrap();
        }
        ledger
    }
}

impl Lane for Device<'_> {
    async fn list(&mut self) -> Result<Vec<Listed>, String> {
        Ok(self.ledger().listing([self.id; 32]))
    }
    async fn body(&mut self, piece: Piece) -> Result<Vec<u8>, String> {
        if !self.reachable || !self.ledger().wanted().contains(&piece) {
            return Err("the origin device is unavailable".into());
        }
        Ok(self.shared.bodies[&piece].clone())
    }
    async fn send(&mut self, command: Command) -> Result<(), String> {
        let record = match command {
            Command::Body(bytes) => {
                self.shared.bodies.insert(history::piece(&bytes), bytes);
                return Ok(());
            },
            Command::Keep { kept, contents } => {
                let bodies = contents
                    .pieces()
                    .into_iter()
                    .map(|piece| pandect::MereBlobRef {
                        mere: pandect::MereId(Uuid::nil()),
                        origin_device: [self.id; 32],
                        content: piece,
                        bytes: self.shared.bodies[&piece].len() as u64,
                        transport: [self.id; 32],
                        sealed_bytes: 1,
                    })
                    .collect();
                Record::Kept {
                    kept,
                    contents,
                    bodies,
                }
            },
            Command::Release(release) => Record::Released(release),
        };
        self.shared.records.push(record);
        Ok(())
    }
}

pub(crate) fn sync(keys: &Keys, shared: &mut Shared, id: u8, reachable: bool) -> Exchange {
    let mut device = Device {
        shared,
        person: *match keys.scope() {
            CustodyScope::Persona(ref person) => person,
            _ => unreachable!(),
        },
        id,
        reachable,
    };
    block_on(exchange(keys, &mut device)).unwrap()
}

pub(crate) fn keep(bridge: &Versions, keys: &Keys, path: &Path, text: &[u8]) -> Uuid {
    let (id, _) = bridge.prepare(path, plain(path, text), Trigger::Manual).unwrap();
    keys.complete(id).unwrap();
    id
}

#[test]
fn a_version_is_recorded_then_received_then_joined_only_by_choice() {
    let (home, away) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let path = home.path().join("field note.md");
    std::fs::write(&path, b"one").unwrap();
    let (first, first_keys) = connect_as(home.path(), [14; 32]);
    let (second, second_keys) = connect_as(away.path(), [14; 32]);
    let mut shared = Shared::default();
    let id = keep(&first, &first_keys, &path, b"one");
    let document = first_keys.journal().unwrap().lookup(&path).unwrap().unwrap();
    assert_eq!(sync(&first_keys, &mut shared, 1, true).sent, 1);
    assert_eq!(sync(&first_keys, &mut shared, 1, true), Exchange::default());

    let apart = sync(&second_keys, &mut shared, 2, false);
    assert_eq!((apart.received, apart.waiting), (0, 1));
    assert!(apart.line().unwrap().contains("not here yet"));
    assert!(second_keys.open(id).is_err());
    let arrived = sync(&second_keys, &mut shared, 2, true);
    assert_eq!((arrived.received, arrived.waiting), (1, 0));
    assert_eq!(second_keys.open(id).unwrap().0, b"one");

    // The same name here is a suggestion, never an identity.
    let copy = away.path().join("field note.md");
    std::fs::write(&copy, b"different").unwrap();
    assert!(second.versions(&copy).unwrap().is_empty());
    let offered = second.earlier_histories(&copy).unwrap();
    assert_eq!(offered.len(), 1);
    assert_eq!(offered[0].0.document, document);
    assert!(offered[0].0.elsewhere);
    second.settle_history(&copy, Some(&offered[0].0)).unwrap();
    assert_eq!(second.versions(&copy).unwrap().len(), 1);
    assert!(second.earlier_histories(&copy).unwrap().is_empty());

    // The next version here follows the received one.
    let next = keep(&second, &second_keys, &copy, b"different");
    let event = second_keys.journal().unwrap().verified(next).unwrap().unwrap().event;
    let parent = first_keys.journal().unwrap().verified(id).unwrap().unwrap().event;
    assert_eq!(event.binding.generation, 2);
    assert_eq!(
        event.request.parents,
        BTreeSet::from([parent.event().unwrap().to_hex()])
    );
    sync(&second_keys, &mut shared, 2, true);
    assert_eq!(sync(&first_keys, &mut shared, 1, true).received, 1);
    assert_eq!(first.versions(&path).unwrap().len(), 2);
}

#[test]
fn releases_converge_and_a_concurrent_manual_keep_survives() {
    for release_first in [true, false] {
        let (home, away) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let path = home.path().join("note.md");
        let copy = away.path().join("note.md");
        std::fs::write(&path, b"same").unwrap();
        std::fs::write(&copy, b"same").unwrap();
        let (first, a) = connect_as(home.path(), [14; 32]);
        let (second, b) = connect_as(away.path(), [14; 32]);
        let mut shared = Shared::default();
        let id = keep(&first, &a, &path, b"same");
        sync(&a, &mut shared, 1, true);
        sync(&b, &mut shared, 2, true);
        let offered = second.earlier_histories(&copy).unwrap();
        second.settle_history(&copy, Some(&offered[0].0)).unwrap();

        // Apart: one device releases while the other releases too and keeps again.
        first.release_version(&id.to_string()).unwrap();
        second.release_version(&id.to_string()).unwrap();
        let kept = keep(&second, &b, &copy, b"same");
        let order: [(&Keys, u8); 4] = if release_first {
            [(&a, 1), (&b, 2), (&a, 1), (&b, 2)]
        } else {
            [(&b, 2), (&a, 1), (&b, 2), (&a, 1)]
        };
        for (keys, device) in order {
            sync(keys, &mut shared, device, true);
        }
        for keys in [&a, &b] {
            assert!(keys.open(id).is_err(), "released everywhere");
            assert_eq!(keys.open(kept).unwrap().0, b"same");
            assert_eq!(sync(keys, &mut shared, 9, false).waiting, 0);
        }
    }
}

#[test]
fn a_release_that_arrives_first_keeps_its_version_out() {
    let (home, away) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let path = home.path().join("note.md");
    std::fs::write(&path, b"one").unwrap();
    let (first, a) = connect_as(home.path(), [14; 32]);
    let (_, b) = connect_as(away.path(), [14; 32]);
    let mut shared = Shared::default();
    let id = keep(&first, &a, &path, b"one");
    sync(&a, &mut shared, 1, true);
    first.release_version(&id.to_string()).unwrap();
    sync(&a, &mut shared, 1, true);
    shared.records.reverse();
    assert_eq!(sync(&b, &mut shared, 2, true), Exchange::default());
    assert!(b.journal().unwrap().held().unwrap().is_empty());
}

#[test]
fn another_persons_records_are_ignored() {
    let (home, away) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let path = home.path().join("note.md");
    std::fs::write(&path, b"one").unwrap();
    let (first, a) = connect_as(home.path(), [14; 32]);
    let (_, b) = connect_as(away.path(), [14; 32]);
    let mut shared = Shared::default();
    keep(&first, &a, &path, b"one");
    sync(&a, &mut shared, 1, true);
    if let Record::Kept { kept, .. } = &mut shared.records[0] {
        kept.signature[0] ^= 1;
    }
    assert_eq!(sync(&b, &mut shared, 2, true).received, 0);
    let (_, stranger) = connect_as(away.path().join("other").as_path(), [15; 32]);
    assert!(stranger.journal().unwrap().held().unwrap().is_empty());
}

#[test]
fn a_kept_result_outlives_its_extractor_on_another_device() {
    use knot_document::{
        KnotCheckpointEffectPartV1 as Part, KnotCheckpointInterpretationV1 as Record,
    };
    let (home, away) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let path = home.path().join("note.md");
    std::fs::write(&path, b"one").unwrap();
    let (first, a) = connect_as(home.path(), [14; 32]);
    let (_, b) = connect_as(away.path(), [14; 32]);
    let mut shared = Shared::default();
    let part = |bytes: &[u8]| Part {
        schema: "text/plain".into(),
        bytes: bytes.to_vec(),
    };
    let record = |version: &str, output: &[u8]| Record {
        extractor: "test extractor".into(),
        version: version.into(),
        settings: vec![7],
        inputs: BTreeMap::from([("input/0".into(), part(b"one"))]),
        output: part(output),
    };
    let keep = |computed| {
        let mut source = plain(&path, b"one");
        source.effects.computed = computed;
        let (id, _) = first.prepare(&path, source, Trigger::Manual).unwrap();
        a.complete(id).unwrap();
        id
    };
    let evidence = |keys: &Keys, id| keys.historical(id).unwrap().capture().evidence.clone();
    let id = keep(Some(Ok(record("v1", b"42"))));
    let original = evidence(&a, id);
    assert_eq!(original.keys().collect::<Vec<_>>(), ["knot.run"]);

    // The extractor changes, then goes away; neither device can run the first one again.
    let changed = keep(Some(Ok(record("v2", b"43"))));
    let removed = keep(None);
    sync(&a, &mut shared, 1, true);
    assert_eq!(sync(&b, &mut shared, 2, true).received, 3);
    std::fs::remove_file(&path).unwrap();
    drop(b);
    let (_, b) = connect_as(away.path(), [14; 32]);
    for keys in [&a, &b] {
        assert_eq!(evidence(keys, id), original);
        let kept = &evidence(keys, id)["knot.run"];
        assert_eq!((kept.version.as_str(), &kept.output.bytes[..]), ("v1", &b"42"[..]));
        assert_eq!(evidence(keys, changed)["knot.run"].version, "v2");
        assert!(evidence(keys, removed).is_empty());
    }
}

#[test]
fn a_machine_without_the_main_key_keeps_versions_and_reads_the_others() {
    let (home, away) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let person = Household::new([14; 32], [1, 2]);
    let path = home.path().join("note.md");
    let copy = away.path().join("note.md");
    std::fs::write(&path, b"one").unwrap();
    std::fs::write(&copy, b"two").unwrap();

    // One kept before this machine signed for itself is under the main key, and still opens.
    let (before, main_only) = connect_at(home.path(), &person, None, true);
    let old = keep(&before, &main_only, &path, b"one");
    let main_signed = main_only.journal().unwrap().held().unwrap().remove(0);
    assert_eq!(main_signed.signature.len(), 64);
    drop((before, main_only));
    let (first, a) = connect_at(home.path(), &person, Some(1), true);
    assert_eq!(a.open(old).unwrap().0, b"one");
    let new = keep(&first, &a, &path, b"one, again");

    let (second, b) = connect_at(away.path(), &person, Some(2), false);
    assert!(b.root.sign_derived(SIGNING_SALT.as_bytes(), b"any").is_err());
    let list = b.machines().unwrap();
    assert!(b.check_kept(&list, &main_signed).is_err(), "only the main key's holder can check it");
    let joined = keep(&second, &b, &copy, b"two");

    // Save signs twice: the version, and the facets saved beside the file.
    let mut source = plain(&copy, b"two, saved");
    source.draft_facets_dirty = true;
    source.draft_facets = Some(crate::fixture::note_facets(&second, &copy, None));
    let ticket = second.prepare_save(&copy, source).unwrap();
    std::fs::write(&copy, b"two, saved").unwrap();
    second.finish_save(&ticket, true).unwrap();
    let started = std::time::Instant::now();
    while second.version_status(&copy).as_deref() != Some("Version kept") {
        assert!(started.elapsed() < Duration::from_secs(30), "{:?}", second.version_status(&copy));
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(second.versions(&copy).unwrap().len(), 2);

    let mut shared = Shared::default();
    assert_eq!(sync(&a, &mut shared, 1, true).sent, 2);
    let met = sync(&b, &mut shared, 2, true);
    assert_eq!((met.received, met.sent, met.waiting), (2, 2, 0));
    assert_eq!(b.open(old).unwrap().0, b"one");
    assert_eq!(b.open(new).unwrap().0, b"one, again");
    assert_eq!(sync(&a, &mut shared, 1, true).received, 2);
    assert_eq!(a.open(joined).unwrap().0, b"two");

    // Each keeps the signature of the machine that made the version.
    let signatures = |keys: &Keys| {
        let held = keys.journal().unwrap().held().unwrap();
        let sign = |k: Kept| (k.event.request.id, k.signature);
        held.into_iter().map(sign).collect::<BTreeMap<_, _>>()
    };
    let (at_a, at_b) = (signatures(&a), signatures(&b));
    assert_eq!(at_a[&joined], at_b[&joined]);
    assert_eq!(at_a[&new], at_b[&new]);

    second.release_version(&joined.to_string()).unwrap();
    sync(&b, &mut shared, 2, true);
    sync(&a, &mut shared, 1, true);
    assert!(a.open(joined).is_err(), "a joined machine's release is taken too");
}

#[test]
fn a_removed_machine_adds_and_releases_nothing_and_what_it_kept_before_stays() {
    let (home, away) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let person = Household::new([14; 32], [1, 2]);
    let path = home.path().join("note.md");
    let copy = away.path().join("other.md");
    std::fs::write(&path, b"one").unwrap();
    std::fs::write(&copy, b"two").unwrap();
    let (first, a) = connect_at(home.path(), &person, Some(1), true);
    let (second, b) = connect_at(away.path(), &person, Some(2), false);
    let mut shared = Shared::default();
    let mine = keep(&first, &a, &path, b"one");
    let before = keep(&second, &b, &copy, b"two");
    let dropped = keep(&second, &b, &copy, b"two, released");
    sync(&a, &mut shared, 1, true);
    sync(&b, &mut shared, 2, true);
    sync(&a, &mut shared, 1, true);
    second.release_version(&dropped.to_string()).unwrap();
    sync(&b, &mut shared, 2, true);
    sync(&a, &mut shared, 1, true);

    // It goes on keeping and releasing before it hears, and its records still reach the log.
    let after = keep(&second, &b, &copy, b"three");
    second.release_version(&mine.to_string()).unwrap();
    sync(&b, &mut shared, 2, true);
    person.remove(2);

    assert_eq!(sync(&a, &mut shared, 1, true).received, 0);
    assert!(a.open(after).is_err());
    assert_eq!(a.open(mine).unwrap().0, b"one", "its release is refused");
    assert_eq!(a.open(before).unwrap().0, b"two");
    assert!(a.open(dropped).is_err(), "what it released while listed stays released");
    assert_eq!(sync(&a, &mut shared, 1, true), Exchange::default(), "nothing is sent again");

    // Once its own custody hears, it can't keep one at all.
    std::fs::write(&copy, b"four").unwrap();
    let (id, _) = second.prepare(&copy, plain(&copy, b"four"), Trigger::Manual).unwrap();
    assert!(b.complete(id).is_err());
}
