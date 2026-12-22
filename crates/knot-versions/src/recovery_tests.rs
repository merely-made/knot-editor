use super::*;
use crate::fixture::*;
#[test]
fn interpreted_inputs_are_required_only_when_selected() {
    use knot_document::{
        KnotCheckpointEffectPartV1 as Part, KnotCheckpointInterpretationV1 as Computed,
    };
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("local.djot");
    let source = b"ordinary native text";
    std::fs::write(&path, source).unwrap();
    let (bridge, keys) = connect(dir.path());
    let mut draft = Snapshot {
        draft_facets: None,
        saved_facets: None,
        draft_facets_dirty: false,
        address: url::Url::from_file_path(&path).unwrap().to_string(),
        format: knot_document::DocumentFormat::Djot,
        working: source.to_vec(),
        baseline: Base::SameAsWorking,
        effects: Default::default(),
    };
    draft.effects.computed = Some(Err("inputs lost".into()));
    assert!(
        bridge
            .prepare(&path, draft.clone(), Trigger::Manual)
            .is_err()
    );
    assert!(keys.journal().unwrap().lookup(&path).unwrap().is_none());
    let kind = pandect::document::Kind::Computation;
    bridge
        .0
        .lock()
        .unwrap()
        .keys
        .as_mut()
        .unwrap()
        .settings
        .evidence
        .exclude
        .insert(kind.clone());
    let (excluded, _) = bridge
        .prepare(&path, draft.clone(), Trigger::Manual)
        .unwrap();
    keys.complete(excluded).unwrap();
    assert!(
        keys.historical(excluded)
            .unwrap()
            .capture()
            .evidence
            .is_empty()
    );
    bridge
        .0
        .lock()
        .unwrap()
        .keys
        .as_mut()
        .unwrap()
        .settings
        .evidence
        .exclude
        .remove(&kind);
    let part = |s: &[u8]| Part {
        schema: "text/plain".into(),
        bytes: s.to_vec(),
    };
    draft.effects.computed = Some(Ok(Computed {
        extractor: "test".into(),
        version: "v1".into(),
        settings: vec![],
        inputs: BTreeMap::from([("input/0".into(), part(source))]),
        output: part(b"42"),
    }));
    let (ticket, _) = bridge.prepare(&path, draft, Trigger::Manual).unwrap();
    keys.complete(ticket).unwrap();
    let kept = keys.historical(ticket).unwrap();
    let result = &kept.capture().evidence["knot.run"];
    assert_eq!(result.inputs["input/0"].bytes, source);
    assert_eq!(result.output.bytes, b"42");
}

#[test]
fn restore_review_expires_with_the_draft_binding_disk_graph_or_authority() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("review.md");
    std::fs::write(&path, b"base").unwrap();
    let (bridge, keys) = connect(dir.path());
    let live = Snapshot {
        draft_facets: None,
        saved_facets: None,
        draft_facets_dirty: false,
        address: url::Url::from_file_path(&path).unwrap().to_string(),
        format: knot_document::DocumentFormat::Markdown,
        working: b"draft".to_vec(),
        baseline: Base::Distinct(b"base".to_vec()),
        effects: Default::default(),
    };
    let mut before = live.clone();
    before.working = b"previous\r\n".to_vec();
    let (id, _) = bridge.prepare(&path, before, Trigger::Manual).unwrap();
    keys.complete(id).unwrap();
    let id = id.to_string();
    let token = || {
        bridge
            .review_version(&id, &path, live.clone())
            .unwrap()
            .1
            .unwrap()
    };
    let guard = token();
    let restore = |snapshot| bridge.restore_version(&id, &path, snapshot, &guard);
    assert_eq!(
        restore(live.clone()).unwrap(),
        ("previous\r\n".into(), None)
    );
    let mut revised = live.clone();
    revised.working.push(b'!');
    assert!(restore(revised).is_err());
    let mut revised = live.clone();
    revised.baseline = Base::SameAsWorking;
    assert!(restore(revised).is_err());
    let mut revised = live.clone();
    revised.address.push_str(".different");
    assert!(restore(revised).is_err());
    let mut revised = live.clone();
    revised.draft_facets = Some(
        serde_json::to_vec(&(1u8, Uuid::new_v4(), BTreeMap::<String, String>::new())).unwrap(),
    );
    assert!(restore(revised).is_err());
    std::fs::write(&path, b"external").unwrap();
    assert!(restore(live.clone()).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), b"external");
    std::fs::write(&path, b"base").unwrap();
    bridge.project(Uuid::new_v4(), &kernel::graph::Graph::new());
    assert!(restore(live.clone()).is_err());
    let refreshed = token();
    assert_ne!(guard, refreshed);
    assert_eq!(bridge.versions(&path).unwrap().len(), 1);
    bridge.release_version(&id).unwrap();
    assert!(
        bridge
            .restore_version(&id, &path, live, &refreshed)
            .is_err()
    );
    assert_eq!(std::fs::read(&path).unwrap(), b"base");
}

