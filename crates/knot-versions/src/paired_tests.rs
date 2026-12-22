use super::*;
use identity::{Ed25519Keypair, IdentityProvider, InMemoryProvider};
use pandect::document::review::{Decision, Outcome, signed::SignedDecision};

#[test]
fn only_the_origin_can_apply_and_resend_the_receipt_without_saving() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("note.md");
    std::fs::write(&path, b"before").unwrap();
    let bridge = crate::fixture::connected_bridge(dir.path());
    let state = bridge.0.lock().unwrap();
    let CustodyScope::Persona(principal) = state.keys.as_ref().unwrap().scope() else {
        unreachable!()
    };
    drop(state);
    let left_key = Ed25519Keypair::from_seed([22; 32]);
    let right_key = Ed25519Keypair::from_seed([23; 32]);
    let origin = Actor {
        principal,
        device: [7; 32],
        signing_key: left_key.public_key().to_bytes(),
    };
    let paired_device = Actor {
        principal,
        device: [8; 32],
        signing_key: right_key.public_key().to_bytes(),
    };
    let proposer = InMemoryProvider::from_seed([24; 32]);
    let audience = Audience([9; 32]);
    let live = Snapshot {
        address: url::Url::from_file_path(&path).unwrap().to_string(),
        format: knot_document::DocumentFormat::Markdown,
        working: b"before".to_vec(),
        baseline: Base::SameAsWorking,
        draft_facets: None,
        saved_facets: None,
        draft_facets_dirty: false,
        effects: Default::default(),
    };
    let offer = || {
        grant(
            &bridge,
            &path,
            live.clone(),
            audience,
            origin,
            proposer.master_public_key().to_bytes(),
        )
        .unwrap()
    };
    let (sender, _) = super::super::fixture::connect_as(dir.path(), [24; 32]);
    let author = Actor {
        principal: proposer.master_public_key().to_bytes(),
        device: [10; 32],
        signing_key: Ed25519Keypair::from_seed([25; 32]).public_key().to_bytes(),
    };
    let held = |grant: &GrantOffer| {
        let draft = Source::single(schema("text/markdown"), b"after".to_vec());
        assert!(petition(&sender, grant, origin, draft.clone()).is_err());
        assert!(petition(&bridge, grant, author, draft.clone()).is_err());
        let proposal = petition(&sender, grant, author, draft).unwrap();
        Review::hold(proposal, |p| p.authenticate(audience).is_ok()).unwrap()
    };
    let vote = |review: &mut Review, decision: Decision, actor, key: &Ed25519Keypair| {
        let proof = SignedDecision::sign(decision, actor, audience, |bytes| {
            Ok(key.sign(bytes).to_bytes())
        })
        .unwrap();
        review
            .record(proof.decision().clone(), |_| {
                proof
                    .authenticate(audience, |known| [origin, paired_device].contains(&known))
                    .is_ok()
            })
            .unwrap();
    };
    let other = offer();
    let mut revoked = held(&other);
    let accept = revoked.plan_decision(true).unwrap();
    vote(&mut revoked, accept, paired_device, &right_key);
    revoke(&bridge, other.id).unwrap();
    let no_write = |_: String, _: Option<Vec<u8>>| -> Result<(), String> {
        panic!("refused edit attempted to write")
    };
    assert!(
        apply(
            &bridge,
            &path,
            live.clone(),
            &revoked,
            audience,
            origin,
            no_write
        )
        .is_err()
    );

    let mut review = held(&offer());
    let mut other_view = review.clone();
    let accept = review.plan_decision(true).unwrap();
    vote(&mut review, accept, paired_device, &right_key);
    assert!(
        apply(
            &bridge,
            &path,
            live.clone(),
            &review,
            audience,
            paired_device,
            no_write
        )
        .is_err()
    );
    assert_eq!(
        compare(&bridge, &path, live.clone(), &review, audience, origin).unwrap(),
        ("before".into(), false)
    );
    std::fs::write(&path, b"external").unwrap();
    assert!(
        apply(
            &bridge,
            &path,
            live.clone(),
            &review,
            audience,
            origin,
            no_write
        )
        .is_err()
    );
    std::fs::write(&path, b"before").unwrap();
    assert!(
        apply(
            &bridge,
            &path,
            live.clone(),
            &review,
            audience,
            origin,
            |_, _| Err("interrupted before native edit".into())
        )
        .is_err()
    );
    let receipt = apply(
        &bridge,
        &path,
        live.clone(),
        &review,
        audience,
        origin,
        |text, facets| {
            assert_eq!(text, "after");
            assert_eq!(facets, None);
            Ok(())
        },
    )
    .unwrap();
    let refusal = other_view.plan_decision(false).unwrap();
    vote(&mut other_view, refusal, origin, &left_key);
    review.merge(&other_view, |_| true, |_| false).unwrap();
    assert_eq!(review.outcome(), Outcome::Conflict);
    drop(bridge);
    let bridge = crate::fixture::connected_bridge(dir.path());
    assert_eq!(
        super::receipt(&bridge, &path, &review, origin).unwrap(),
        receipt
    );
    assert_eq!(
        apply(&bridge, &path, live, &review, audience, origin, no_write).unwrap(),
        receipt
    );
    assert_eq!(std::fs::read(&path).unwrap(), b"before");
}
