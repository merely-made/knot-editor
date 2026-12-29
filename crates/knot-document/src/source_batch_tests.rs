use super::*;
use crate::KnotDocumentIntentV1;
use cambium::{CaretAffinity, CaretPosition};

const SOURCE: &str = "one two three four five";

fn caret(byte: usize) -> CaretSelection {
    let at = CaretPosition {
        byte,
        affinity: CaretAffinity::Downstream,
    };
    CaretSelection {
        anchor: at,
        focus: at,
    }
}

fn span(anchor: usize, focus: usize) -> CaretSelection {
    CaretSelection {
        anchor: CaretPosition {
            byte: anchor,
            affinity: CaretAffinity::Downstream,
        },
        focus: CaretPosition {
            byte: focus,
            affinity: CaretAffinity::Downstream,
        },
    }
}

fn edit(start: usize, end: usize, text: &str) -> TextEdit {
    TextEdit {
        start,
        end,
        text: text.into(),
    }
}

fn three_edits() -> Vec<TextEdit> {
    vec![edit(8, 13, "3"), edit(0, 3, "1"), edit(19, 23, "5")]
}

fn session_at(selection: CaretSelection) -> KnotDocumentSession {
    let mut session = KnotDocumentSession::scratch("memory:batch", SOURCE);
    session.editor.apply_layout_selection(selection);
    session
}

#[test]
fn grant_reveals_only_the_live_selection_and_returns_absolute_owner_edits() {
    use crate::grant::{Limits, Operation, Span};
    let surface = KnotDocumentSurfaceState::new(session_at(span(7, 4)));
    let limits = Limits {
        windows: 1,
        read_bytes: 3,
        operations: 1,
        write_bytes: 3,
    };
    assert!(surface.selected_text_grant(span(0, 3), limits).is_err());
    let grant = surface.selected_text_grant(span(7, 4), limits).unwrap();
    assert_eq!(grant.windows().collect::<Vec<_>>(), ["two"]);
    let id = grant.invocation();
    let proposal = grant
        .propose(
            id,
            vec![Operation::Replace(
                Span {
                    window: 0,
                    start: 0,
                    end: 3,
                },
                "2".into(),
            )],
        )
        .unwrap();
    assert_eq!(proposal.edits(), &[edit(4, 7, "2")]);
    assert_eq!(proposal.preview(), "one 2 three four five");
    assert_eq!(surface.session().input().text(), SOURCE);
}

fn undo(session: &mut KnotDocumentSession) {
    session
        .apply(KnotDocumentIntentV1::Edit(TextCommand::Undo))
        .unwrap();
}

#[test]
fn a_three_range_batch_is_one_undo_step_and_redo_reapplies_it() {
    let mut session = session_at(caret(5));
    let stamp = session.source_stamp();
    let proposal = session.source_snapshot().propose(three_edits()).unwrap();
    let receipt = session.apply_source_batch(&proposal).unwrap();
    assert_eq!(session.input().text(), "1 two 3 four 5");
    assert_eq!(receipt.base, stamp);
    assert_eq!(receipt.result, session.source_stamp());
    assert_eq!(receipt.ranges.len(), 3);
    assert_eq!(session.input().caret_selection(), caret(3));

    undo(&mut session);
    assert_eq!(session.input().text().as_bytes(), SOURCE.as_bytes());
    assert_eq!(session.input().caret_selection(), caret(5));
    assert!(!session.input().can_undo());
    session
        .apply(KnotDocumentIntentV1::Edit(TextCommand::Redo))
        .unwrap();
    assert_eq!(session.input().text(), "1 two 3 four 5");
    assert!(session.apply_source_batch(&proposal).is_err());
}

#[test]
fn typing_after_a_batch_is_its_own_undo_step() {
    let mut session = session_at(caret(23));
    let proposal = session.source_snapshot().propose(three_edits()).unwrap();
    session.apply_source_batch(&proposal).unwrap();
    session
        .apply(KnotDocumentIntentV1::Edit(TextCommand::Insert("!".into())))
        .unwrap();
    undo(&mut session);
    assert_eq!(session.input().text(), "1 two 3 four 5");
    undo(&mut session);
    assert_eq!(session.input().text(), SOURCE);
}