#[test]
fn facet_only_restore_preserves_explicit_absence_through_a_new_keep() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("profile.md");
    std::fs::write(&path, b"unchanged").unwrap();
    let (bridge, keys) = connect(dir.path());
    let mut live = Snapshot {
        address: url::Url::from_file_path(&path).unwrap().to_string(),
        format: knot_document::DocumentFormat::Markdown,
        working: b"unchanged".to_vec(),
        draft_facets: None,
        saved_facets: None,
        draft_facets_dirty: false,
        baseline: Base::SameAsWorking,
        effects: Default::default(),
    };
    let (id, _) = bridge
        .prepare(&path, live.clone(), Trigger::Manual)
        .unwrap();
    let binding = keys.complete(id).unwrap().binding;
    let profile = serde_json::json!({"version":1,"format":"text/markdown"});
    bridge
        .0
        .lock()
        .unwrap()
        .graph
        .as_mut()
        .unwrap()
        .profiles
        .insert(binding.document, profile.clone());
    let id = id.to_string();
    let (review, guard) = bridge.review_version(&id, &path, live.clone()).unwrap();
    assert!(review.contains("Draft: same") && review.contains("Document facets: changed"));
    let (text, facets) = bridge
        .restore_version(&id, &path, live.clone(), &guard.unwrap())
        .unwrap();
    assert_eq!(text.as_bytes(), live.working);
    assert!(
        draft::decode(facets.as_deref().unwrap(), binding.document)
            .unwrap()
            .is_empty()
    );
    live.draft_facets = facets;
    live.draft_facets_dirty = true;
    let (again, _) = bridge.prepare(&path, live, Trigger::Manual).unwrap();
    keys.complete(again).unwrap();
    assert!(
        keys.historical(again)
            .unwrap()
            .capture()
            .owned_facets
            .is_empty()
    );
    assert_eq!(
        bridge.0.lock().unwrap().graph.as_ref().unwrap().profiles[&binding.document],
        profile
    );
    assert_eq!(std::fs::read(&path).unwrap(), b"unchanged");
}

