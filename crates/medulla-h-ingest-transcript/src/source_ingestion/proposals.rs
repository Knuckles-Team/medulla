//! Admission of `proposals` batches (MEDULLA-INGEST-WORKER-R002.3).
//!
//! The SDK worker runs the model and submits each induced ontology proposal with
//! the terms it observed in the source. The engine never calls a model here: it
//! judges each submission with `judge_proposal` and stores the proposal as node
//! `ontology_proposal:<proposal_id>`. A passing proposal is stored `Admitted`; a
//! failing one is stored `Draft` with the failing check. The refusal lives in the
//! per-item receipt, never as a batch refusal.

use medulla_ingestion_types::ingest_rules::{draft_from_profile, IngestRefusal};
use medulla_ingestion_types::ingestion_wire::InstanceProfile;
use medulla_ingestion_types::ontology_proposal::{
    apply_edits, score_proposal, OntologyProposal, ProposalProvenance, ProposalRevision,
    ProposalRevisionReceipt, ProposalThresholds,
};
use medulla_ingestion_types::ontology_sample::sample_node_id;
use medulla_protocol_types::protocol::Method;
use medulla_source_types_machine::source_ingestion::{
    ProposalSubmission, SourceJson, MAX_OBSERVED_TERMS,
};
use medulla_types::ontology_proposal_machine::ProposalState;
use medulla_types_contract::contract::ServerErrorCode;
use serde::Serialize;

/// Most submissions one batch carries.
pub const MAX_SUBMISSIONS: usize =
    medulla_source_types_machine::source_ingestion::batch_kind::MAX_PROPOSALS;

/// The judgment of one submission, as it appears in the batch receipt.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ProposalItemReceipt {
    /// The id of the judged proposal.
    pub proposal_id: String,
    /// The state the judgment moved the proposal to.
    pub state: ProposalState,
    /// Share of the observed property names the proposal declares, as judged.
    pub coverage: f64,
    /// Share of classes whose property set duplicates an earlier class, as judged.
    pub redundancy: f64,
    /// `PROPOSAL_NOT_ADMITTED` for a failing proposal.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refusal: Option<String>,
    /// The failing check, `coverage` or `redundancy`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failing_check: Option<String>,
}

/// The methods and receipts of one admitted `proposals` batch.
#[derive(Debug, Default)]
pub struct ProposalAdmission {
    /// One node write per submission, in submission order.
    pub methods: Vec<Method>,
    /// The proposal nodes written: each takes one policy record.
    pub node_ids: Vec<String>,
    /// The judgment of each submission, in submission order.
    pub items: Vec<ProposalItemReceipt>,
}

fn invalid(detail: impl std::fmt::Display) -> String {
    format!(
        "{}: {detail}",
        ServerErrorCode::SourceBatchKindMismatch.as_str()
    )
}

/// One element of a `proposals` extension that carries an instance profile instead of a model's
/// proposal (MEDULLA-INGEST-WORKER-R002.8): the SDK worker names the proposal and the engine
/// drafts it from the profile.
#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ProfileSubmission {
    proposal_id: String,
    profile: InstanceProfile,
}

/// The submission an instance profile drafts (MEDULLA-INGEST-WORKER-R002.8, R002.9). The draft
/// then takes the one admission path of every submission: its observed terms are the profile's
/// property names, and `admit_proposals` judges it with the same checks.
fn profile_submission(value: serde_json::Value) -> Result<ProposalSubmission, String> {
    let submission: ProfileSubmission = serde_json::from_value(value)
        .map_err(|error| invalid(format!("profile submission: {error}")))?;
    if submission.proposal_id.trim().is_empty() {
        return Err(invalid("proposal_id must not be blank"));
    }
    let (proposal, observed_terms) = draft_from_profile(
        &submission.proposal_id,
        &submission.profile,
        ProposalProvenance {
            source_ref: "instance_profile".to_string(),
            induced_by: "instance-profile".to_string(),
        },
    )
    .map_err(|refusal| refusal.to_string())?;
    Ok(ProposalSubmission {
        proposal,
        observed_terms,
        sample_id: None,
    })
}

