use super::common::deserialize_required_option;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum PlacementRouteSchemaVersion {
    #[serde(rename = "1")]
    V1,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum PlacementRouteRequestSchemaVersion {
    #[serde(rename = "1")]
    V1,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum ClaimWorkItemRequestSchemaVersion {
    #[serde(rename = "1")]
    V1,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum ClaimWorkItemResultSchemaVersion {
    #[serde(rename = "1")]
    V1,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum ClaimWorkItemResultReason {
    #[serde(rename = "claimed")]
    Claimed,
    #[serde(rename = "empty")]
    Empty,
    #[serde(rename = "tenant_quota")]
    TenantQuota,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum EvidenceBundleSchemaVersion {
    #[serde(rename = "1")]
    V1,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum OperationResultSchemaVersion {
    #[serde(rename = "1")]
    V1,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum OperationResultOutcome {
    #[serde(rename = "succeeded")]
    Succeeded,
    #[serde(rename = "failed")]
    Failed,
    #[serde(rename = "redirected")]
    Redirected,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum OperationRedirectKind {
    #[serde(rename = "placement")]
    Placement,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlacementRoute {
    pub schema_version: PlacementRouteSchemaVersion,
    pub route_id: String,
    pub tenant_ref: String,
    pub partition_ref: String,
    pub authoritative: bool,
    pub placed: bool,
    pub group: u64,
    pub epoch: u64,
    pub fencing_token: u64,
    pub stale: bool,
    #[serde(deserialize_with = "deserialize_required_option")]
    pub leader_ref: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct PlacementRouteRequest {
    pub schema_version: PlacementRouteRequestSchemaVersion,
    pub tenant_ref: String,
    pub partition_ref: String,
    pub client_epoch: u64,
}

/// Who submitted a WorkItem: the principal and tenant of the verified request, written by the
/// engine and never taken from a body (MEDULLA-IDENTITY-R763.2).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct WorkItemSubmitter {
    pub principal: String,
    pub tenant: String,
}

/// Who acts on a WorkItem, as the engine writes it onto a submit or a cancel before consensus.
/// A client value is refused.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct WorkItemActor {
    pub principal: String,
    pub tenant: String,
    /// The actor may act on an item of the tenant that somebody else submitted
    /// (MEDULLA-IDENTITY-R763.5).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub any_item: bool,
}

impl WorkItemActor {
    /// The submitter a row records for this actor.
    pub fn submitter(&self) -> WorkItemSubmitter {
        WorkItemSubmitter {
            principal: self.principal.clone(),
            tenant: self.tenant.clone(),
        }
    }

    /// Whether the actor may act on an item `submitter` submitted; `None` is an item without one.
    pub fn may_act_on(&self, submitter: Option<&WorkItemSubmitter>) -> bool {
        self.any_item || submitter.is_some_and(|submitter| *submitter == self.submitter())
    }
}

super::common::strict_nullable_request! {
pub struct ClaimWorkItemRequest {
    pub schema_version: ClaimWorkItemRequestSchemaVersion,
    #[cfg_attr(feature = "contract-schema", schemars(extend("x-medulla-nonblank" = true)))]
    pub tenant_ref: String,
    #[serde(deserialize_with = "deserialize_required_option")]
    #[cfg_attr(feature = "contract-schema", schemars(extend("x-medulla-required-presence" = true)))]
    pub work_item_id: Option<String>,
    #[serde(deserialize_with = "deserialize_required_option")]
    #[cfg_attr(feature = "contract-schema", schemars(extend("x-medulla-required-presence" = true)))]
    pub queue_ref: Option<String>,
    #[serde(deserialize_with = "deserialize_required_option")]
    #[cfg_attr(feature = "contract-schema", schemars(extend("x-medulla-required-presence" = true)))]
    pub resource_class: Option<String>,
    #[serde(deserialize_with = "deserialize_required_option")]
    #[cfg_attr(feature = "contract-schema", schemars(extend("x-medulla-required-presence" = true)))]
    pub fairness_group: Option<String>,
    #[cfg_attr(feature = "contract-schema", schemars(extend("x-medulla-nonblank" = true)))]
    pub worker_ref: String,
    #[cfg_attr(feature = "contract-schema", schemars(extend("x-medulla-strict-scalar" = true)))]
    pub now_ms: u64,
    #[cfg_attr(feature = "contract-schema", schemars(range(min = 1), extend("x-medulla-strict-scalar" = true)))]
    pub lease_ms: u64,
    #[cfg_attr(feature = "contract-schema", schemars(range(min = 1, max = 4096), extend("x-medulla-strict-scalar" = true)))]
    pub max_tenant_in_flight: u64,
    /// The principal the named item must have been submitted by. It needs `work_item_id`;
    /// another submitter refuses `WORK_ITEM_SUBMITTER_MISMATCH` and writes nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_submitter: Option<String>,
}
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct ClaimWorkItemResult {
    pub schema_version: ClaimWorkItemResultSchemaVersion,
    pub claimed: bool,
    pub reason: ClaimWorkItemResultReason,
    #[serde(deserialize_with = "deserialize_required_option")]
    pub work_item_id: Option<String>,
    #[serde(deserialize_with = "deserialize_required_option")]
    pub kind: Option<String>,
    #[serde(deserialize_with = "deserialize_required_option")]
    pub payload_ref: Option<String>,
    #[serde(deserialize_with = "deserialize_required_option")]
    pub lease_holder_ref: Option<String>,
    #[serde(deserialize_with = "deserialize_required_option")]
    pub lease_epoch: Option<u64>,
    #[serde(deserialize_with = "deserialize_required_option")]
    pub fencing_token: Option<u64>,
    #[serde(deserialize_with = "deserialize_required_option")]
    pub lease_expires_at_ms: Option<u64>,
    #[serde(deserialize_with = "deserialize_required_option")]
    pub attempt: Option<u64>,
    #[serde(deserialize_with = "deserialize_required_option")]
    pub max_attempts: Option<u64>,
    #[serde(deserialize_with = "deserialize_required_option")]
    pub tenant_in_flight: Option<u64>,
    pub changed_work_item_ids: Vec<String>,
    /// The identity digests the item was submitted with, read from the stored
    /// item at claim time. Always present on the wire: the value on a claimed
    /// item that carries them (a native run), null otherwise; a worker commits
    /// its trace bundle against exactly these.
    #[serde(deserialize_with = "deserialize_required_option")]
    pub capability_digest: Option<String>,
    #[serde(deserialize_with = "deserialize_required_option")]
    pub catalog_digest: Option<String>,
    #[serde(deserialize_with = "deserialize_required_option")]
    pub model_digest: Option<String>,
    #[serde(deserialize_with = "deserialize_required_option")]
    pub policy_digest: Option<String>,
    /// The delegating agent (the item's `context.agent_id`).
    #[serde(deserialize_with = "deserialize_required_option")]
    pub delegator_id: Option<String>,
    /// The agent selected to run it (the item's `metadata.agent_id`).
    #[serde(deserialize_with = "deserialize_required_option")]
    pub selected_agent_id: Option<String>,
    #[serde(deserialize_with = "deserialize_required_option")]
    pub delegation_id: Option<String>,
    /// The verified submitter, present only when the claim named `expected_submitter`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub submitter: Option<WorkItemSubmitter>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct EvidenceBundle {
    pub schema_version: EvidenceBundleSchemaVersion,
    #[cfg_attr(feature = "contract-schema", schemars(extend("x-medulla-nonblank" = true)))]
    pub bundle_id: String,
    #[cfg_attr(feature = "contract-schema", schemars(extend("x-medulla-strict-scalar" = true)))]
    pub resolved: bool,
    #[serde(deserialize_with = "deserialize_required_option")]
    pub answer_ref: Option<String>,
    pub claims: Vec<EvidenceClaim>,
    #[cfg_attr(feature = "contract-schema", schemars(extend("uniqueItems" = true)))]
    pub policy_exclusions: Vec<String>,
    pub next_action_refs: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct EvidenceClaim {
    pub claim_ref: String,
    pub kind: String,
    #[serde(deserialize_with = "deserialize_required_option")]
    pub score: Option<f64>,
    pub confidence: f64,
    pub valid_time: EvidenceTimeRange,
    pub transaction_time: EvidenceTimeRange,
    pub source_refs: Vec<String>,
    pub evidence_locus_refs: Vec<String>,
    pub contradiction_refs: Vec<String>,
    pub proof_refs: Vec<String>,
    pub policy_labels: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct EvidenceTimeRange {
    #[serde(deserialize_with = "deserialize_required_option")]
    pub start_ms: Option<u64>,
    #[serde(deserialize_with = "deserialize_required_option")]
    pub end_ms: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OperationResult {
    pub schema_version: OperationResultSchemaVersion,
    pub operation_id: String,
    #[serde(rename = "status")]
    pub outcome: OperationResultOutcome,
    #[serde(deserialize_with = "deserialize_required_option")]
    pub result_kind: Option<String>,
    #[serde(deserialize_with = "deserialize_required_option")]
    pub result_ref: Option<String>,
    #[serde(deserialize_with = "deserialize_required_option")]
    pub error: Option<OperationError>,
    #[serde(deserialize_with = "deserialize_required_option")]
    pub redirect: Option<OperationRedirect>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OperationError {
    pub code: String,
    pub retryable: bool,
    pub correlation_id: String,
    #[serde(deserialize_with = "deserialize_required_option")]
    pub detail_ref: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OperationRedirect {
    pub kind: OperationRedirectKind,
    pub target_ref: String,
    pub group: u64,
    pub epoch: u64,
    pub fencing_token: u64,
    #[serde(deserialize_with = "deserialize_required_option")]
    pub leader_ref: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    // proves R784.2: OperationResult.status is a set-once outcome, not a lifecycle: it leaves the ...
    // spec: MEDULLA-PLACEMENT-R784.2
    #[test]
    fn outcome_field_keeps_the_status_wire_name() {
        let result = OperationResult {
            schema_version: OperationResultSchemaVersion::V1,
            operation_id: "op-1".into(),
            outcome: OperationResultOutcome::Redirected,
            result_kind: None,
            result_ref: None,
            error: None,
            redirect: Some(OperationRedirect {
                kind: OperationRedirectKind::Placement,
                target_ref: "graph-a".into(),
                group: 3,
                epoch: 17,
                fencing_token: 3,
                leader_ref: Some("node:2".into()),
            }),
        };
        assert_eq!(
            serde_json::to_string(&result).unwrap(),
            "{\"schema_version\":\"1\",\"operation_id\":\"op-1\",\"status\":\"redirected\",\
             \"result_kind\":null,\"result_ref\":null,\"error\":null,\"redirect\":{\
             \"kind\":\"placement\",\"target_ref\":\"graph-a\",\"group\":3,\"epoch\":17,\
             \"fencing_token\":3,\"leader_ref\":\"node:2\"}}"
        );
        let bytes = rmp_serde::to_vec_named(&result).unwrap();
        assert_eq!(
            rmp_serde::from_slice::<OperationResult>(&bytes).unwrap(),
            result
        );
    }
}
