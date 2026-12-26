//! The approvals of source mappings a graph holds (MEDULLA-SRC-AUTH-R003.8).
//!
//! An operator approves a `vg:VirtualMapping` with a document that states `vg:approved true`. The
//! approval covers what the operators' documents say about the mapping, its field pairs, its
//! contract, the source of the contract and the endpoint of the source. The record of it is
//! stored with the schema sources of the graph and holds the digest of all that. Every change of
//! the sources and every load compares again. An approval that ended stays ended, also when the
//! statement that ended it is taken back: only an operator approves, by putting a document that
//! states the approval in place once more.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::Arc;

use medulla_method_contract::contract::Digest256;
use medulla_method_contract::transition_refused::{
    transition, Edge, MachineDef, MachineEvent, MachineState, TransitionRefused,
};
use oxrdf::{NamedOrBlankNode, Term, Triple};
use serde::{Deserialize, Serialize};

use super::parsed::{parsed_document, ParsedDocument};
use super::GraphSchemaSource;

/// Where the approval of a source mapping stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceApprovalState {
    /// No approval is on record.
    Proposed,
    /// An operator approved the mapping, and nothing it covers has changed since.
    Approved,
    /// Something the approval covers was changed or added to. Only another approval ends this state.
    Ended,
}

impl MachineState for SourceApprovalState {
    fn stored(self) -> &'static str {
        match self {
            Self::Proposed => "proposed",
            Self::Approved => "approved",
            Self::Ended => "ended",
        }
    }
}

/// An event of `SourceApprovalMachine`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SourceApprovalEvent {
    /// An operator puts a document in place that states the approval.
    Approve,
    /// Something the approval covers is no longer what it was.
    ChangeCovered,
    /// No document of an operator states the approval any more.
    Retract,
}

impl MachineEvent for SourceApprovalEvent {
    fn name(self) -> &'static str {
        match self {
            Self::Approve => "Approve",
            Self::ChangeCovered => "ChangeCovered",
            Self::Retract => "Retract",
        }
    }
}

/// Guard of `SourceApprovalMachine`: no other document adds a statement about anything the approval covers.
pub const ONLY_OPERATOR_STATEMENTS: &str = "only_operator_statements";

/// `SourceApprovalMachine`: the closed edge table. Every other pair is refused.
pub static SOURCE_APPROVAL_MACHINE: MachineDef<
    SourceApprovalState,
    SourceApprovalEvent,
    &'static str,
> = MachineDef {
    name: "SourceApprovalMachine",
    states: &[
        SourceApprovalState::Proposed,
        SourceApprovalState::Approved,
        SourceApprovalState::Ended,
    ],
    initial: SourceApprovalState::Proposed,
    terminals: &[],
    events: &[
        SourceApprovalEvent::Approve,
        SourceApprovalEvent::ChangeCovered,
        SourceApprovalEvent::Retract,
    ],
    guards: &[ONLY_OPERATOR_STATEMENTS],
    edges: &[
        Edge {
            id: "A01",
            from: SourceApprovalState::Proposed,
            event: SourceApprovalEvent::Approve,
            guard: Some(ONLY_OPERATOR_STATEMENTS),
            to: SourceApprovalState::Approved,
        },
        Edge {
            id: "A02",
            from: SourceApprovalState::Proposed,
            event: SourceApprovalEvent::Approve,
            guard: None,
            to: SourceApprovalState::Ended,
        },
        Edge {
            id: "A03",
            from: SourceApprovalState::Approved,
            event: SourceApprovalEvent::Approve,
            guard: Some(ONLY_OPERATOR_STATEMENTS),
            to: SourceApprovalState::Approved,
        },
        Edge {
            id: "A04",
            from: SourceApprovalState::Approved,
            event: SourceApprovalEvent::Approve,
            guard: None,
            to: SourceApprovalState::Ended,
        },
        Edge {
            id: "A05",
            from: SourceApprovalState::Ended,
            event: SourceApprovalEvent::Approve,
            guard: Some(ONLY_OPERATOR_STATEMENTS),
            to: SourceApprovalState::Approved,
        },
        Edge {
            id: "A06",
            from: SourceApprovalState::Ended,
            event: SourceApprovalEvent::Approve,
            guard: None,
            to: SourceApprovalState::Ended,
        },
        Edge {
            id: "A07",
            from: SourceApprovalState::Approved,
            event: SourceApprovalEvent::ChangeCovered,
            guard: None,
            to: SourceApprovalState::Ended,
        },
        Edge {
            id: "A08",
            from: SourceApprovalState::Ended,
            event: SourceApprovalEvent::ChangeCovered,
            guard: None,
            to: SourceApprovalState::Ended,
        },
        Edge {
            id: "A09",
            from: SourceApprovalState::Approved,
            event: SourceApprovalEvent::Retract,
            guard: None,
            to: SourceApprovalState::Proposed,
        },
        Edge {
            id: "A10",
            from: SourceApprovalState::Ended,
            event: SourceApprovalEvent::Retract,
            guard: None,
            to: SourceApprovalState::Proposed,
        },
    ],
};