/// Decode the elements of a `proposals` extension: a submission that carries a model's proposal,
/// or one that carries an instance profile.
pub fn decode_proposals(items: &[SourceJson]) -> Result<Vec<ProposalSubmission>, String> {
    if items.len() > MAX_SUBMISSIONS {
        return Err(invalid(format!(
            "a proposals batch holds at most {MAX_SUBMISSIONS} submissions"
        )));
    }
    items
        .iter()
        .map(|item| {
            let value = item.value()?;
            if value.get("profile").is_some() {
                return profile_submission(value);
            }
            let submission: ProposalSubmission = serde_json::from_value(value)
                .map_err(|error| invalid(format!("proposal submission: {error}")))?;
            if submission.observed_terms.len() > MAX_OBSERVED_TERMS {
                return Err(invalid(format!(
                    "observed_terms holds more than {MAX_OBSERVED_TERMS} entries"
                )));
            }
            if submission.proposal.proposal_id.trim().is_empty() {
                return Err(invalid("proposal_id must not be blank"));
            }
            Ok(submission)
        })
        .collect()
}

/// The edge from a proposal to the sample it was induced from (MEDULLA-INGEST-WORKER-R002.16).
pub const SAMPLED_FROM: &str = "sampled_from";

/// The edge from a revision to the proposal it revises (MEDULLA-INGEST-WORKER-R002.12).
pub const REVISES: &str = "revises";

/// The node id of a stored proposal.
pub fn proposal_node_id(proposal_id: &str) -> String {
    format!("ontology_proposal:{proposal_id}")
}

/// The proposal and class an `ontology_class` of the form `proposal:<proposal_id>#<class_name>`
/// names (MEDULLA-INGEST-WORKER-R002.7). Both parts must be non-empty; the split is at the
/// first `#`.
pub fn proposal_class(ontology_class: &str) -> Option<(&str, &str)> {
    let (proposal_id, class_name) = ontology_class.strip_prefix("proposal:")?.split_once('#')?;
    (!proposal_id.is_empty() && !class_name.is_empty()).then_some((proposal_id, class_name))
}

/// Refuse the whole batch when a resolved entity mapping names a proposed class whose
/// proposal is absent, is not `admitted` or does not declare the class: instances populate
/// only against admitted proposals, and nothing is written.
pub async fn gate_proposal_classes(
    persistence: &dyn medulla_server_api::api::persistence::PersistenceBackend,
    graph_fname: &str,
    resolved: &super::ResolvedIngestionMappings,
) -> Result<(), String> {
    let mut named: std::collections::BTreeSet<(String, String)> = std::collections::BTreeSet::new();
    for mapping in resolved.entities.values() {
        if let Some((proposal_id, class_name)) =
            proposal_class(&mapping.schema_mapping.ontology_class)
        {
            named.insert((proposal_id.to_string(), class_name.to_string()));
        }
    }
    let refuse = |proposal_id: &str, class_name: &str| {
        format!(
            "{}: {proposal_id}#{class_name}",
            ServerErrorCode::ProposalNotAdmitted.as_str()
        )
    };
    let mut held: std::collections::BTreeMap<String, Option<serde_json::Value>> =
        std::collections::BTreeMap::new();
    for (proposal_id, class_name) in &named {
        if !held.contains_key(proposal_id) {
            let value = match persistence
                .read_node(graph_fname, &proposal_node_id(proposal_id))
                .await?
            {
                Some(bytes) => Some(
                    rmp_serde::from_slice::<serde_json::Value>(&bytes)
                        .map_err(|error| invalid(format!("held proposal: {error}")))?,
                ),
                None => None,
            };
            held.insert(proposal_id.clone(), value);
        }
        let admitted = held
            .get(proposal_id)
            .and_then(Option::as_ref)
            .is_some_and(|node| {
                node["state"].as_str() == Some("admitted")
                    && node["proposal"]["classes"]
                        .as_array()
                        .is_some_and(|classes| {
                            classes
                                .iter()
                                .any(|class| class["name"].as_str() == Some(class_name.as_str()))
                        })
            });
        if !admitted {
            return Err(refuse(proposal_id, class_name));
        }
    }
    Ok(())
}

