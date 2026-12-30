use super::*;
use command::Status;
use knot_document::{KnotDocumentSession, TextEdit};

fn capture<'a>(owner: &KnotDocumentSurfaceState, component: &'a [u8]) -> ReviewOffer<'a> {
    ReviewOffer::capture(owner, tool(component)).unwrap()
}

fn tool(component: &[u8]) -> Tool<'_> {
    Tool {
        component,
        scope: Scope::Parts(std::iter::once(9..14).collect()),
        sandbox: Budget::pure(),
        limits: Limits {
            windows: 1,
            read_bytes: 5,
            operations: 1,
            write_bytes: 1,
        },
        revision: 7,
        generation: 9,
    }
}

fn owner() -> KnotDocumentSurfaceState {
    KnotDocumentSurfaceState::new(KnotDocumentSession::scratch(
        "memory:secret",
        "private\r\n雪\r\nend\r\n",
    ))
}

#[test]
#[ignore = "requires the line-endings component via AUTHORING_COMPONENT"]
fn desktop_command_keeps_the_artifact_and_grant_out_of_the_invocation() {
    let component = std::fs::read(std::env::var_os("AUTHORING_COMPONENT").unwrap()).unwrap();
    let host = Host::new().unwrap();
    let mut desktop = crate::workspace::DesktopState::new(
        KnotDocumentSession::scratch("memory:desktop", "private\r\n雪\r\nend\r\n"),
        cambium_genet_winit_host::WindowCommands::new(),
    );
    let offer = desktop.offer_text_review(tool(&component)).unwrap();
    let invocation = offer.invocation().clone();
    assert_eq!(invocation.arguments.len(), 8);
    let reviewed = offer
        .run(&invocation, 9, &host, desktop.document(), |_, _, _| true)
        .unwrap();
    let comparison = reviewed.result.unwrap().unwrap();
    let expected = comparison.review().request().request_id.clone();
    let apply = comparison.offer_apply(9).unwrap();
    let invocation = apply.invocation().clone();
    let receipt = desktop
        .apply_text_review(apply, &invocation, 9, |request| {
            request.request_id == expected
        })
        .unwrap();
    assert_ne!(receipt.ticket, reviewed.ticket);
    assert!(matches!(receipt.result, Outcome::Applied(_)));
    assert_eq!(
        desktop.document().session().input().text(),
        "private\r\n雪\nend\r\n"
    );
}

#[test]
fn recheck_before_reading_even_when_the_text_matches() {
    let host = Host::new().unwrap();
    let source = owner();
    let offer = capture(&source, &[]);
    let invocation = offer.invocation().clone();
    let result = offer
        .run(&invocation, 9, &host, &owner(), |_, _, _| {
            panic!("disclosed a stale source")
        })
        .unwrap();
    assert_eq!(result.status, Some(Status::Stale));
    assert!(result.result.is_err());
    let offer = capture(&source, &[]);
    assert!(
        offer
            .run(&invocation, 9, &host, &source, |_, _, _| panic!(
                "replayed an offer"
            ))
            .is_err()
    );
    let offer = capture(&source, &[]);
    let invocation = offer.invocation().clone();
    assert!(
        offer
            .run(&invocation, 10, &host, &source, |_, _, _| panic!(
                "replaced provider"
            ))
            .is_err()
    );
}

#[test]
#[ignore = "requires the line-endings component via AUTHORING_COMPONENT"]
fn named_commands_compare_cancel_refresh_and_apply_only_the_admitted_edit() {
    let component = std::fs::read(std::env::var_os("AUTHORING_COMPONENT").unwrap()).unwrap();
    let host = Host::new().unwrap();
    let mut source = owner();
    let compare = |source: &KnotDocumentSurfaceState| {
        let offer = capture(source, &component);
        let invocation = offer.invocation().clone();
        assert_eq!(invocation.id, REVIEW.id);
        let result = offer
            .run(&invocation, 9, &host, source, |_, stamp, scope| {
                stamp.document == "memory:secret" && matches!(scope, Scope::Parts(_))
            })
            .unwrap();
        assert_eq!(result.status, Some(Status::Done));
        let comparison = result.result.unwrap().unwrap();
        assert_eq!(comparison.origin(), &result.ticket);
        assert_eq!(comparison.review().before(), "private\r\n雪\r\nend\r\n");
        assert_eq!(comparison.review().after(), "private\r\n雪\nend\r\n");
        comparison
    };
    let original = source.session().source_snapshot();
    let cancel = compare(&source).offer_apply(9).unwrap();
    let invocation = cancel.invocation().clone();
    assert_eq!(cancel.cancel(&invocation, 9).unwrap().status, None);
    assert!(compare(&source).offer_apply(10).is_err());
    let denied = compare(&source).offer_apply(9).unwrap();
    let invocation = denied.invocation().clone();
    assert!(matches!(
        denied
            .apply(&invocation, 9, &mut source, |_| false)
            .unwrap()
            .result,
        Outcome::Refused(_)
    ));
    assert_eq!(source.session().source_stamp(), *original.stamp());

    let comparison = compare(&source);
    let intervening = original
        .propose(vec![TextEdit {
            start: 0,
            end: 0,
            text: "# ".into(),
        }])
        .unwrap();
    source.apply_macro_batch(&intervening).unwrap();
    let history = [intervening
        .committed(source.session().source_snapshot())
        .unwrap()];
    let refreshed = comparison.refresh(&history, &source).unwrap();
    assert_ne!(
        comparison.review().request().request_id,
        refreshed.review().request().request_id
    );
    assert_ne!(comparison.review().after(), refreshed.review().after());
    let stale = comparison.offer_apply(9).unwrap();
    let invocation = stale.invocation().clone();
    assert_eq!(
        stale
            .apply(&invocation, 9, &mut source, |_| true)
            .unwrap()
            .status,
        Some(Status::Stale)
    );
    let expected = refreshed.review().request().clone();
    let apply = refreshed.offer_apply(9).unwrap();
    let invocation = apply.invocation().clone();
    assert_eq!(invocation.id, APPLY.id);
    let result = apply
        .apply(&invocation, 9, &mut source, |request| {
            request.request_id == expected.request_id
                && request.author == expected.author
                && request.expected == expected.expected
                && request.operations.edits() == expected.operations.edits()
        })
        .unwrap();
    assert_eq!(result.ticket.revision, 7);
    assert_eq!(result.status, Some(Status::Done));
    assert!(matches!(result.result, Outcome::Applied(_)));
    assert_eq!(source.session().input().text(), "# private\r\n雪\nend\r\n");
}
