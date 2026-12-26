//! Ontology induction proposals and their admission scores
//! (MEDULLA-INGEST-WORKER-R002.1, R002.2).
//!
//! A proposal induced from unstructured text starts as a draft. It is scored
//! for property coverage and class redundancy; the ingest job body (R002.3)
//! admits it only when both checks pass.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use medulla_method_contract::contract::Digest256;
use medulla_types::ontology_proposal_machine::ProposalState;

use crate::extracted_fact::TripleWire;

/// One induced class and the property names it carries.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct ProposedClass {
    pub name: String,
    #[serde(default)]
    pub properties: BTreeSet<String>,
    /// `rdfs:label` (MEDULLA-INGEST-WORKER-R002.12).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// `rdfs:comment`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
    /// The parent class name (`rdfs:subClassOf`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
}

/// One induced property and the class it belongs to.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct ProposedProperty {
    pub name: String,
    pub domain: String,
    /// `rdfs:label` (MEDULLA-INGEST-WORKER-R002.12).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// `rdfs:comment`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
    /// The range class name; for a datatype property, `datatype` names the range instead.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub range: Option<String>,
    /// An XSD datatype (`xsd:date` or its IRI): the property is a datatype property.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub datatype: Option<String>,
    /// `owl:FunctionalProperty`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub functional: bool,
}

/// Where a proposal came from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct ProposalProvenance {
    pub source_ref: String,
    pub induced_by: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct OntologyProposal {
    pub proposal_id: String,
    pub classes: Vec<ProposedClass>,
    pub properties: Vec<ProposedProperty>,
    #[serde(default)]
    pub state: ProposalState,
    pub provenance: ProposalProvenance,
}

impl OntologyProposal {
    /// A freshly induced proposal. It always starts as a draft.
    pub fn new(
        proposal_id: impl Into<String>,
        classes: Vec<ProposedClass>,
        properties: Vec<ProposedProperty>,
        provenance: ProposalProvenance,
    ) -> Self {
        Self {
            proposal_id: proposal_id.into(),
            classes,
            properties,
            state: ProposalState::Draft,
            provenance,
        }
    }
}

const RDF_TYPE: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#type";
const RDFS_LABEL: &str = "http://www.w3.org/2000/01/rdf-schema#label";
const RDFS_COMMENT: &str = "http://www.w3.org/2000/01/rdf-schema#comment";
const RDFS_DOMAIN: &str = "http://www.w3.org/2000/01/rdf-schema#domain";
const RDFS_RANGE: &str = "http://www.w3.org/2000/01/rdf-schema#range";
const RDFS_SUBCLASS_OF: &str = "http://www.w3.org/2000/01/rdf-schema#subClassOf";
const OWL_CLASS: &str = "http://www.w3.org/2002/07/owl#Class";
const OWL_OBJECT_PROPERTY: &str = "http://www.w3.org/2002/07/owl#ObjectProperty";
const OWL_DATATYPE_PROPERTY: &str = "http://www.w3.org/2002/07/owl#DatatypeProperty";
const OWL_FUNCTIONAL_PROPERTY: &str = "http://www.w3.org/2002/07/owl#FunctionalProperty";
const XSD: &str = "http://www.w3.org/2001/XMLSchema#";

/// The IRI of a proposed class or property: `proposal:<proposal_id>#<name>`
/// (MEDULLA-INGEST-WORKER-R002.7).
pub fn proposal_term_iri(proposal_id: &str, name: &str) -> String {
    format!("proposal:{proposal_id}#{name}")
}

/// An XSD datatype as a full IRI: `xsd:date` and `date` expand; an IRI stays.
pub fn xsd_iri(datatype: &str) -> String {
    if datatype.contains("://") {
        datatype.to_string()
    } else {
        format!("{XSD}{}", datatype.strip_prefix("xsd:").unwrap_or(datatype))
    }
}

