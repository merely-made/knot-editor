use super::*;
use kernel::workspace;
use mere::{
    PROV_WAS_ATTRIBUTED_TO, RDF_REIFIES,
    checkpoint::Context,
    profile::intern::TermId,
    reifier::statement_id_from_reifier,
};
use oxrdf::{NamedOrBlankNode, Term};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Side {
    Outgoing,
    Incoming,
    Passage,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    PutBack,
    Remove { statement: String },
}

/// One relationship that differs between a kept version and the live document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Difference {
    pub side: Side,
    pub line: String,
    /// What this person may do about it, or why nothing is offered.
    pub choice: Result<Choice, String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    pub change: Change,
    pub member: Uuid,
    pub incoming: bool,
    pub predicate: TermId,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Claim {
    subject: String,
    predicate: String,
    object: String,
    actor: Option<String>,
    id: String,
}

impl Claim {
    fn says(&self, other: &Self) -> bool {
        (&self.subject, &self.predicate, &self.object, &self.actor)
            == (&other.subject, &other.predicate, &other.object, &other.actor)
    }
}

fn claims(context: &Context) -> Vec<Claim> {
    let id = |subject: &NamedOrBlankNode| match subject {
        NamedOrBlankNode::NamedNode(n) => statement_id_from_reifier(n.as_str()).ok().flatten(),
        _ => None,
    };
    let actors: BTreeMap<_, _> = context
        .quads()
        .iter()
        .filter(|q| q.predicate.as_str() == PROV_WAS_ATTRIBUTED_TO)
        .filter_map(|q| match &q.object {
            Term::NamedNode(actor) => Some((id(&q.subject)?, actor.as_str().to_owned())),
            _ => None,
        })
        .collect();
    let mut found: Vec<_> = context
        .quads()
        .iter()
        .filter(|q| q.predicate.as_str() == RDF_REIFIES)
        .filter_map(|q| {
            let Term::Triple(t) = &q.object else {
                return None;
            };
            let (NamedOrBlankNode::NamedNode(subject), Term::NamedNode(object)) =
                (&t.subject, &t.object)
            else {
                return None;
            };
            let id = id(&q.subject)?;
            Some(Claim {
                subject: subject.as_str().to_owned(),
                predicate: t.predicate.as_str().to_owned(),
                object: object.as_str().to_owned(),
                actor: actors.get(&id).cloned(),
                id,
            })
        })
        .collect();
    found.sort();
    found
}

impl Projection {
    fn member(&self, name: &str) -> Result<Uuid, String> {
        let mut found = self
            .showings
            .iter()
            .flat_map(|(address, nodes)| nodes.iter().map(move |node| (address, node)))
            .filter(|(address, (node, resource))| {
                address.as_str() == name
                    || resource.as_deref() == Some(name)
                    || name == format!("urn:uuid:{node}")
            })
            .map(|(_, (node, _))| *node);
        match (found.next(), found.next()) {
            (Some(only), None) => Ok(only),
            (None, _) => Err("The other end is no longer in this graph".into()),
            _ => Err("Several items share the other end's address".into()),
        }
    }

    fn differences(
        &self,
        kept: &pandect::document::Capture,
        live: &pandect::document::Capture,
    ) -> Vec<Difference> {
        let own = |c: &pandect::document::Capture| {
            [
                c.context.scope().selection.clone(),
                c.binding.resource.clone(),
                c.binding.showing.clone(),
            ]
        };
        let ends: BTreeSet<_> = own(kept).into_iter().chain(own(live)).collect();
        let (before, after) = (claims(&kept.context), claims(&live.context));
        let missing = before
            .iter()
            .filter(|c| !after.iter().any(|other| other.says(c)))
            .map(|c| (c, false));
        let added = after
            .iter()
            .filter(|c| !before.iter().any(|other| other.says(c)))
            .map(|c| (c, true));
        let mut differences: Vec<_> = missing
            .chain(added)
            .map(|(claim, live)| self.difference(claim, live, &ends))
            .collect();
        differences.sort_by(|a, b| (a.side, &a.line).cmp(&(b.side, &b.line)));
        differences.dedup();
        differences
    }

    fn difference(&self, claim: &Claim, live: bool, ends: &BTreeSet<String>) -> Difference {
        let (side, other) = if ends.contains(&claim.subject) {
            (Side::Outgoing, &claim.object)
        } else if ends.contains(&claim.object) {
            (Side::Incoming, &claim.subject)
        } else {
            (Side::Passage, &claim.object)
        };
        let predicate = incipit::relations::EDITABLE_RELATIONS
            .into_iter()
            .find(|id| workspace::iri(*id) == claim.predicate);
        let name = predicate.map_or(claim.predicate.as_str(), |id| {
            incipit::relations::relation_label(id)
        });
        let when = if live { "Only live" } else { "Only in this version" };
        let line = match side {
            Side::Outgoing => format!("{when}: this document, {name}, {other}"),
            Side::Incoming => format!("{when}: {other}, {name}, this document"),
            Side::Passage => format!("{when}: {}, {name}, {}", claim.subject, claim.object),
        };
        let choice = if side == Side::Passage {
            Err("Open that passage to change its relationships".into())
        } else if claim.actor.as_deref() != Some(self.author.as_str()) {
            Err("Someone else or another tool recorded this".into())
        } else if let Some(predicate) = predicate {
            self.member(other).map(|member| Choice {
                change: if live {
                    Change::Remove {
                        statement: claim.id.clone(),
                    }
                } else {
                    Change::PutBack
                },
                member,
                incoming: side == Side::Incoming,
                predicate,
            })
        } else {
            Err("This kind of relationship cannot be edited here".into())
        };
        Difference { side, line, choice }
    }
}

impl Versions {
    pub fn relation_differences(
        &self,
        id: &str,
        path: &Path,
        source: Snapshot,
    ) -> Result<Vec<Difference>, String> {
        let state = self.0.lock().map_err(err)?;
        let keys = state.keys.as_ref().ok_or(LOCKED)?;
        let graph = state.graph.as_ref().ok_or("Document graph unavailable")?;
        let version = keys.historical(id.parse().map_err(err)?)?;
        let journal = keys.journal()?;
        let document = journal.lookup(path)?.ok_or("Missing document binding")?;
        let (generation, _) = journal.next(document)?;
        let (live, _, _) = graph.observe(keys, self.1, document, generation, source)?;
        Ok(graph.differences(version.capture(), &live))
    }

    /// Confirms that a reviewed relationship choice still describes both sides.
    pub fn confirm_relation(
        &self,
        id: &str,
        path: &Path,
        source: Snapshot,
        reviewed: &Difference,
    ) -> Result<Choice, String> {
        let choice = reviewed.choice.clone()?;
        if !self
            .relation_differences(id, path, source)?
            .contains(reviewed)
        {
            return Err("The relationships changed. Compare with live again.".into());
        }
        Ok(choice)
    }
}