#[test]
fn reviewed_exports_bind_the_selection_and_use_separate_outgoing_custody() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("private-name.md");
    std::fs::write(&path, b"unsent baseline").unwrap();
    let (bridge, keys) = connect(dir.path());
    let draft = Snapshot {
        address: url::Url::from_file_path(&path).unwrap().to_string(),
        format: knot_document::DocumentFormat::Markdown,
        working: b"# Kept draft\r\n".to_vec(),
        draft_facets: None,
        saved_facets: None,
        draft_facets_dirty: false,
        baseline: Base::Distinct(b"unsent baseline".to_vec()),
        effects: Default::default(),
    };
    let (id, _) = bridge
        .prepare(&path, draft.clone(), Trigger::Manual)
        .unwrap();
    keys.complete(id).unwrap();
    let retained = keys.historical(id).unwrap();
    let id = id.to_string();
    let native = dir.path().join("out.md");
    let (summary, guard) = bridge.preview_export(&id, "file").unwrap();
    assert!(!native.exists());
    assert!(!summary.contains("unsent baseline"));
    assert!(
        bridge
            .export_version(&id, &native, "context", &guard)
            .is_err()
    );
    assert!(!native.exists());
    assert!(bridge.export_version(&id, &path, "file", &guard).is_err());
    bridge.export_version(&id, &native, "file", &guard).unwrap();
    assert_eq!(std::fs::read(&native).unwrap(), draft.working);
    assert_eq!(std::fs::read(&path).unwrap(), b"unsent baseline");
    for (kind, syntax) in [("trig", Syntax::TriG), ("nquads", Syntax::NQuads)] {
        let (_, guard) = bridge.preview_export(&id, kind).unwrap();
        let out = dir.path().join(kind);
        bridge.export_version(&id, &out, kind, &guard).unwrap();
        assert_eq!(
            std::fs::read_to_string(out).unwrap(),
            retained.capture().context.export_rdf(syntax).unwrap()
        );
    }
    let (text, permit) = bridge.preview_group(&id, "place/alice").unwrap();
    assert!(text.contains("place/alice") && text.contains("private-name.md"));
    assert!(bridge.group_copy(&id, "place/bob", &permit).is_err());
    let (event, digest, copy) = bridge.group_copy(&id, "place/alice", &permit).unwrap();
    assert_eq!(event.to_string(), id);
    assert_eq!(
        pandect::document::disclose::open_group_copy(&copy, digest).unwrap(),
        *retained.capture()
    );
    let portable = dir.path().join("reduced");
    let (summary, permit) = bridge.preview_export(&id, "portable").unwrap();
    assert!(summary.contains("Omitted:") && !summary.contains("private-name.md"));
    assert!(
        bridge
            .export_version(&id, &portable, "context", &permit)
            .is_err()
    );
    bridge
        .export_version(&id, &portable, "portable", &permit)
        .unwrap();
    let (review, guard) = bridge.preview_export(&id, "context").unwrap();
    assert!(review.contains("private-name.md") && review.contains("unsent baseline"));
    let out = dir.path().join("public");
    bridge.export_version(&id, &out, "context", &guard).unwrap();
    assert!(bridge.export_version(&id, &out, "context", &guard).is_err());
    assert_eq!(bridge.open_version(&id).unwrap().0, draft.working);
    bridge.lock();
    let refused = dir.path().join("refused");
    assert!(
        bridge
            .export_version(&id, &refused, "context", &guard)
            .is_err()
    );
    assert!(!refused.exists());
    let root = std::fs::read_to_string(out.join("root")).unwrap();
    let root = eidetic::ManifestId::from_hash(Hash::parse(root.trim()).unwrap());
    assert_ne!(root, retained.root());
    let public_root = std::fs::read_to_string(portable.join("root")).unwrap();
    let reduced = eidetic::ManifestId::from_hash(Hash::parse(public_root.trim()).unwrap());
    let reduced_store = DirectoryBackend::open(portable.join("members")).unwrap();
    let reduced = block_on(pandect::document::disclose::verify_public(
        &mut &reduced_store,
        reduced,
        Default::default(),
        &|_| Ok(()),
    ))
    .unwrap();
    assert_ne!(
        reduced.binding.document,
        retained.capture().binding.document
    );
    assert_eq!(reduced.working, retained.capture().working);
    assert_eq!(reduced.baseline, Baseline::NeverSaved);
    assert!(!format!("{reduced:?}").contains("private-name.md"));
    let receiver = DirectoryBackend::open(out.join("members")).unwrap();
    let verified = block_on(pandect::document::disclose::verify_public(
        &mut &receiver,
        root,
        Default::default(),
        &|_| Ok(()),
    ))
    .unwrap();
    assert_eq!(&verified, retained.capture());
}