impl OntologyProposal {
    /// The proposal as ontology triples: classes as `owl:Class` with label, comment and
    /// `rdfs:subClassOf`; properties as `owl:ObjectProperty` (a class range) or
    /// `owl:DatatypeProperty` (a datatype, or no range) with `rdfs:domain` and `rdfs:range`,
    /// and `owl:FunctionalProperty` where `functional`. Every IRI has the
    /// `proposal:<proposal_id>#<name>` form (MEDULLA-INGEST-WORKER-R002.14).
    pub fn to_triples(&self) -> Vec<TripleWire> {
        let iri = |name: &str| proposal_term_iri(&self.proposal_id, name);
        let link = |s: &str, p: &str, o: String| TripleWire {
            subject: s.to_string(),
            predicate: p.to_string(),
            object: o,
            datatype: None,
        };
        let text = |s: &str, p: &str, o: &str| TripleWire {
            subject: s.to_string(),
            predicate: p.to_string(),
            object: o.to_string(),
            datatype: Some(format!("{XSD}string")),
        };
        let mut out = Vec::new();
        for class in &self.classes {
            let subject = iri(&class.name);
            out.push(link(&subject, RDF_TYPE, OWL_CLASS.to_string()));
            if let Some(label) = &class.label {
                out.push(text(&subject, RDFS_LABEL, label));
            }
            if let Some(comment) = &class.comment {
                out.push(text(&subject, RDFS_COMMENT, comment));
            }
            if let Some(parent) = &class.parent {
                out.push(link(&subject, RDFS_SUBCLASS_OF, iri(parent)));
            }
        }
        for property in &self.properties {
            let subject = iri(&property.name);
            let is_datatype = property.datatype.is_some() || property.range.is_none();
            let kind = if is_datatype {
                OWL_DATATYPE_PROPERTY
            } else {
                OWL_OBJECT_PROPERTY
            };
            out.push(link(&subject, RDF_TYPE, kind.to_string()));
            if property.functional {
                out.push(link(
                    &subject,
                    RDF_TYPE,
                    OWL_FUNCTIONAL_PROPERTY.to_string(),
                ));
            }
            if let Some(label) = &property.label {
                out.push(text(&subject, RDFS_LABEL, label));
            }
            if let Some(comment) = &property.comment {
                out.push(text(&subject, RDFS_COMMENT, comment));
            }
            out.push(link(&subject, RDFS_DOMAIN, iri(&property.domain)));
            let range = match (&property.datatype, &property.range) {
                (Some(datatype), _) => Some(xsd_iri(datatype)),
                (None, Some(range)) => Some(iri(range)),
                (None, None) => Some(format!("{XSD}string")),
            };
            if let Some(range) = range {
                out.push(link(&subject, RDFS_RANGE, range));
            }
        }
        out
    }
}

/// The most edits one revision carries.
pub const MAX_PROPOSAL_EDITS: usize = 256;
/// The longest revision rationale.
pub const MAX_REVISION_RATIONALE_BYTES: usize = 4_096;

/// One typed edit of a proposal (MEDULLA-INGEST-WORKER-R002.12).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "edit", rename_all = "snake_case", deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum ProposalEdit {
    AddClass {
        name: String,
        label: String,
        comment: String,
        #[serde(default)]
        parent: Option<String>,
    },
    AddProperty {
        name: String,
        label: String,
        comment: String,
        domain: String,
        range: String,
        #[serde(default)]
        datatype: Option<String>,
        #[serde(default)]
        functional: bool,
    },
    Rename {
        from: String,
        to: String,
    },
    Remove {
        name: String,
    },
    SetComment {
        name: String,
        comment: String,
    },
}

/// A revision of a held proposal by typed edits (MEDULLA-INGEST-WORKER-R002.12).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct ProposalRevision {
    pub base_proposal_id: String,
    pub edits: Vec<ProposalEdit>,
    #[serde(default)]
    pub rationale: String,
}

impl ProposalRevision {
    /// 1 to 256 edits and a rationale of at most 4,096 bytes; a bound outside them is
    /// `INVALID_ARGUMENT`.
    pub fn validate(&self) -> Result<(), String> {
        if self.base_proposal_id.trim().is_empty() {
            return Err("base_proposal_id must not be blank".to_string());
        }
        if self.edits.is_empty() || self.edits.len() > MAX_PROPOSAL_EDITS {
            return Err(format!(
                "a revision holds 1 to {MAX_PROPOSAL_EDITS} edits; this one holds {}",
                self.edits.len()
            ));
        }
        if self.rationale.len() > MAX_REVISION_RATIONALE_BYTES {
            return Err(format!(
                "rationale is {} bytes; the limit is {MAX_REVISION_RATIONALE_BYTES}",
                self.rationale.len()
            ));
        }
        Ok(())
    }

