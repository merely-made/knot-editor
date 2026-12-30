//! Native entry point for admitted text components. The embedding host owns
//! tool admission. Neither the artifact nor its result is a grant.
use std::ops::Range;

pub use authoring_host::{Budget, Host};
pub mod commands;
pub(crate) mod desktop;
#[cfg(feature = "mere-retention")]
pub(crate) mod passages;
use cambium::CaretSelection;
use knot_document::{
    KnotDocumentSurfaceState, SourceStamp, TextReview,
    authoring::Rejection,
    grant::{Access, Grant, Limits},
};

#[derive(Clone, Debug)]
pub enum Scope {
    Selection(CaretSelection),
    Parts(Vec<Range<usize>>),
    WholeDocument,
}

pub struct Invocation<'a> {
    pub request_id: &'a str,
    pub component: &'a [u8],
    pub scope: Scope,
    pub sandbox: Budget,
    pub limits: Limits,
}

/// Produce a private comparison. Grant checks are over the exact code and
/// current target; the component sees neither its address nor the base stamp.
///
/// # Errors
/// Reject a denied grant, stale selection, invalid reply or execution failure.
pub fn propose(
    host: &Host,
    owner: &KnotDocumentSurfaceState,
    invocation: Invocation<'_>,
    admit: impl FnOnce(&str, &SourceStamp, &Scope) -> bool,
) -> Result<Option<TextReview>, String> {
    let digest = proofs::Hash::sha256(invocation.component).to_oci();
    let session = owner.session();
    if !admit(&digest, &session.source_stamp(), &invocation.scope) {
        return Err("Component access refused".into());
    }
    let open = |access| {
        Grant::open(session.source_snapshot(), access, invocation.limits)
            .map_err(|why| format!("Source grant refused: {why:?}"))
    };
    let grant = match invocation.scope {
        Scope::Selection(selection) => owner.selected_text_grant(selection, invocation.limits)?,
        Scope::WholeDocument => open(Access::WholeDocument)?,
        Scope::Parts(parts) => open(Access::Selected(parts))?,
    };
    let request = host
        .text_request(
            invocation.component,
            invocation.sandbox,
            grant,
            invocation.request_id,
            &digest,
            "knot",
        )
        .map_err(|error| error.to_string())?;
    request
        .map(|r| {
            owner.review_text(r).map_err(|e| match e {
                Rejection::Refused(reason) => reason,
                Rejection::Stale => "The source has changed".into(),
            })
        })
        .transpose()
}

#[cfg(test)]
mod tests {
    use super::*;
    use knot_document::{KnotDocumentSession, authoring::Outcome};

    #[test]
    #[ignore = "requires Graphshell's line-endings component via AUTHORING_COMPONENT"]
    fn a_real_guest_cannot_edit_or_read_outside_the_grant() {
        let bytes = std::fs::read(std::env::var_os("AUTHORING_COMPONENT").unwrap()).unwrap();
        let host = Host::new().unwrap();
        let before = "private\r\n雪\r\nend\r\n";
        let mut owner =
            KnotDocumentSurfaceState::new(KnotDocumentSession::scratch("memory:host", before));
        let invoke = || Invocation {
            request_id: "one",
            component: &bytes,
            scope: Scope::Parts(std::iter::once(9..14).collect()),
            sandbox: Budget::pure(),
            limits: Limits {
                windows: 1,
                read_bytes: 5,
                operations: 1,
                write_bytes: 1,
            },
        };
        assert!(propose(&host, &owner, invoke(), |_, _, _| false).is_err());
        let review = propose(&host, &owner, invoke(), |digest, target, scope| {
            digest == proofs::Hash::sha256(&bytes).to_oci()
                && target.document == "memory:host"
                && matches!(scope, Scope::Parts(_))
        })
        .unwrap()
        .unwrap();
        assert_eq!(review.before(), before);
        assert_eq!(review.after(), "private\r\n雪\nend\r\n");
        assert_eq!(owner.session().input().text(), before);
        let result = review.apply(&mut owner, |request| {
            request.author == proofs::Hash::sha256(&bytes).to_oci()
        });
        assert!(matches!(result, Outcome::Applied(_)));
        assert_eq!(owner.session().input().text(), "private\r\n雪\nend\r\n");
    }
}
