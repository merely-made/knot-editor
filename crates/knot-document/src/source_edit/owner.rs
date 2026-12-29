use super::*;
use mere_source_edit::authoring::{Outcome, Owner, Rejection, TextRequest};
use mere_source_edit::grant::{Access, Grant, Limits};

impl KnotDocumentSurfaceState {
    pub(super) fn note_source_batch(&mut self, proposal: &Proposal) {
        self.note_accepted_edit();
        if let Some(hooks) = &self.checkpoints {
            let tracked = proposal
                .committed(self.session().source_snapshot())
                .map_err(|error| error.to_string())
                .and_then(|edit| hooks.committed_edit(&edit));
            if let Err(error) = tracked {
                self.checkpoint_status = Some(error);
            }
        }
    }

    /// # Errors
    /// Reject a moved selection, stale proposal, IME or read-only document.
    pub fn apply_selected_text(
        &mut self,
        proposal: &Proposal,
        selection: CaretSelection,
    ) -> Result<EditReceipt, String> {
        let changed = self.session().input().text() != proposal.preview();
        let receipt = self
            .session_mut()
            .apply_source_proposal(proposal, selection)?;
        if changed {
            self.note_source_batch(proposal);
        }
        Ok(receipt)
    }

    /// Supply a component only the captured selection, even if it is empty.
    /// The whole-document grant is a distinct caller decision.
    ///
    /// # Errors
    /// Refuses changed selections, invalid positions and over-budget disclosures.
    pub fn selected_text_grant(
        &self,
        selection: CaretSelection,
        limits: Limits,
    ) -> Result<Grant, String> {
        let range = self.session().checked_selection_range(selection)?;
        Grant::open(
            self.session().source_snapshot(),
            Access::Selected(std::iter::once(range).collect()),
            limits,
        )
        .map_err(|why| format!("selection grant refused: {why:?}"))
    }
}

impl Owner<TextRequest> for KnotDocumentSurfaceState {
    type Receipt = EditReceipt;
    type Failure = String;

    fn check(&self, request: &TextRequest) -> Result<(), Rejection<String>> {
        let session = self.session();
        request.check_text("knot", &session.source_stamp(), session.input().text())?;
        session
            .check_proposal_authority()
            .map_err(Rejection::Refused)
    }

    fn submit(&mut self, request: &TextRequest) -> Outcome<EditReceipt, String> {
        if let Err(rejection) = self.check(request) {
            return rejection.into();
        }
        match self.apply_macro_batch(&request.operations) {
            Ok(receipt) => Outcome::Applied(receipt),
            Err(reason) => Outcome::Refused(reason),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_matching_owner_can_apply_and_replay_is_stale() {
        let mut owner =
            KnotDocumentSurfaceState::new(KnotDocumentSession::scratch("memory:request", "room"));
        let base = owner.session().source_snapshot();
        let proposal = base
            .propose(vec![TextEdit {
                start: 0,
                end: 1,
                text: "b".into(),
            }])
            .unwrap();
        let mut request = TextRequest::text("1", "pack", "other", proposal);
        assert!(matches!(owner.submit(&request), Outcome::Refused(_)));
        request.owner = "knot".into();
        owner.check(&request).unwrap();
        assert_eq!(owner.session().input().text(), "room");
        assert!(matches!(owner.submit(&request), Outcome::Applied(_)));
        assert_eq!(owner.submit(&request), Outcome::Stale);
        assert_eq!(owner.session().input().text(), "boom");
    }
}