#[test]
fn restart_keeps_the_original_draft_and_folds_out_of_order_completions() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("local.md");
    std::fs::write(&path, b"base").unwrap();
    let draft = Snapshot {
        draft_facets: None,
        saved_facets: None,
        draft_facets_dirty: false,
        effects: Default::default(),
        address: url::Url::from_file_path(&path).unwrap().to_string(),
        format: knot_document::DocumentFormat::Markdown,
        working: b"# draft\r\n".to_vec(),
        baseline: Base::Distinct(b"base".to_vec()),
    };
    let (first, second) = {
        let (bridge, keys) = connect(dir.path());
        assert!(bridge.versions(&path).unwrap().is_empty());
        let (first, _) = bridge
            .prepare(&path, draft.clone(), Trigger::Manual)
            .unwrap();
        let (second, _) = bridge
            .prepare(&path, draft.clone(), Trigger::Manual)
            .unwrap();
        let b = keys.complete(second).unwrap();
        let a = keys.complete(first).unwrap();
        assert_eq!(b.binding.document, a.binding.document);
        let (_, parents) = keys.journal().unwrap().next(a.binding.document).unwrap();
        assert_eq!(
            parents,
            BTreeSet::from([a.event().unwrap().to_hex(), b.event().unwrap().to_hex()])
        );
        assert_eq!(std::fs::read(&path).unwrap(), b"base");
        keys.bound.retire();
        assert!(!bridge.history_available());
        assert!(bridge.open_version(&first.to_string()).is_err());
        (first, second)
    };
    std::fs::remove_file(&path).unwrap();
    let (bridge, _) = connect(dir.path());
    assert_eq!(bridge.versions(&path).unwrap().len(), 2);
    let mut newer = draft.clone();
    newer.working.extend_from_slice(b"uncommitted");
    let report = bridge
        .compare_version(&first.to_string(), &path, newer)
        .unwrap();
    assert!(report.contains("Disk: missing"));
    assert!(report.contains("Draft: changed"));
    assert_eq!(bridge.versions(&path).unwrap().len(), 2);
    assert_eq!(
        bridge.open_version(&first.to_string()).unwrap().0,
        draft.working
    );
    bridge.release_version(&first.to_string()).unwrap();
    assert!(bridge.open_version(&first.to_string()).is_err());
    assert_eq!(
        bridge.open_version(&second.to_string()).unwrap().0,
        draft.working
    );
    assert!(!path.exists());
}

fn publish(versions: &Versions, canvas: &mut cartography::canvas::Canvas) {
    let changes = versions.facets_to_publish(canvas.graph()).unwrap().unwrap();
    let facet = periplus::FacetId::new(crate::note::FACET);
    canvas.ingest_graph(|graph| {
        let mut facets = graph.facets().clone();
        for (node, value) in changes {
            match value {
                Some(value) => facets
                    .set(node, facet.clone(), value, &crate::note::validator())
                    .unwrap(),
                None => drop(facets.remove(&node, &facet)),
            }
        }
        graph.install_facets(facets).unwrap();
        true
    });
    versions.facets_published().unwrap();
    assert!(versions.facets_to_publish(canvas.graph()).unwrap().is_none());
}