    /// The id of the proposal this revision makes: `Digest256::framed("eg/proposal-revision",
    /// base id || canonical edits)` in hex, so an equal revision replays.
    pub fn revised_id(&self) -> Result<String, String> {
        let edits = serde_json::to_vec(&self.edits).map_err(|error| error.to_string())?;
        Ok(Digest256::framed(
            b"eg/proposal-revision",
            &[self.base_proposal_id.as_bytes(), edits.as_slice()],
        )?
        .to_hex())
    }
}

/// What `Method::ProposalRevise` answers: the stored revision and how it was judged
/// (MEDULLA-INGEST-WORKER-R002.12).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct ProposalRevisionReceipt {
    /// The id of the new proposal.
    pub proposal_id: String,
    /// The proposal it revises.
    pub base_proposal_id: String,
    /// `Draft`, or `Admitted` when the revision passes the judgment.
    pub state: ProposalState,
    /// Share of the observed property names the revision declares.
    pub coverage: f64,
    /// Share of classes whose property set duplicates an earlier class.
    pub redundancy: f64,
    /// `PROPOSAL_NOT_ADMITTED` when a check fails.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refusal: Option<String>,
    /// The failing check.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failing_check: Option<String>,
}

/// Why an edit is refused: `PROPOSAL_EDIT_INVALID` with the index of the edit.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("PROPOSAL_EDIT_INVALID: edit {index}: {reason}")]
pub struct ProposalEditError {
    /// The position of the refused edit.
    pub index: usize,
    /// What is wrong with it.
    pub reason: String,
}

/// Whether `name` matches `[A-Za-z][A-Za-z0-9_]{0,127}`.
pub fn valid_proposal_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && name.len() <= 128
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn refuse(index: usize, reason: impl Into<String>) -> ProposalEditError {
    ProposalEditError {
        index,
        reason: reason.into(),
    }
}

/// Apply `edits` to `base` in order. A duplicate name, an unknown name, a dangling domain,
/// range or parent, and a removal that leaves a property without its class refuse with the
/// index of the edit. The result keeps the base's state and provenance; the caller judges it.
pub fn apply_edits(
    base: &OntologyProposal,
    edits: &[ProposalEdit],
) -> Result<OntologyProposal, ProposalEditError> {
    let mut next = base.clone();
    for (index, edit) in edits.iter().enumerate() {
        apply_edit(&mut next, index, edit)?;
    }
    Ok(next)
}

fn holds(proposal: &OntologyProposal, name: &str) -> bool {
    proposal.classes.iter().any(|c| c.name == name)
        || proposal.properties.iter().any(|p| p.name == name)
}

fn has_class(proposal: &OntologyProposal, name: &str) -> bool {
    proposal.classes.iter().any(|c| c.name == name)
}

fn checked_name(index: usize, name: &str) -> Result<(), ProposalEditError> {
    if valid_proposal_name(name) {
        Ok(())
    } else {
        Err(refuse(index, format!("`{name}` is not a valid name")))
    }
}

