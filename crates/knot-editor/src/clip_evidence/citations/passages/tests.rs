use super::*;
use knot_document::{SourceSnapshot, SourceStamp, grant::*};

const ADDRESS: &str = "file:///local/notes.djot";

#[test]
fn complete_replacement_requires_specific_owner_evidence() {
    let root = tempfile::tempdir().unwrap();
    let index = KnotClipCitationIndex::new(root.path());
    let held = index
        .retain_passage(ADDRESS, "snow", 0..4, Retention::Keep, None)
        .unwrap();
    let installed = change(
        "snow",
        vec![Operation::Replace(
            Span {
                window: 0,
                start: 0,
                end: 4,
            },
            "rains".into(),
        )],
    );
    index.record_change(&installed).unwrap();
    assert!(index.passages(ADDRESS, "rains").unwrap().is_empty());
    let proposal = installed
        .before()
        .propose(vec![knot_document::TextEdit {
            start: 0,
            end: 4,
            text: "rains".into(),
        }])
        .unwrap();
    let attest =
        |reference| index.attest_replacement(&held.part.id, reference, &installed, &proposal);
    assert!(attest("").is_err());
    assert_eq!(attest("decision:4").unwrap().part, held.part);
    let current = index.passages(ADDRESS, "rains").unwrap();
    assert_eq!(current[0].part.original.selector, 0..4);
    assert_eq!(current[0].range, 0..5);
    assert_eq!(
        current[0].continuity_evidence.as_deref(),
        Some("decision:4")
    );
}

fn change(source: &str, ops: Vec<Operation>) -> knot_document::CommittedEdit {
    let snapshot = SourceSnapshot::capture(
        SourceStamp {
            document: ADDRESS.into(),
            instance: 2,
            revision: 1,
        },
        source,
    );
    let grant = Grant::open(
        snapshot.clone(),
        Access::WholeDocument,
        Limits {
            windows: 1,
            read_bytes: 256,
            operations: 4,
            write_bytes: 256,
        },
    )
    .unwrap();
    let invocation = grant.invocation();
    let plan = grant.propose(invocation, ops).unwrap();
    let result = plan.application(snapshot.stamp(), source).unwrap();
    plan.committed(SourceSnapshot::capture(result.receipt.result, &result.text))
        .unwrap()
}

#[test]
fn an_explicit_move_reopens_but_a_copy_surviving_a_rewrite_cannot_inherit() {
    let root = tempfile::tempdir().unwrap();
    let index = KnotClipCitationIndex::new(root.path());
    let before = "snow\nend\n";
    let retained = Retention::Named("weather".into());
    assert!(index.passages(ADDRESS, before).unwrap().is_empty());
    let named = index
        .retain_passage(ADDRESS, before, 0..4, retained, None)
        .unwrap();
    index
        .record(&KnotClipCitationRecordV1 {
            document_address: ADDRESS.into(),
            revision: revision(before),
            authored_range: 0..4,
            authored_passage: "snow".into(),
            provenance: serde_json::json!({"source_url":"urn:offline:test","evidence":[]}),
        })
        .unwrap();
    let span = Span {
        window: 0,
        start: 0,
        end: 4,
    };
    let moved = change(before, vec![Operation::Move(span, 0, 9)]);
    index.record_change(&moved).unwrap();
    let reopened = KnotClipCitationIndex::new(root.path());
    let now = moved.after().source();
    assert_eq!(now, "\nend\nsnow");
    let citations = reopened.citations(ADDRESS, now).unwrap();
    assert_eq!(citations[0].range, Some(5..9));
    assert_eq!(citations[0].record.authored_range, 0..4);
    assert!(
        reopened
            .passages(ADDRESS, now)
            .unwrap()
            .iter()
            .any(|p| p.moved && p.part == named.part)
    );
    let copy = change(
        before,
        vec![
            Operation::Copy(span, 0, 9),
            Operation::Replace(span, "rain".into()),
        ],
    );
    index.record_change(&copy).unwrap();
    let current = copy.after().source();
    assert_eq!(current, "rain\nend\nsnow");
    assert_eq!(reopened.citations(ADDRESS, current).unwrap()[0].range, None);
    let derived = reopened.passages(ADDRESS, current).unwrap();
    assert_eq!(derived.len(), 2);
    assert!(
        derived
            .iter()
            .all(|p| p.part.derived_from.is_some() && p.part.id != named.part.id)
    );
    let other = index
        .retain_passage("memory:copy", "snow", 0..4, Retention::Keep, Some(&named))
        .unwrap();
    assert_eq!(other.part.derived_from, Some(named.part.id));
    assert_eq!(
        index.citations(ADDRESS, before).unwrap()[0].range,
        Some(0..4)
    );
}
