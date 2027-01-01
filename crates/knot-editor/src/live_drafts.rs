//! A single editor-owned offer. Only the displayed selection travels to
//! the controller; coordinates and revision stay in the source window.
use cambium::{CaretSelection, TitleBarSlot, button, el};
use domain_store::live::{self, Command, Decision, Edits, Material, TextEdit};
use knot_document::{KnotDocumentSession, retained::KnotEditor};
use knot_document::{
    KnotDocumentSurfaceState as Document, SourceStamp, TextReview,
    authoring::{Outcome, Owner as _, TextRequest},
    grant::{Grant, Limits, Operation, Span},
};
use ostiary::declaration::AppDeclaration;
use std::sync::Arc;

#[derive(Default)]
pub struct Draft {
    retained: Option<Box<Document>>,
    current: Option<Offer>,
    message: String,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Action {
    Confirm,
    Decline,
    Revoke,
}

struct Offer {
    owner: live::Owner,
    original: SourceStamp,
    selection: CaretSelection,
    text: String,
    grant: Option<Grant>,
    pending: Option<live::Request>,
    review: Option<TextReview>,
    approved: bool,
}

fn translate(edit: TextEdit) -> Operation {
    match edit {
        TextEdit::Replace {
            window,
            start,
            end,
            value,
        } => Operation::Replace(Span { window, start, end }, value),
        TextEdit::Move {
            window,
            start,
            end,
            to_window,
            offset,
        } => Operation::Move(Span { window, start, end }, to_window, offset),
        TextEdit::Copy {
            window,
            start,
            end,
            to_window,
            offset,
        } => Operation::Copy(Span { window, start, end }, to_window, offset),
    }
}

fn compare(
    doc: &Document,
    grant: Grant,
    edits: Vec<TextEdit>,
    tool: &str,
) -> Result<TextReview, String> {
    let id = grant.invocation();
    let ops = edits.into_iter().map(translate).collect();
    let proposal = grant
        .propose(id, ops)
        .map_err(|e| format!("Edits outside this selection or invalid: {e:?}"))?;
    let request = TextRequest::text(uuid::Uuid::new_v4().to_string(), tool, "knot", proposal);
    doc.review_text(request)
        .map_err(|e| format!("Cannot change this selection: {e:?}"))
}

impl Offer {
    fn valid(&self, doc: &Document, editable: bool) -> bool {
        editable
            && doc.session().source_stamp() == self.original
            && doc.session().input().caret_selection() == self.selection
    }
    fn approved(&self, doc: &Document) -> bool {
        self.approved
            && self
                .review
                .as_ref()
                .is_some_and(|r| doc.check(r.request()).is_ok())
    }
}
impl Draft {
    /// # Errors
    /// The editor must own a non-empty selection, and the resident must
    /// accept the offering app on this device.
    pub fn share(
        &mut self,
        doc: &Document,
        endpoint: String,
        app: &str,
        declaration: AppDeclaration,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> Result<(), String> {
        if self.active() {
            return Err("Withdraw the current offer first.".into());
        }
        let input = doc.session().input();
        if !input.has_selection() {
            return Err("Select the text to share first.".into());
        }
        let selection = input.caret_selection();
        let grant = doc.selected_text_grant(
            selection,
            Limits {
                windows: 1,
                read_bytes: 512 * 1024,
                operations: 65536,
                write_bytes: 512 * 1024,
            },
        )?;
        let text = grant
            .windows()
            .next()
            .ok_or("Selection missing")?
            .to_owned();
        let owner = live::Owner::share(
            endpoint,
            app,
            declaration,
            "Selected text".into(),
            Material::Text(vec![text.clone()]),
            wake,
        )?;
        self.current = Some(Offer {
            owner,
            original: doc.session().source_stamp(),
            selection,
            text,
            grant: Some(grant),
            pending: None,
            review: None,
            approved: false,
        });
        self.message =
            "Offering this selection once on this device. A tool must ask to read it.".into();
        Ok(())
    }
    pub fn active(&self) -> bool {
        self.current.is_some()
    }
    pub fn message(&self) -> &str {
        &self.message
    }
    pub fn revoke(&mut self) {
        self.retained = None;
        self.current = None;
        self.message = "Selection offer withdrawn.".into();
    }
    pub fn act(&mut self, action: Action, doc: &Document, editable: bool) {
        if action == Action::Revoke {
            self.revoke();
            return;
        }
        let Some(o) = &mut self.current else { return };
        let Some(r) = o.pending.take() else { return };
        let answer = if !o.valid(doc, editable) || !r.is_live() {
            Decision::Stale
        } else if action == Action::Decline {
            Decision::Refused("Declined in the editor".into())
        } else if matches!(r.command, Command::Read) {
            self.message = "Selection released for this review. Waiting for proposed edits.".into();
            Decision::Yes
        } else if matches!(r.command, Command::Review(_))
            && o.review
                .as_ref()
                .is_some_and(|v| doc.check(v.request()).is_ok())
        {
            self.message = "Approved this comparison. Waiting for the other editors.".into();
            o.approved = true;
            Decision::Yes
        } else {
            Decision::Stale
        };
        if answer != Decision::Yes {
            self.current = None;
            self.message = "Draft unchanged.".into()
        }
        r.reply(answer);
    }

    /// True only after an edit to this buffer. Do not trigger Save.
    pub fn poll(&mut self, doc: &mut Document, editable: bool) -> bool {
        self.poll_with(doc, editable, |_| {})
    }
    fn poll_with(
        &mut self,
        doc: &mut Document,
        editable: bool,
        install: impl FnOnce(&Document),
    ) -> bool {
        let Some(o) = &mut self.current else {
            return false;
        };
        if !o.valid(doc, editable) {
            self.revoke();
            return false;
        }
        let Some(r) = o.owner.poll() else {
            return false;
        };
        let answer = match &r.command {
            Command::Closed(message) => {
                self.message = message.clone();
                self.current = None;
                return false;
            },
            Command::Read => {
                self.message = format!(
                    "{} asks to give this selection to {} for a joint edit. Other inputs and outputs can be combined.",
                    r.caller, r.tool
                );
                o.pending = Some(r);
                return false;
            },
            Command::Review(Edits::Text(changes)) => {
                let review = o
                    .grant
                    .take()
                    .ok_or_else(|| "Selection already consumed".to_owned())
                    .and_then(|grant| compare(doc, grant, changes.clone(), &r.tool));
                match review {
                    Ok(review) => {
                        self.message = format!(
                            "{} · {} · Review these exact changes to your draft.",
                            r.caller, r.tool
                        );
                        o.review = Some(review);
                        o.pending = Some(r);
                        return false;
                    },
                    Err(why) => Decision::Refused(why),
                }
            },
            Command::Review(_) => Decision::Refused("This is a text selection".into()),
            Command::Check if o.approved(doc) => Decision::Yes,
            Command::Apply if o.approved(doc) => {
                let Some(review) = o.review.take() else {
                    r.reply(Decision::Stale);
                    self.revoke();
                    return false;
                };
                match review.apply(doc, |_| r.is_live()) {
                    Outcome::Applied(_) => Decision::Applied,
                    Outcome::Refused(why) => Decision::Refused(why),
                    Outcome::Stale => Decision::Stale,
                    _ => Decision::Unknown("Check the draft before repeating this edit".into()),
                }
            },
            _ => Decision::Stale,
        };
        let applied = answer == Decision::Applied;
        if applied {
            install(doc);
        }
        if answer != Decision::Yes {
            self.message = match &answer {
                Decision::Applied => {
                    "Applied to this draft. Use Undo to revert, or Save to keep it.".into()
                },
                Decision::Refused(why) | Decision::Unknown(why) => why.clone(),
                _ => "Offer expired or the editor changed.".into(),
            };
            self.current = None;
        }
        r.reply(answer);
        applied
    }
}

impl Draft {
    /// The retained provider keeps its own base token. Its embedding must
    /// revoke the offer when replacing the target, session or token.
    /// # Errors
    /// Refuse a missing selection or a refused local connection.
    pub fn share_editor(
        &mut self,
        editor: &KnotEditor,
        endpoint: String,
        app: &str,
        declaration: AppDeclaration,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> Result<(), String> {
        let mut copy = KnotDocumentSession::scratch("memory:offered", editor.source());
        *copy
            .input_mut()
            .map_err(|_| "The selection is not editable")? = editor.input().clone();
        let doc = Document::new(copy);
        self.share(&doc, endpoint, app, declaration, wake)?;
        self.retained = Some(Box::new(doc));
        Ok(())
    }
    pub fn act_editor(&mut self, action: Action, editor: &KnotEditor, editable: bool) {
        let Some(doc) = self.retained.take() else {
            return;
        };
        if !editable || editor.input() != doc.session().input() {
            self.revoke();
            return;
        }
        self.act(action, &doc, true);
        if self.active() {
            self.retained = Some(doc)
        }
    }
    pub fn poll_editor(&mut self, editor: &mut KnotEditor, editable: bool) -> bool {
        let Some(mut doc) = self.retained.take() else {
            return false;
        };
        if !editable || editor.input() != doc.session().input() {
            self.revoke();
            return false;
        }
        let changed = self.poll_with(&mut doc, true, |d| {
            *editor.input_mut() = d.session().input().clone()
        });
        if self.active() {
            self.retained = Some(doc)
        }
        changed
    }
}
pub fn view<S: 'static>(
    draft: &Draft,
    act: impl Fn(&mut S, Action) + Clone + 'static,
) -> TitleBarSlot<S> {
    let item = |label: &'static str, a| -> TitleBarSlot<S> {
        let cb = act.clone();
        Box::new(button(label, move |s: &mut S, _| cb(s, a)))
    };
    let mut body: Vec<TitleBarSlot<S>> = vec![Box::new(
        el("p", draft.message.clone()).attr("role", "status"),
    )];
    if let Some(offer) = &draft.current {
        if offer.pending.is_some() {
            if let Some(review) = &offer.review {
                for (heading, text) in [("Before", review.before()), ("After", review.after())] {
                    body.push(Box::new(el("h4", heading)));
                    body.push(Box::new(el("pre", text.to_owned()).attr(
                        "style",
                        "white-space:pre-wrap;max-height:26vh;overflow:auto",
                    )))
                }
                body.push(item("Approve draft edit", Action::Confirm));
            } else {
                body.push(Box::new(el("pre", offer.text.clone()).attr(
                    "style",
                    "white-space:pre-wrap;max-height:26vh;overflow:auto",
                )));
                body.push(item("Share this selection once", Action::Confirm));
            }
            body.push(item("Decline", Action::Decline));
        } else {
            body.push(item("Withdraw selection", Action::Revoke));
        }
    }
    Box::new(el("section", body).attr("aria-label", "One-use selection"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use cambium::TextCommand;
    fn working() -> (Document, Grant) {
        let mut session = KnotDocumentSession::scratch("memory:private", "left line  right");
        let editor = session.input_mut().unwrap();
        editor.set_caret_byte(5, false);
        editor.set_caret_byte(10, true);
        let doc = Document::new(session);
        let grant = doc
            .selected_text_grant(
                doc.session().input().caret_selection(),
                Limits {
                    windows: 1,
                    read_bytes: 5,
                    operations: 2,
                    write_bytes: 10,
                },
            )
            .unwrap();
        assert_eq!(grant.windows().collect::<Vec<_>>(), ["line "]);
        (doc, grant)
    }
    fn trim(end: u64) -> Vec<TextEdit> {
        vec![TextEdit::Replace {
            window: 0,
            start: 4,
            end,
            value: String::new(),
        }]
    }

    #[test]
    fn selection_only_review_and_one_undo() {
        let (mut doc, grant) = working();
        let review = compare(&doc, grant, trim(5), "tool").unwrap();
        assert_eq!(review.before(), "left line  right");
        assert_eq!(review.after(), "left line right");
        assert_eq!(doc.session().input().text(), review.before());
        assert!(matches!(
            review.apply(&mut doc, |_| true),
            Outcome::Applied(_)
        ));
        assert_eq!(doc.session().input().text(), "left line right");
        assert!(
            doc.session_mut()
                .input_mut()
                .unwrap()
                .apply(TextCommand::Undo)
        );
        assert_eq!(doc.session().input().text(), "left line  right");
    }

    #[test]
    fn an_outside_splice_and_stale_or_declined_comparisons_cannot_write() {
        let (doc, grant) = working();
        assert!(compare(&doc, grant, trim(6), "tool").is_err());
        let (mut doc, grant) = working();
        let review = compare(&doc, grant, trim(5), "tool").unwrap();
        assert!(matches!(
            review.apply(&mut doc, |_| false),
            Outcome::Refused(_)
        ));
        let (mut doc, grant) = working();
        let review = compare(&doc, grant, trim(5), "tool").unwrap();
        doc.session_mut().input_mut().unwrap().select_all();
        assert!(matches!(review.apply(&mut doc, |_| true), Outcome::Stale));
        assert_eq!(doc.session().input().text(), "left line  right");
    }
}