fn apply_edit(
    proposal: &mut OntologyProposal,
    index: usize,
    edit: &ProposalEdit,
) -> Result<(), ProposalEditError> {
    match edit {
        ProposalEdit::AddClass {
            name,
            label,
            comment,
            parent,
        } => {
            checked_name(index, name)?;
            if holds(proposal, name) {
                return Err(refuse(index, format!("`{name}` already exists")));
            }
            if let Some(parent) = parent {
                if !has_class(proposal, parent) {
                    return Err(refuse(index, format!("parent `{parent}` is not a class")));
                }
            }
            proposal.classes.push(ProposedClass {
                name: name.clone(),
                properties: BTreeSet::new(),
                label: Some(label.clone()),
                comment: Some(comment.clone()),
                parent: parent.clone(),
            });
        }
        ProposalEdit::AddProperty {
            name,
            label,
            comment,
            domain,
            range,
            datatype,
            functional,
        } => {
            checked_name(index, name)?;
            if holds(proposal, name) {
                return Err(refuse(index, format!("`{name}` already exists")));
            }
            if !has_class(proposal, domain) {
                return Err(refuse(index, format!("domain `{domain}` is not a class")));
            }
            let range = match datatype {
                Some(datatype) if datatype.trim().is_empty() => {
                    return Err(refuse(index, "datatype must not be blank"));
                }
                Some(_) => None,
                None if has_class(proposal, range) => Some(range.clone()),
                None => return Err(refuse(index, format!("range `{range}` is not a class"))),
            };
            proposal.properties.push(ProposedProperty {
                name: name.clone(),
                domain: domain.clone(),
                label: Some(label.clone()),
                comment: Some(comment.clone()),
                range,
                datatype: datatype.clone(),
                functional: *functional,
            });
            if let Some(class) = proposal.classes.iter_mut().find(|c| &c.name == domain) {
                class.properties.insert(name.clone());
            }
        }
        ProposalEdit::Rename { from, to } => {
            checked_name(index, to)?;
            if !holds(proposal, from) {
                return Err(refuse(index, format!("`{from}` does not exist")));
            }
            if holds(proposal, to) {
                return Err(refuse(index, format!("`{to}` already exists")));
            }
            let swap = |name: &mut String| {
                if name == from {
                    name.clone_from(to);
                }
            };
            for class in &mut proposal.classes {
                swap(&mut class.name);
                if let Some(parent) = &mut class.parent {
                    swap(parent);
                }
                if class.properties.remove(from) {
                    class.properties.insert(to.clone());
                }
            }
            for property in &mut proposal.properties {
                swap(&mut property.name);
                swap(&mut property.domain);
                if let Some(range) = &mut property.range {
                    swap(range);
                }
            }
        }
        ProposalEdit::Remove { name } => {
            if !holds(proposal, name) {
                return Err(refuse(index, format!("`{name}` does not exist")));
            }
            if has_class(proposal, name) {
                let used = proposal
                    .properties
                    .iter()
                    .any(|p| &p.domain == name || p.range.as_deref() == Some(name.as_str()))
                    || proposal
                        .classes
                        .iter()
                        .any(|c| c.parent.as_deref() == Some(name.as_str()));
                if used {
                    return Err(refuse(
                        index,
                        format!("`{name}` is still the domain, range or parent of another term"),
                    ));
                }
                proposal.classes.retain(|c| &c.name != name);
            } else {
                proposal.properties.retain(|p| &p.name != name);
                for class in &mut proposal.classes {
                    class.properties.remove(name);
                }
            }
        }
        ProposalEdit::SetComment { name, comment } => {
            if let Some(class) = proposal.classes.iter_mut().find(|c| &c.name == name) {
                class.comment = Some(comment.clone());
            } else if let Some(property) = proposal.properties.iter_mut().find(|p| &p.name == name)
            {
                property.comment = Some(comment.clone());
            } else {
                return Err(refuse(index, format!("`{name}` does not exist")));
            }
        }
    }
    Ok(())
}

/// Admission thresholds. The defaults are starting values to be replaced by
/// measurement.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct ProposalThresholds {
    pub min_coverage: f64,
    pub max_redundancy: f64,
}

impl Default for ProposalThresholds {
    fn default() -> Self {
        Self {
            min_coverage: 0.8,
            max_redundancy: 0.1,
        }
    }
}

/// The measured scores of one proposal.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct ProposalScore {
    /// Share of the observed property names the proposal declares.
    pub coverage: f64,
    /// Share of classes whose property set duplicates an earlier class.
    pub redundancy: f64,
}

/// The first check a proposal failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum ProposalCheck {
    Coverage,
    Redundancy,
}

impl ProposalScore {
    /// `None` when both checks pass, otherwise the first failing check.
    pub fn failing_check(&self, thresholds: &ProposalThresholds) -> Option<ProposalCheck> {
        if self.coverage < thresholds.min_coverage {
            Some(ProposalCheck::Coverage)
        } else if self.redundancy > thresholds.max_redundancy {
            Some(ProposalCheck::Redundancy)
        } else {
            None
        }
    }
}

fn normalize(name: &str) -> String {
    name.trim().to_ascii_lowercase()
}