impl SourceApprovalState {
    /// The one transition function of `SourceApprovalMachine`.
    pub fn apply(
        self,
        event: SourceApprovalEvent,
        only_operator_statements: bool,
    ) -> Result<Self, TransitionRefused> {
        transition(&SOURCE_APPROVAL_MACHINE, self, event, |guard| {
            guard == ONLY_OPERATOR_STATEMENTS && only_operator_statements
        })
        .map(|edge| edge.to)
    }
}

/// The approval of one mapping.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceApproval {
    /// Where it stands.
    pub state: SourceApprovalState,
    /// The digest of everything it covers, as the operator approved it.
    pub covers: Digest256,
    /// What ended it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_by: Option<String>,
}

/// The approvals of a graph by mapping. A mapping without one is `Proposed`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SourceApprovals(BTreeMap<String, SourceApproval>);

const VG: &str = medulla_types::ontology_iri!("virtual-graph#");
/// What leads from a mapping to the other things its approval covers.
const COVERED: [&str; 4] = [
    "mapsContract",
    "hasPredicateFieldPair",
    "contractSource",
    "endpointRef",
];

impl SourceApprovals {
    /// Whether no mapping has a record.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Where the approval of `mapping` stands.
    pub fn state(&self, mapping: &str) -> SourceApprovalState {
        let record = self.0.get(mapping);
        record.map_or(SourceApprovalState::Proposed, |record| record.state)
    }

    /// The approvals that ended, each with what ended it.
    pub fn ended(&self) -> impl Iterator<Item = (&str, &str)> {
        self.0.iter().filter_map(|(mapping, record)| {
            let reason = record.ended_by.as_deref()?;
            Some((mapping.as_str(), reason))
        })
    }

    /// Bring every approval in line with the documents in place. `attached` names the source an
    /// operator or a connector has just put in place. A stated approval without a record comes
    /// from a store of an earlier release and counts as given now.
    pub(crate) fn settle(
        &mut self,
        dynamic: &BTreeMap<String, GraphSchemaSource>,
        attached: Option<&str>,
    ) -> Result<(), String> {
        let documents = Documents::read(dynamic)?;
        let mut stated = BTreeSet::new();
        for (source, document) in &documents.operators {
            for mapping in approved_in(document) {
                stated.insert(mapping.to_string());
                if attached == Some(source) {
                    self.fire(mapping, SourceApprovalEvent::Approve, &documents)?;
                }
            }
        }
        for mapping in &stated {
            let event = match self.0.get(mapping) {
                None => SourceApprovalEvent::Approve,
                Some(record) if documents.covered_by(mapping) == (record.covers, None) => continue,
                Some(_) => SourceApprovalEvent::ChangeCovered,
            };
            self.fire(mapping, event, &documents)?;
        }
        let retracted: Vec<_> = self
            .0
            .keys()
            .filter(|key| !stated.contains(*key))
            .cloned()
            .collect();
        for mapping in retracted {
            self.fire(&mapping, SourceApprovalEvent::Retract, &documents)?;
        }
        Ok(())
    }

    fn fire(
        &mut self,
        mapping: &str,
        event: SourceApprovalEvent,
        documents: &Documents<'_>,
    ) -> Result<(), String> {
        let (covers, foreign) = documents.covered_by(mapping);
        let from = self.state(mapping);
        let to = from
            .apply(event, foreign.is_none())
            .map_err(|refused| refused.to_string())?;
        if to == SourceApprovalState::Proposed {
            self.0.remove(mapping);
            return Ok(());
        }
        // The first reason an approval ended for is the one an operator has to look at.
        if to == SourceApprovalState::Ended && from == to && event != SourceApprovalEvent::Approve {
            return Ok(());
        }
        let ended_by = (to == SourceApprovalState::Ended).then(|| match foreign {
            Some(source) => format!("source '{source}' adds a statement to what it covers"),
            None => "an operator changed what it covers without approving again".to_string(),
        });
        let record = SourceApproval {
            state: to,
            covers,
            ended_by,
        };
        self.0.insert(mapping.to_string(), record);
        Ok(())
    }
}

