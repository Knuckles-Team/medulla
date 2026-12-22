//! Reading policy-evolution records from the request graph.
//!
//! One row per record, keyed by the record's content-addressed id and written
//! only by the WorkItem kernel's `PolicyEvolutionStore` (the row guard refuses
//! generic writes). Decoding still re-derives the id from the stored body as
//! defence in depth: a row whose body no longer hashes to its id is refused as
//! tampered.

use medulla_decision_outcome_types::{
    policy_evolution::is_policy_evolution_row, policy_evolution::PolicyEvolutionRecord,
    policy_evolution::PolicyRecordView, policy_evolution::PolicyRefusal,
    policy_evolution::StoredPolicyRecord,
};

use std::sync::Arc;

use medulla_persistence_records::agent_library::AgentLibraryStore;

use super::gate::RecordLookup;
use medulla_graph_core::graph::GraphCore;

/// The `type` marker `StartTrajectory` stamps on a trajectory node.
const TRAJECTORY_NODE_TYPE: &str = "Trajectory";

/// Decode one row as `tenant_id`'s record `record_id`.
///
/// `Ok(None)` for anything that is not this tenant's policy record; a
/// policy-record row whose body is undecodable or no longer hashes to its id
/// is [`PolicyRefusal::RecordTampered`].
pub fn decode_view(
    record_id: &str,
    properties_msgpack: &[u8],
    tenant_id: &str,
) -> Result<Option<PolicyRecordView>, PolicyRefusal> {
    let tampered = || PolicyRefusal::RecordTampered(record_id.to_string());
    let Ok(serde_json::Value::Object(row)) =
        medulla_types::msgpack::decode_property_value(properties_msgpack)
    else {
        return Ok(None);
    };
    if !is_policy_evolution_row(&row) {
        return Ok(None);
    }
    let Some(stored) = StoredPolicyRecord::from_row(&row) else {
        return Err(if is_ungraded_evaluation(&row, tenant_id) {
            PolicyRefusal::RecordTampered(format!(
                "{record_id} was written by an earlier version without a grader; commit it again"
            ))
        } else {
            tampered()
        });
    };
    if stored.tenant_id != tenant_id {
        return Ok(None);
    }
    if stored.record_id != record_id || stored.verify_identity().is_err() {
        return Err(tampered());
    }
    Ok(Some(PolicyRecordView {
        record_id: stored.record_id,
        recorded_by: stored.recorded_by,
        recorded_at_ms: stored.recorded_at_ms,
        record: stored.record,
    }))
}

/// Whether `row` is an evaluation of `tenant_id` in the form of release 3.3.5, which named the
/// evaluated version and not who graded it. It cannot be brought to the current form.
fn is_ungraded_evaluation(
    row: &serde_json::Map<String, serde_json::Value>,
    tenant_id: &str,
) -> bool {
    let evaluation = row.get("record").and_then(|record| record.get("record"));
    row.get("tenant_id").and_then(serde_json::Value::as_str) == Some(tenant_id)
        && evaluation.is_some_and(|body| {
            body.get("version_id").is_some()
                && body.get("verdict").is_some()
                && body.get("evaluator_kind").is_none()
        })
}

/// The committed request-graph image one tenant's admission reads.
pub struct GraphRecords<'a> {
    /// The committed request-graph core, when the graph is resident.
    pub core: Option<&'a GraphCore>,
    /// The tenant whose records admission reads.
    pub tenant_id: &'a str,
    /// The Agent Library, where published `DecisionPolicy` components live.
    pub library: Option<Arc<AgentLibraryStore>>,
}

impl GraphRecords<'_> {
    /// The verified view of `record_id`, `None` when absent.
    pub fn view(&self, record_id: &str) -> Result<Option<PolicyRecordView>, PolicyRefusal> {
        let Some(properties) = self
            .core
            .and_then(|core| core.get_node_properties(record_id))
        else {
            return Ok(None);
        };
        decode_view(record_id, &properties, self.tenant_id)
    }
}