/// Score a proposal against the property names observed in the source text.
///
/// Coverage is the share of distinct observed names the proposal declares as
/// properties (1.0 when nothing was observed). Redundancy is the share of
/// classes that repeat an earlier class's name or non-empty property set.
pub fn score_proposal(proposal: &OntologyProposal, observed: &[String]) -> ProposalScore {
    let declared: BTreeSet<String> = proposal
        .properties
        .iter()
        .map(|p| normalize(&p.name))
        .chain(
            proposal
                .classes
                .iter()
                .flat_map(|c| c.properties.iter().map(|p| normalize(p))),
        )
        .collect();
    let observed: BTreeSet<String> = observed.iter().map(|o| normalize(o)).collect();
    let coverage = if observed.is_empty() {
        1.0
    } else {
        observed.intersection(&declared).count() as f64 / observed.len() as f64
    };

    let mut seen_names = BTreeSet::new();
    let mut seen_shapes: BTreeSet<BTreeSet<String>> = BTreeSet::new();
    let mut redundant = 0usize;
    for class in &proposal.classes {
        let shape: BTreeSet<String> = class.properties.iter().map(|p| normalize(p)).collect();
        let duplicate_name = !seen_names.insert(normalize(&class.name));
        let duplicate_shape = !shape.is_empty() && !seen_shapes.insert(shape);
        if duplicate_name || duplicate_shape {
            redundant += 1;
        }
    }
    let redundancy = if proposal.classes.is_empty() {
        0.0
    } else {
        redundant as f64 / proposal.classes.len() as f64
    };
    ProposalScore {
        coverage,
        redundancy,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn class(name: &str, props: &[&str]) -> ProposedClass {
        ProposedClass {
            name: name.into(),
            properties: props.iter().map(|p| p.to_string()).collect(),
            ..ProposedClass::default()
        }
    }

    fn provenance() -> ProposalProvenance {
        ProposalProvenance {
            source_ref: "doc:1".into(),
            induced_by: "induction-v1".into(),
        }
    }

    fn observed(names: &[&str]) -> Vec<String> {
        names.iter().map(|n| n.to_string()).collect()
    }

    // spec: MEDULLA-INGEST-WORKER-R002.1
    #[test]
    fn proposal_round_trips_and_starts_as_draft() {
        let proposal = OntologyProposal::new(
            "p1",
            vec![class("Person", &["name", "born"])],
            vec![ProposedProperty {
                name: "name".into(),
                domain: "Person".into(),
                ..ProposedProperty::default()
            }],
            provenance(),
        );
        assert_eq!(proposal.state, ProposalState::Draft);
        let encoded = serde_json::to_value(&proposal).unwrap();
        assert_eq!(encoded["state"], "draft");
        let decoded: OntologyProposal = serde_json::from_value(encoded).unwrap();
        assert_eq!(decoded, proposal);
        let mut missing_state = serde_json::to_value(&proposal).unwrap();
        missing_state.as_object_mut().unwrap().remove("state");
        let decoded: OntologyProposal = serde_json::from_value(missing_state).unwrap();
        assert_eq!(decoded.state, ProposalState::Draft);
    }

    // spec: MEDULLA-INGEST-WORKER-R002.2
    #[test]
    fn score_proposal_checks_coverage_and_redundancy() {
        let thresholds = ProposalThresholds::default();
        let seen = observed(&["name", "born", "employer", "title", "city"]);

        let passing = OntologyProposal::new(
            "pass",
            vec![
                class("Person", &["name", "born", "city"]),
                class("Job", &["employer", "title"]),
            ],
            vec![],
            provenance(),
        );
        let score = score_proposal(&passing, &seen);
        assert_eq!(score.coverage, 1.0);
        assert_eq!(score.redundancy, 0.0);
        assert_eq!(score.failing_check(&thresholds), None);

        let thin = OntologyProposal::new(
            "thin",
            vec![class("Person", &["name", "born"])],
            vec![],
            provenance(),
        );
        let score = score_proposal(&thin, &seen);
        assert!((score.coverage - 0.4).abs() < 1e-9);
        assert_eq!(
            score.failing_check(&thresholds),
            Some(ProposalCheck::Coverage)
        );

        let redundant = OntologyProposal::new(
            "dup",
            vec![
                class("Person", &["name", "born", "city"]),
                class("Human", &["name", "born", "city"]),
                class("Job", &["employer", "title"]),
            ],
            vec![],
            provenance(),
        );
        let score = score_proposal(&redundant, &seen);
        assert_eq!(score.coverage, 1.0);
        assert!((score.redundancy - 1.0 / 3.0).abs() < 1e-9);
        assert_eq!(
            score.failing_check(&thresholds),
            Some(ProposalCheck::Redundancy)
        );

        // Boundary: exactly at both thresholds passes.
        let boundary = ProposalScore {
            coverage: 0.8,
            redundancy: 0.1,
        };
        assert_eq!(boundary.failing_check(&thresholds), None);
    }

    // spec: MEDULLA-INGEST-WORKER-R002.12
    #[test]
    fn edits_apply_in_order_and_invalid_edits_name_their_index() {
        let base = OntologyProposal::new(
            "p1",
            vec![class("Person", &["name"])],
            vec![ProposedProperty {
                name: "name".into(),
                domain: "Person".into(),
                ..ProposedProperty::default()
            }],
            provenance(),
        );
        let add_class = |name: &str, parent: Option<&str>| ProposalEdit::AddClass {
            name: name.into(),
            label: name.into(),
            comment: format!("{name} comment"),
            parent: parent.map(str::to_string),
        };
        let married = ProposalEdit::AddProperty {
            name: "marriedTo".into(),
            label: "married to".into(),
            comment: "the spouse".into(),
            domain: "Person".into(),
            range: "Person".into(),
            datatype: None,
            functional: true,
        };
        let edited = apply_edits(
            &base,
            &[
                add_class("Man", Some("Person")),
                married.clone(),
                ProposalEdit::Rename {
                    from: "Man".into(),
                    to: "Husband".into(),
                },
                ProposalEdit::SetComment {
                    name: "name".into(),
                    comment: "the full name".into(),
                },
            ],
        )
        .unwrap();
        assert_eq!(edited.classes[1].name, "Husband");
        assert_eq!(edited.classes[1].parent.as_deref(), Some("Person"));
        assert!(edited.classes[0].properties.contains("marriedTo"));
        assert_eq!(edited.properties[1].range.as_deref(), Some("Person"));
        assert_eq!(
            edited.properties[0].comment.as_deref(),
            Some("the full name")
        );
        // The rendering uses the one `proposal:<id>#<name>` form.
        let triples = edited.to_triples();
        let married_iri = "proposal:p1#marriedTo";
        let has = |p: &str, o: &str| {
            triples
                .iter()
                .any(|t| t.subject == married_iri && t.predicate.ends_with(p) && t.object == o)
        };
        assert!(has("#type", "http://www.w3.org/2002/07/owl#ObjectProperty"));
        assert!(has(
            "#type",
            "http://www.w3.org/2002/07/owl#FunctionalProperty"
        ));
        assert!(has("#domain", "proposal:p1#Person"));
        assert!(has("#range", "proposal:p1#Person"));
        assert!(triples.iter().any(|t| t.subject == "proposal:p1#Husband"
            && t.predicate.ends_with("#subClassOf")
            && t.object == "proposal:p1#Person"));

        // Each invalid edit names its index; nothing partial is returned.
        let index_of = |edits: Vec<ProposalEdit>| apply_edits(&base, &edits).unwrap_err().index;
        assert_eq!(
            index_of(vec![add_class("Man", None), add_class("Man", None)]),
            1
        );
        assert_eq!(index_of(vec![add_class("bad name", None)]), 0);
        assert_eq!(
            index_of(vec![add_class("A", None), add_class("B", Some("Nope"))]),
            1
        );
        assert_eq!(
            index_of(vec![ProposalEdit::Remove {
                name: "Ghost".into()
            }]),
            0
        );
        assert_eq!(
            index_of(vec![
                add_class("A", None),
                ProposalEdit::Remove {
                    name: "Person".into()
                }
            ]),
            1
        );
        let dangling = ProposalEdit::AddProperty {
            name: "p".into(),
            label: "p".into(),
            comment: "p".into(),
            domain: "Missing".into(),
            range: "Person".into(),
            datatype: None,
            functional: false,
        };
        assert_eq!(index_of(vec![dangling]), 0);
        assert_eq!(
            index_of(vec![ProposalEdit::Rename {
                from: "Person".into(),
                to: "name".into()
            }]),
            0
        );

        // The id of a revision is stable and the bounds are enforced.
        let revision = ProposalRevision {
            base_proposal_id: "p1".into(),
            edits: vec![add_class("Man", None)],
            rationale: String::new(),
        };
        revision.validate().unwrap();
        assert_eq!(
            revision.revised_id().unwrap(),
            revision.revised_id().unwrap()
        );
        assert_eq!(revision.revised_id().unwrap().len(), 64);
        let empty = ProposalRevision {
            edits: Vec::new(),
            ..revision.clone()
        };
        assert!(empty.validate().is_err());
        let wordy = ProposalRevision {
            rationale: "x".repeat(4_097),
            ..revision
        };
        assert!(wordy.validate().is_err());
    }
}