/// The ontology documents of the dynamic sources. The core catalog states no approval and holds
/// no mapping.
struct Documents<'a> {
    operators: Vec<(&'a str, Arc<ParsedDocument>)>,
    others: Vec<(&'a str, Arc<ParsedDocument>)>,
}

impl<'a> Documents<'a> {
    fn read(dynamic: &'a BTreeMap<String, GraphSchemaSource>) -> Result<Self, String> {
        let mut operators: Vec<(&str, Arc<ParsedDocument>)> = Vec::new();
        let mut others = Vec::new();
        for of_operators in [true, false] {
            // Without an approval nothing the others say matters, so they are not read.
            if !of_operators
                && !operators
                    .iter()
                    .any(|(_, document)| states_approval(document))
            {
                break;
            }
            for (id, source) in dynamic {
                if source.origin.may_state_approval() != of_operators {
                    continue;
                }
                if let Some(text) = source.ontology_ttl.as_deref() {
                    let (_, document) = parsed_document(text)?;
                    let part = if of_operators {
                        &mut operators
                    } else {
                        &mut others
                    };
                    part.push((id.as_str(), document));
                }
            }
        }
        Ok(Self { operators, others })
    }

    /// The digest of what the operators' documents say about everything the approval of
    /// `mapping` covers, and the first other source that adds a statement to any of it.
    fn covered_by(&self, mapping: &str) -> (Digest256, Option<&'a str>) {
        let mut covered = BTreeSet::from([mapping.to_string()]);
        let mut open = vec![mapping.to_string()];
        let mut statements = BTreeSet::new();
        while let Some(subject) = open.pop() {
            for (_, document) in &self.operators {
                let mut found = Vec::new();
                let is_subject = |node: &NamedOrBlankNode| matches!(node, NamedOrBlankNode::NamedNode(named) if named.as_str() == subject);
                for said in said_of(document, &is_subject, &mut Vec::new(), &mut found) {
                    statements.insert(format!("{subject} {said}"));
                }
                for object in found {
                    if covered.insert(object.clone()) {
                        open.push(object);
                    }
                }
            }
        }
        let known: HashSet<&Triple> = self
            .operators
            .iter()
            .flat_map(|(_, document)| document.triples())
            .collect();
        let foreign = self.others.iter().find(|(_, document)| {
            document.triples().iter().any(|triple| {
                // A blank node is local to its document, whatever its label.
                matches!(&triple.subject, NamedOrBlankNode::NamedNode(named)
                    if covered.contains(named.as_str()))
                    && !known.contains(triple)
            })
        });
        let parts: Vec<&[u8]> = statements.iter().map(|one| one.as_bytes()).collect();
        let digest = Digest256::framed(b"eg/source-approval/v1", &parts)
            .expect("bounded schema fields always fit digest framing");
        (digest, foreign.map(|(id, _)| *id))
    }
}

/// What a document says about the chosen subject, without the labels of blank nodes: the parser
/// makes them up. A blank node is written as what is said about it. `found` receives the named
/// things the approval covers as well.
fn said_of(
    document: &ParsedDocument,
    chosen: &dyn Fn(&NamedOrBlankNode) -> bool,
    within: &mut Vec<String>,
    found: &mut Vec<String>,
) -> BTreeSet<String> {
    let mut said = BTreeSet::new();
    for triple in document.triples() {
        if !chosen(&triple.subject) {
            continue;
        }
        let predicate = triple.predicate.as_str();
        let object = match &triple.object {
            Term::BlankNode(blank) if within.iter().any(|label| label == blank.as_str()) => {
                "[again]".to_string()
            }
            Term::BlankNode(blank) => {
                within.push(blank.as_str().to_string());
                let is_blank = |node: &NamedOrBlankNode| matches!(node, NamedOrBlankNode::BlankNode(one) if one == blank);
                let inner = said_of(document, &is_blank, within, found);
                within.pop();
                format!("[{}]", inner.into_iter().collect::<Vec<_>>().join(" ; "))
            }
            object => {
                let local = predicate.strip_prefix(VG).unwrap_or_default();
                if let (Term::NamedNode(named), true) = (object, COVERED.contains(&local)) {
                    found.push(named.as_str().to_string());
                }
                object.to_string()
            }
        };
        said.insert(format!("<{predicate}> {object}"));
    }
    said
}

/// The mappings a document approves: `vg:approved` is `true` and nothing else.
fn approved_in(document: &ParsedDocument) -> BTreeSet<&str> {
    let mut values: BTreeMap<&str, bool> = BTreeMap::new();
    for triple in document.triples() {
        if let (true, NamedOrBlankNode::NamedNode(mapping)) = (is_approved(triple), &triple.subject)
        {
            let yes = matches!(&triple.object, Term::Literal(literal) if literal.value() == "true");
            let all = values.entry(mapping.as_str()).or_insert(true);
            *all &= yes;
        }
    }
    values.retain(|_, yes| *yes);
    values.into_keys().collect()
}

fn is_approved(triple: &Triple) -> bool {
    triple.predicate.as_str().strip_prefix(VG) == Some("approved")
}

fn states_approval(document: &ParsedDocument) -> bool {
    document.triples().iter().any(is_approved)
}

#[cfg(test)]
mod tests;