#[test]
fn owned_profile_publication_is_independent_of_history_and_recovers_on_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("editable.md");
    std::fs::write(&path, b"same").unwrap();
    let (bridge, keys) = connect(dir.path());
    let address = url::Url::from_file_path(&path).unwrap().to_string();
    let mut canvas = cartography::canvas::Canvas::new();
    let key = canvas.visit(&address);
    let node = canvas.graph().get_node(key).unwrap().id;
    bridge.project(Uuid::new_v4(), canvas.graph());
    bridge.accepted_edit(&path).unwrap();
    let doc = keys.journal().unwrap().lookup(&path).unwrap().unwrap();
    let profile = serde_json::json!({"version":1,"format":"text/markdown"});
    let facet = crate::note::FACET;
    let encode = |value: Option<&serde_json::Value>| {
        let mut facets = BTreeMap::new();
        if let Some(value) = value {
            facets.insert(
                facet,
                pandect::document::Part {
                    schema: schema("turnstone.note/v1"),
                    bytes: serde_json::to_vec(value).unwrap(),
                },
            );
        }
        Some(serde_json::to_vec(&(1u8, doc, facets)).unwrap())
    };
    let mut draft = Snapshot {
        address,
        format: knot_document::DocumentFormat::Markdown,
        working: b"same".to_vec(),
        baseline: Base::SameAsWorking,
        effects: Default::default(),
        draft_facets_dirty: true,
        draft_facets: encode(Some(&profile)),
        saved_facets: None,
    };
    bridge
        .0
        .lock()
        .unwrap()
        .triggers
        .enabled
        .remove(&Trigger::Save);
    let failed = bridge.prepare_save(&path, draft.clone()).unwrap();
    assert!(bridge.prepare_save(&path, draft.clone()).is_err());
    bridge.finish_save(&failed, false).unwrap();
    assert_eq!(bridge.saved_draft_facets(&failed), Some(false));
    assert_eq!(bridge.initial_draft_facets(&path).unwrap(), None);
    let ok = bridge.prepare_save(&path, draft.clone()).unwrap();
    assert_eq!(bridge.finish_save(&ok, true).unwrap(), "Saved");
    assert_eq!(bridge.saved_draft_facets(&ok), Some(true));
    assert!(bridge.prepare_save(&path, draft.clone()).is_err());
    assert!(bridge.versions(&path).unwrap().is_empty());
    publish(&bridge, &mut canvas);
    assert_eq!(
        canvas.facets().get(&node, &periplus::FacetId::new(facet)),
        Some(&profile)
    );
    drop(keys);
    drop(bridge);
    let (bridge, keys) = connect(dir.path());
    draft.saved_facets = bridge.initial_draft_facets(&path).unwrap();
    assert_eq!(draft.saved_facets, draft.draft_facets);
    draft.draft_facets = encode(None);
    bridge.project(Uuid::new_v4(), canvas.graph());
    bridge
        .0
        .lock()
        .unwrap()
        .triggers
        .enabled
        .remove(&Trigger::Save);
    draft.baseline = Base::Distinct(b"same".to_vec());
    draft.working = b"changed".to_vec();
    let _lost_ack = bridge.prepare_save(&path, draft.clone()).unwrap();
    std::fs::write(&path, &draft.working).unwrap();
    keys.recover_owned().unwrap();
    keys.recover_owned().unwrap();
    assert_eq!(
        bridge.initial_draft_facets(&path).unwrap(),
        draft.draft_facets
    );
    publish(&bridge, &mut canvas);
    assert!(
        canvas
            .facets()
            .get(&node, &periplus::FacetId::new(facet))
            .is_none()
    );
    assert!(bridge.versions(&path).unwrap().is_empty());
}

#[test]
fn locked_save_reports_only_the_guarded_file_outcome() {
    let bridge = Versions::default();
    assert!(!bridge.history_available());
    let snapshot = Snapshot {
        draft_facets: None,
        saved_facets: None,
        draft_facets_dirty: false,
        effects: Default::default(),
        address: "file:///work.md".into(),
        format: knot_document::DocumentFormat::Markdown,
        baseline: Base::Distinct(b"original".to_vec()),
        working: b"draft".to_vec(),
    };
    let path = Path::new("work.md");
    let ticket = bridge.prepare_save(path, snapshot.clone()).unwrap();
    let retired = Uuid::new_v4().to_string();
    assert_eq!(bridge.finish_save(&retired, false).unwrap(), "Save failed");
    assert!(
        bridge
            .finish_save(&retired, true)
            .unwrap()
            .starts_with(PARTIAL)
    );
    assert_eq!(
        bridge.finish_save(&ticket, true).unwrap(),
        format!("{PARTIAL}: {LOCKED}")
    );
    assert_eq!(bridge.finish_save(&ticket, false).unwrap(), "Save failed");
    assert_eq!(
        bridge.keep(path, snapshot.clone(), "manual").unwrap_err(),
        LOCKED
    );
    assert!(!bridge.periodic_due(path));
    assert!(bridge.0.lock().unwrap().pending.is_empty());
    bridge
        .0
        .lock()
        .unwrap()
        .triggers
        .enabled
        .remove(&Trigger::Save);
    let ticket = bridge.prepare_save(path, snapshot).unwrap();
    assert_eq!(bridge.finish_save(&ticket, true).unwrap(), "Saved");
}
