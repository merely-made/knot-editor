#[test]
fn notebook_v3_repeated_identical_appends_keep_two_distinct_ranges() {
    let notes = tempdir().unwrap();
    let evidence = tempdir().unwrap();
    let path = notes.path().join("field.djot");
    fs::write(&path, "# Field\n").unwrap();
    let mut endpoint =
        KnotEndpoint::open_writable(notes.path(), KnotWriteGrant::new(4096)).unwrap();
    endpoint.grant_clip_evidence(crate::FileClipEvidenceStore::new(evidence.path(), 4096));
    let request = endpoint.describe().projections.remove(0).request;
    for i in 1..=2 {
        let snapshot = endpoint.snapshot(request.clone()).unwrap();
        let (target, editable, _) = editable_resource(&mut endpoint, &snapshot, "field.djot");
        let url = "https://example.test/report";
        let body = "An exact passage.";
        let mut command = clip_v2_invocation(
            &snapshot,
            target,
            &InsertKnotClipV2 {
                base_token: editable.base_token,
                source_url: url.into(),
                title: None,
                selectors: vec![KnotClipSelectorV1::TextQuote {
                    artifact_role: KnotClipArtifactRoleV1::SourceResponse,
                    exact: body.into(),
                    prefix: None,
                    suffix: None,
                }],
                knot_body: body.into(),
                artifacts: vec![KnotClipArtifactV1 {
                    role: KnotClipArtifactRoleV1::SourceResponse,
                    media_type: "text/plain".into(),
                    canonical_uri: url.into(),
                    bytes: body.as_bytes().to_vec(),
                }],
                fidelity: vec![],
                discovered_edges: vec![],
            },
        );
        let clip = chirograph::wire::decode(&command.payload).unwrap();
        command.intent = KNOT_CLIP_RECEIPT_INTENT.into();
        command.payload = chirograph::wire::encode(&InsertKnotClipV3 {
            call: [i; 16],
            clip,
        })
        .unwrap();
        assert_eq!(
            endpoint.invoke(command.clone()).unwrap(),
            IntentResult::Accepted
        );
        let snapshot = endpoint.snapshot(request.clone()).unwrap();
        let (_, note, _) = editable_resource(&mut endpoint, &snapshot, "field.djot");
        let receipt = note.clip_receipt.unwrap();
        assert_eq!(receipt.call, [i; 16]);
        assert_eq!(
            receipt.revision,
            *blake3::hash(note.source.as_bytes()).as_bytes()
        );
        assert!(receipt.citation_recorded && receipt.continuity_recorded);
        assert!(matches!(
            endpoint.invoke(command),
            Ok(IntentResult::Stale { .. })
        ));
        let index = crate::KnotClipCitationIndex::new(evidence.path());
        let current = index.citations(&note.address, &note.source).unwrap();
        assert_eq!(current.len(), i as usize);
        assert!(current.iter().all(|r| r.range.is_some()));
        if i == 2 {
            assert_ne!(current[0].range, current[1].range);
        }
    }
}