/// Judge each submission and compile its node write.
pub fn admit_proposals(
    submissions: &[ProposalSubmission],
    thresholds: &ProposalThresholds,
) -> Result<ProposalAdmission, String> {
    let mut admission = ProposalAdmission::default();
    for submission in submissions {
        let mut proposal: OntologyProposal = submission.proposal.clone();
        // One score, judged once: the scores reported are the ones that decided.
        let score = score_proposal(&proposal, &submission.observed_terms);
        let (state, refusal, failing_check) = match score.failing_check(thresholds) {
            None => (ProposalState::Admitted, None, None),
            Some(check) => (
                ProposalState::Draft,
                Some(IngestRefusal::ProposalNotAdmitted(check).code()),
                Some(format!("{check:?}").to_lowercase()),
            ),
        };
        proposal.state = state;
        let node_id = proposal_node_id(&proposal.proposal_id);
        let properties = serde_json::json!({
            "type": "OntologyProposal",
            "proposal_id": proposal.proposal_id,
            "state": state,
            "failing_check": failing_check,
            "coverage": score.coverage,
            "redundancy": score.redundancy,
            "proposal": proposal,
            "observed_terms": submission.observed_terms,
            "sample_id": submission.sample_id,
        });
        admission.methods.push(Method::AddNode {
            node_id: node_id.clone(),
            properties_msgpack: rmp_serde::to_vec_named(&properties)
                .map_err(|error| invalid(format!("proposal encoding failed: {error}")))?,
        });
        if let Some(sample_id) = &submission.sample_id {
            admission.methods.push(Method::AddEdge {
                source_id: node_id.clone(),
                target_id: sample_node_id(sample_id),
                properties_msgpack: rmp_serde::to_vec_named(
                    &serde_json::json!({ "relationship": SAMPLED_FROM }),
                )
                .map_err(|error| invalid(format!("proposal encoding failed: {error}")))?,
            });
        }
        admission.node_ids.push(node_id);
        admission.items.push(ProposalItemReceipt {
            proposal_id: proposal.proposal_id,
            state,
            coverage: score.coverage,
            redundancy: score.redundancy,
            refusal,
            failing_check,
        });
    }
    Ok(admission)
}

/// The writes of one `ProposalRevise` and its receipt (MEDULLA-INGEST-WORKER-R002.12).
#[derive(Debug)]
pub struct RevisionAdmission {
    /// The new proposal node, its `revises` edge and, when the base has one, its `sampled_from`
    /// edge.
    pub methods: Vec<Method>,
    /// How the revision was judged.
    pub receipt: ProposalRevisionReceipt,
}