#[test]
fn the_selection_maps_before_between_inside_and_after_the_edits() {
    for (before, after) in [
        (caret(0), caret(0)),
        (caret(5), caret(3)),
        (caret(10), caret(7)),
        (caret(16), caret(10)),
        (caret(23), caret(14)),
        (span(4, 7), span(2, 5)),
        (span(7, 4), span(5, 2)),
        (span(5, 10), caret(7)),
    ] {
        let mut session = session_at(before);
        let proposal = session.source_snapshot().propose(three_edits()).unwrap();
        session.apply_source_batch(&proposal).unwrap();
        assert_eq!(session.input().caret_selection(), after, "from {before:?}");
        undo(&mut session);
        assert_eq!(session.input().caret_selection(), before);
    }
}

#[test]
fn multibyte_sources_round_trip_through_a_batch() {
    let source = "日本 \"語\" 👩‍🚀 \"x\" end";
    let mut session = KnotDocumentSession::scratch("memory:cjk", source);
    let end = source.len() - "end".len();
    session.editor.apply_layout_selection(caret(end));
    let quotes: Vec<usize> = source.match_indices('"').map(|(i, _)| i).collect();
    let edits = quotes
        .iter()
        .enumerate()
        .map(|(n, &i)| edit(i, i + 1, if n % 2 == 0 { "\u{201c}" } else { "\u{201d}" }))
        .collect();
    let proposal = session.source_snapshot().propose(edits).unwrap();
    session.apply_source_batch(&proposal).unwrap();
    let curly = "日本 \u{201c}語\u{201d} 👩‍🚀 \u{201c}x\u{201d} end";
    assert_eq!(session.input().text(), curly);
    assert_eq!(session.input().caret_selection(), caret(end + 8));
    undo(&mut session);
    assert_eq!(session.input().text().as_bytes(), source.as_bytes());
    assert_eq!(session.input().caret_selection(), caret(end));
}

#[test]
fn refusals_leave_the_buffer_selection_and_journal_unchanged() {
    let unchanged = |session: &KnotDocumentSession| {
        assert_eq!(session.input().text(), SOURCE);
    };

    let mut read_only = KnotDocumentSession::read_only("memory:r", SOURCE);
    let proposal = read_only.source_snapshot().propose(three_edits()).unwrap();
    let why = read_only.apply_source_batch(&proposal).unwrap_err();
    assert!(why.contains("read-only"), "{why}");
    unchanged(&read_only);

    let mut composing = session_at(caret(5));
    let proposal = composing.source_snapshot().propose(three_edits()).unwrap();
    composing
        .apply(KnotDocumentIntentV1::Edit(TextCommand::SetComposition {
            text: "未".into(),
            selection: None,
        }))
        .unwrap();
    let why = composing.apply_source_batch(&proposal).unwrap_err();
    assert!(why.contains("composition"), "{why}");
    unchanged(&composing);

    let mut stale = session_at(caret(5));
    let proposal = stale.source_snapshot().propose(three_edits()).unwrap();
    for command in [TextCommand::Insert("x".into()), TextCommand::Undo] {
        stale.apply(KnotDocumentIntentV1::Edit(command)).unwrap();
    }
    let why = stale.apply_source_batch(&proposal).unwrap_err();
    assert!(why.contains("stale"), "{why}");
    unchanged(&stale);
    assert_eq!(stale.input().caret_selection(), caret(5));

    let mut forged = session_at(caret(5));
    let fake = SourceSnapshot::capture(forged.source_stamp(), "uno two three four five");
    let proposal = fake.propose(three_edits()).unwrap();
    let why = forged.apply_source_batch(&proposal).unwrap_err();
    assert!(why.contains("source changed"), "{why}");
    unchanged(&forged);
    assert!(!forged.input().can_undo());
}

#[test]
fn empty_and_overlapping_batches_are_refused_before_the_session() {
    let session = session_at(caret(0));
    let snapshot = session.source_snapshot();
    assert_eq!(
        snapshot.propose(Vec::new()).unwrap_err().to_string(),
        "empty edit batch"
    );
    let overlap = snapshot
        .propose(vec![edit(0, 5, "a"), edit(4, 7, "b")])
        .unwrap_err();
    assert!(overlap.to_string().contains("overlapping"));
    let same_start = snapshot
        .propose(vec![edit(3, 3, "a"), edit(3, 3, "b")])
        .unwrap_err();
    assert!(same_start.to_string().contains("same-start"));
    assert_eq!(session.input().text(), SOURCE);
}
