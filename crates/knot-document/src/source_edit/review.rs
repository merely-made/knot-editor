//! A host-side comparison. It is never sent back to a bounded guest.
use super::*;
use crate::{CommittedEdit, RefreshError};
use mere_source_edit::authoring::{Outcome, Owner, Rejection, TextRequest};

pub struct TextReview {
    original: SourceSnapshot,
    request: TextRequest,
}

impl KnotDocumentSurfaceState {
    /// # Errors
    /// Refuse stale, misrouted and uneditable sources before showing a preview.
    pub fn review_text(&self, request: TextRequest) -> Result<TextReview, Rejection<String>> {
        self.check(&request)?;
        Ok(TextReview {
            original: self.session().source_snapshot(),
            request,
        })
    }
}

impl TextReview {
    pub fn before(&self) -> &str {
        self.original.source()
    }
    pub fn after(&self) -> &str {
        self.request.operations.preview()
    }
    pub fn request(&self) -> &TextRequest {
        &self.request
    }

    /// A refresh is a new request, not an implicit retry.
    ///
    /// # Errors
    /// Refuse a touched target or a missing revision in the owner's history.
    pub fn refresh(
        &self,
        id: String,
        history: &[CommittedEdit],
        current: &SourceSnapshot,
    ) -> Result<Self, RefreshError> {
        let proposal = self.request.operations.refresh(history, current)?;
        Ok(Self {
            original: current.clone(),
            request: TextRequest::text(
                id,
                self.request.author.clone(),
                self.request.owner.clone(),
                proposal,
            ),
        })
    }

    /// The caller rechecks the current tool grant using the reviewed request,
    /// including any changed scope following refresh. Consume this review.
    pub fn apply(
        self,
        owner: &mut KnotDocumentSurfaceState,
        still_admitted: impl FnOnce(&TextRequest) -> bool,
    ) -> Outcome<EditReceipt, String> {
        if !still_admitted(&self.request) {
            return Outcome::Refused("authoring grant revoked".into());
        }
        owner.submit(&self.request)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn edit(start: usize, end: usize, text: &str) -> TextEdit {
        TextEdit {
            start,
            end,
            text: text.into(),
        }
    }

    #[test]
    fn refresh_is_comparable_and_rechecks_the_grant_at_application() {
        let mut owner =
            KnotDocumentSurfaceState::new(KnotDocumentSession::scratch("memory:a", "a b"));
        let base = owner.session().source_snapshot();
        let plan = base.propose(vec![edit(2, 3, "B")]).unwrap();
        let first = owner
            .review_text(TextRequest::text("old", "pack", "knot", plan))
            .unwrap();
        let intervening = base.propose(vec![edit(0, 0, "# ")]).unwrap();
        owner.apply_macro_batch(&intervening).unwrap();
        let latest = owner.session().source_snapshot();
        let history = [intervening.committed(latest.clone()).unwrap()];
        let fresh = first.refresh("fresh".into(), &history, &latest).unwrap();
        assert_eq!((first.before(), first.after()), ("a b", "a B"));
        assert_eq!((fresh.before(), fresh.after()), ("# a b", "# a B"));
        assert_eq!(first.apply(&mut owner, |_| true), Outcome::Stale);
        let revoked = owner.review_text(fresh.request().clone()).unwrap();
        assert!(matches!(
            revoked.apply(&mut owner, |_| false),
            Outcome::Refused(_)
        ));
        assert_eq!(owner.session().input().text(), "# a b");
        assert!(matches!(
            fresh.apply(&mut owner, |r| r.request_id == "fresh"),
            Outcome::Applied(_)
        ));
        assert_eq!(owner.session().input().text(), "# a B");
    }
}