/// Revise the held proposal node `base` by the typed edits of `revision`: apply them in order,
/// judge the result like an induced proposal and compile the new node
/// (MEDULLA-INGEST-WORKER-R002.12). The base is never edited; a revision is never admitted
/// without the checks. `PROPOSAL_EDIT_INVALID` names the failing edit.
pub fn revise_proposal(
    base: &serde_json::Value,
    revision: &ProposalRevision,
    thresholds: &ProposalThresholds,
) -> Result<RevisionAdmission, String> {
    revision.validate().map_err(|detail| {
        format!(
            "{}: {detail}",
            medulla_types_contract::contract::EngineErrorCode::InvalidArgument.as_str()
        )
    })?;
    let held: medulla_ingestion_types::ontology_proposal::OntologyProposal =
        serde_json::from_value(base.get("proposal").cloned().unwrap_or_default()).map_err(
            |error| {
                format!(
                    "{}: the held proposal is unreadable: {error}",
                    ServerErrorCode::ProposalUnknown.as_str()
                )
            },
        )?;
    let mut proposal: OntologyProposal =
        apply_edits(&held, &revision.edits).map_err(|error| error.to_string())?;
    let observed: Vec<String> = base
        .get("observed_terms")
        .and_then(|terms| serde_json::from_value(terms.clone()).ok())
        .unwrap_or_default();
    let sample_id = base
        .get("sample_id")
        .and_then(serde_json::Value::as_str)
        .map(str::to_string);
    let new_id = revision.revised_id()?;
    proposal.proposal_id = new_id.clone();
    // A revision starts `Draft` and is judged like an induced proposal.
    let score = score_proposal(&proposal, &observed);
    let (state, refusal, failing_check) = match score.failing_check(thresholds) {
        None => (ProposalState::Admitted, None, None),
        Some(check) => (
            ProposalState::Draft,
            Some(IngestRefusal::ProposalNotAdmitted(check).code()),
            Some(format!("{check:?}").to_lowercase()),
        ),
    };
    proposal.state = state;
    let node_id = proposal_node_id(&new_id);
    let encode = |value: &serde_json::Value| {
        rmp_serde::to_vec_named(value)
            .map_err(|error| invalid(format!("proposal encoding failed: {error}")))
    };
    let mut methods = vec![Method::AddNode {
        node_id: node_id.clone(),
        properties_msgpack: encode(&serde_json::json!({
            "type": "OntologyProposal",
            "proposal_id": new_id,
            "state": state,
            "failing_check": failing_check,
            "coverage": score.coverage,
            "redundancy": score.redundancy,
            "proposal": proposal,
            "observed_terms": observed,
            "sample_id": sample_id,
            "rationale": revision.rationale,
            "revises": revision.base_proposal_id,
        }))?,
    }];
    methods.push(Method::AddEdge {
        source_id: node_id.clone(),
        target_id: proposal_node_id(&revision.base_proposal_id),
        properties_msgpack: encode(&serde_json::json!({ "relationship": REVISES }))?,
    });
    if let Some(sample_id) = &sample_id {
        methods.push(Method::AddEdge {
            source_id: node_id,
            target_id: sample_node_id(sample_id),
            properties_msgpack: encode(&serde_json::json!({ "relationship": SAMPLED_FROM }))?,
        });
    }
    Ok(RevisionAdmission {
        methods,
        receipt: ProposalRevisionReceipt {
            proposal_id: new_id,
            base_proposal_id: revision.base_proposal_id.clone(),
            state,
            coverage: score.coverage,
            redundancy: score.redundancy,
            refusal,
            failing_check,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn submission(id: &str, declared: &[&str], observed: &[&str]) -> ProposalSubmission {
        let json = serde_json::json!({
            "proposal": {
                "proposal_id": id,
                "classes": [{"name": "Thing", "properties": declared}],
                "properties": [],
                "provenance": {"source_ref": "worker", "induced_by": "m"},
            },
            "observed_terms": observed,
        });
        serde_json::from_value(json).unwrap()
    }

    // spec: MEDULLA-INGEST-WORKER-R002.7
    #[test]
    fn a_proposed_class_parses_only_in_its_one_form() {
        assert_eq!(proposal_class("proposal:p1#Thing"), Some(("p1", "Thing")));
        assert_eq!(proposal_class("proposal:p#1#Thing"), Some(("p", "1#Thing")));
        for plain in [
            "Document",
            ":Document",
            "proposal:#Thing",
            "proposal:p1#",
            "proposal:p1",
        ] {
            assert_eq!(proposal_class(plain), None, "{plain}");
        }
    }

    // spec: MEDULLA-INGEST-WORKER-R002.3
    #[test]
    fn judge_runs_inside_prepare() {
        let passing = submission("p1", &["name", "age"], &["name", "age"]);
        let failing = submission("p2", &["name"], &["name", "age", "city", "zip"]);
        let admission = admit_proposals(
            &[passing, failing],
            &ProposalThresholds {
                min_coverage: 0.8,
                max_redundancy: 0.1,
            },
        )
        .unwrap();
        assert_eq!(
            admission.node_ids,
            ["ontology_proposal:p1", "ontology_proposal:p2"]
        );
        assert_eq!(admission.items[0].state, ProposalState::Admitted);
        assert_eq!(admission.items[0].refusal, None);
        // The receipt carries the scores the judgment used.
        assert_eq!(admission.items[0].coverage, 1.0);
        assert!(admission.items[1].coverage < 0.8);
        // A failing proposal is stored as a draft with the failing check, as an item
        // refusal and not a batch refusal.
        assert_eq!(admission.items[1].state, ProposalState::Draft);
        assert_eq!(
            admission.items[1].refusal.as_deref(),
            Some("PROPOSAL_NOT_ADMITTED")
        );
        assert_eq!(
            admission.items[1].failing_check.as_deref(),
            Some("coverage")
        );
        assert_eq!(admission.methods.len(), 2);

        // Submissions are bounded.
        let too_many: Vec<SourceJson> = (0..=MAX_SUBMISSIONS)
            .map(|i| {
                SourceJson::new(
                    serde_json::to_value(submission(&format!("p{i}"), &[], &[])).unwrap(),
                )
                .unwrap()
            })
            .collect();
        assert!(decode_proposals(&too_many).is_err());
    }
}