impl RecordLookup for GraphRecords<'_> {
    fn record(&self, record_id: &str) -> Result<Option<PolicyEvolutionRecord>, PolicyRefusal> {
        Ok(self.view(record_id)?.map(|view| view.record))
    }

    fn trajectory_steps(&self, trajectory_id: &str) -> Option<u64> {
        let properties = self.core?.get_node_properties(trajectory_id)?;
        let value = medulla_types::msgpack::decode_property_value(&properties).ok()?;
        (value.get("type")?.as_str()? == TRAJECTORY_NODE_TYPE)
            .then(|| value.get("step_count")?.as_u64())
            .flatten()
    }

    fn policy_component_digests(&self, policy_id: &str) -> Result<Vec<String>, PolicyRefusal> {
        let Some(library) = &self.library else {
            return Ok(Vec::new());
        };
        library
            .decision_policy_digests(self.tenant_id, policy_id)
            .map_err(|_| PolicyRefusal::RecordMissing(policy_id.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use medulla_decision_outcome_types::policy_evolution::{
        ModelPolicyVersion, POLICY_RECORD_NODE_TYPE,
    };

    fn version() -> PolicyEvolutionRecord {
        let record: ModelPolicyVersion = serde_json::from_value(serde_json::json!({
            "checkpoint_digest": "11".repeat(32), "tokenizer_digest": "22".repeat(32),
            "artifact_ref": "artifacts:base", "origin": {"origin": "base"},
        }))
        .unwrap();
        PolicyEvolutionRecord::ModelPolicyVersion { record }
    }

    /// The row the kernel would store for `record` under tenant-a.
    fn row_blob(record: &PolicyEvolutionRecord) -> (String, Vec<u8>) {
        let stored = StoredPolicyRecord {
            record_id: record.record_id("tenant-a").unwrap(),
            tenant_id: "tenant-a".to_string(),
            recorded_by: "principal:sha256:ab".to_string(),
            recorded_at_ms: 42,
            record: record.clone(),
        };
        let row = serde_json::Value::Object(stored.row().unwrap());
        (stored.record_id, rmp_serde::to_vec_named(&row).unwrap())
    }

    #[test]
    fn a_record_round_trips_through_its_node_and_stays_tenant_scoped() {
        let record = version();
        let (id, blob) = row_blob(&record);
        let view = decode_view(&id, &blob, "tenant-a").unwrap().unwrap();
        assert_eq!(view.record, record);
        assert_eq!(view.recorded_at_ms, 42);
        assert_eq!(decode_view(&id, &blob, "tenant-b"), Ok(None));
    }

    #[test]
    fn an_edited_record_is_refused_as_tampered() {
        let (id, blob) = row_blob(&version());
        let mut node = medulla_types::msgpack::decode_property_value(&blob).unwrap();
        node["record"]["record"]["artifact_ref"] = serde_json::json!("artifacts:swapped");
        let edited = rmp_serde::to_vec_named(&node).unwrap();
        assert_eq!(
            decode_view(&id, &edited, "tenant-a").unwrap_err().code(),
            "POLICY_RECORD_TAMPERED"
        );
        // A node under someone else's id never verifies either.
        let other = format!("polver:{}", "00".repeat(32));
        assert!(decode_view(&other, &blob, "tenant-a").is_err());
    }

    // spec: MEDULLA-DECISION-ENGINE-R829.5
    #[test]
    fn an_evaluation_without_a_grader_is_refused_with_the_way_out() {
        let node = serde_json::json!({
            "node_type": POLICY_RECORD_NODE_TYPE, "record_id": "poleval:1",
            "tenant_id": "tenant-a", "recorded_by": "principal:sha256:ab", "recorded_at_ms": 42,
            "record": {
                "kind": "policy_evaluation",
                "record": { "version_id": "polver:1", "verdict": "accepted" },
            },
        });
        let blob = rmp_serde::to_vec_named(&node).unwrap();
        let refused = decode_view("poleval:1", &blob, "tenant-a").unwrap_err();
        assert!(refused.to_string().ends_with(
            "poleval:1 was written by an earlier version without a grader; commit it again"
        ));
        let other = decode_view("poleval:1", &blob, "tenant-b").unwrap_err();
        assert_eq!(
            other,
            PolicyRefusal::RecordTampered("poleval:1".to_string())
        );
    }
}
