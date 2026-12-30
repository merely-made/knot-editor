//! Commands for an admitted tool. The UI can keep the review without
//! keeping a live guest, the source grant or a writable owner reference.
use super::{Budget, Host, Invocation, Limits, Scope, propose};
use authoring_host::command::{
    self, Completion, EffectClass, End, Offer, Operation, Refusal, Ticket,
};
use knot_document::{
    CommittedEdit, EditReceipt, KnotDocumentSurfaceState, SourceStamp, TextReview,
    authoring::{Outcome, TextRequest},
};

pub const REVIEW: Operation = Operation {
    id: "knot:review-text",
    label: "Review proposed edits",
    schema: "knot.review-text/1",
    effect: EffectClass::Curation,
    role: "knot.review-text",
    output: "knot.text-comparison",
};

pub const APPLY: Operation = Operation {
    id: "knot:apply-reviewed-text",
    label: "Apply reviewed edits",
    schema: TextRequest::SCHEMA,
    effect: EffectClass::DomainTruth,
    role: "knot.apply-reviewed-text",
    output: "knot.edit-receipt",
};

/// The embedding host supplies the admitted artifact and its live binding
/// generation. Neither the component nor the surface can substitute bytes.
pub struct Tool<'a> {
    pub component: &'a [u8],
    pub scope: Scope,
    pub sandbox: Budget,
    pub limits: Limits,
    pub revision: u64,
    pub generation: u64,
}

pub struct ReviewOffer<'a> {
    tool: Tool<'a>,
    target: SourceStamp,
    offer: Offer,
}

pub struct Comparison {
    origin: Ticket,
    review: TextReview,
}

pub struct ApplyOffer {
    comparison: Comparison,
    offer: Offer,
}

pub type ReviewResult = Result<Option<Comparison>, String>;
pub type EditResult = Outcome<EditReceipt, String>;

impl<'a> ReviewOffer<'a> {
    /// # Errors
    /// Reject an invalid program revision or missing binding.
    pub fn capture(owner: &KnotDocumentSurfaceState, tool: Tool<'a>) -> Result<Self, Refusal> {
        Ok(Self {
            offer: REVIEW.offer(tool.revision, tool.generation)?,
            target: owner.session().source_stamp(),
            tool,
        })
    }

    pub fn invocation(&self) -> &command::Invocation {
        self.offer.invocation()
    }

    /// # Errors
    /// Reject a different invocation or provider. A failed permission or
    /// owner check is a result of this call, not a generic dispatch error.
    pub fn run(
        self,
        invocation: &command::Invocation,
        generation: u64,
        host: &Host,
        owner: &KnotDocumentSurfaceState,
        admit: impl FnOnce(&str, &SourceStamp, &Scope) -> bool,
    ) -> Result<Completion<ReviewResult>, Refusal> {
        let mut call = self.offer.activate(invocation, generation)?;
        let ticket = call.ticket().clone();
        if owner.session().source_stamp() != self.target {
            return call.finish(
                ticket,
                generation,
                End::Stale,
                Err("The source changed.".into()),
            );
        }
        let request_id = call.request_id();
        let result = propose(
            host,
            owner,
            Invocation {
                request_id: &request_id,
                component: self.tool.component,
                scope: self.tool.scope,
                sandbox: self.tool.sandbox,
                limits: self.tool.limits,
            },
            admit,
        )
        .map(|proposal| {
            proposal.map(|review| Comparison {
                review,
                origin: ticket.clone(),
            })
        });
        let end = match &result {
            Ok(_) => End::Done,
            Err(why) => End::Refused(why.clone()),
        };
        call.finish(ticket, generation, end, result)
    }
}

impl Comparison {
    pub fn review(&self) -> &TextReview {
        &self.review
    }

    pub fn origin(&self) -> &Ticket {
        &self.origin
    }

    /// Keep the original comparison for inspection. Refresh recomputes
    /// neither the guest output nor an approval for the new target.
    ///
    /// # Errors
    /// Reject touched ranges, missing history and invalid target stamps.
    pub fn refresh(
        &self,
        history: &[CommittedEdit],
        current: &KnotDocumentSurfaceState,
    ) -> Result<Self, knot_document::RefreshError> {
        let snapshot = current.session().source_snapshot();
        let id = format!("knot.refresh:{}", uuid::Uuid::new_v4());
        let review = self.review.refresh(id, history, &snapshot)?;
        Ok(Self {
            origin: self.origin.clone(),
            review,
        })
    }

    /// # Errors
    /// Refuse to bind a comparison to a replacement provider.
    pub fn offer_apply(self, generation: u64) -> Result<ApplyOffer, Refusal> {
        if generation != self.origin.generation {
            return Err(Refusal::Replaced(self.origin.role));
        }
        Ok(ApplyOffer {
            offer: APPLY.offer(self.origin.revision, generation)?,
            comparison: self,
        })
    }
}

impl ApplyOffer {
    pub fn invocation(&self) -> &command::Invocation {
        self.offer.invocation()
    }

    /// # Errors
    /// Refuse mismatched calls. Cancellation consumes the offer and never
    /// obtains access to the document.
    pub fn cancel(
        self,
        invocation: &command::Invocation,
        generation: u64,
    ) -> Result<Completion<()>, Refusal> {
        let mut call = self.offer.activate(invocation, generation)?;
        call.finish(call.ticket().clone(), generation, End::Cancelled, ())
    }

    /// # Errors
    /// Reject a substituted call or provider before performing an edit.
    /// Reauthorize the exact reviewed request, including its current base.
    pub fn apply(
        self,
        invocation: &command::Invocation,
        generation: u64,
        owner: &mut KnotDocumentSurfaceState,
        still_admitted: impl FnOnce(&TextRequest) -> bool,
    ) -> Result<Completion<EditResult>, Refusal> {
        let mut call = self.offer.activate(invocation, generation)?;
        let ticket = call.ticket().clone();
        let result = self.comparison.review.apply(owner, still_admitted);
        let end = match &result {
            Outcome::Applied(_) | Outcome::Durable(_) => End::Done,
            Outcome::Stale => End::Stale,
            Outcome::Refused(reason) => End::Refused(reason.clone()),
            // Knot's in-memory owner is synchronous. An enqueue would
            // require waiting for an owner receipt rather than forwarding Done.
            _ => End::Incomplete("The owner has not confirmed application.".into()),
        };
        call.finish(ticket, generation, end, result)
    }
}

impl crate::workspace::DesktopState {
    /// # Errors
    /// The empty desktop's placeholder is never an authoring target.
    pub fn offer_text_review<'a>(&self, tool: Tool<'a>) -> Result<ReviewOffer<'a>, Refusal> {
        if let Some(reason) = self.pack_target_unavailable() {
            return Err(Refusal::Missing(reason.into()));
        }
        ReviewOffer::capture(self.document(), tool)
    }

    /// # Errors
    /// Reject a different command, generation or document before mutation.
    /// An applied receipt is intentionally not a save receipt.
    pub fn apply_text_review(
        &mut self,
        offer: ApplyOffer,
        invocation: &command::Invocation,
        generation: u64,
        still_admitted: impl FnOnce(&TextRequest) -> bool,
    ) -> Result<Completion<EditResult>, Refusal> {
        let done = offer.apply(invocation, generation, self.document_mut(), still_admitted)?;
        if matches!(done.result, Outcome::Applied(_)) {
            self.refresh_readings();
        }
        Ok(done)
    }
}

#[cfg(test)]
mod tests;
