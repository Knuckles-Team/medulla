//! Served share grant and revoke (MEDULLA-IDENTITY-R023.13.3).
//!
//! `Method::RbacAdmin` with a `ShareGrant` or `ShareRevoke` op reads the node's
//! committed share keys, decides the next state with `share_transition`, and
//! commits the keys through the same per-graph gateway `ApplyMutation` uses
//! (`dispatch_graph_op`), so the graph's shard writer is the only lock taken and
//! `row_visibility` reads the committed keys. No second visibility store exists.

use super::*;
use medulla_graph_core::rls::{GrantRight, EVERY_READER};
use medulla_identity_core_types::acl::RbacAdminOp;
use medulla_isolation::isolation::share::{
    share_transition, ShareActor, ShareOp, ShareState, GRANTS_KEY, GRANT_RIGHTS_KEY, OWNER_ID_KEY,
    SHARED_SCOPE_KEY,
};
use std::collections::BTreeMap;

pub type Properties = serde_json::Map<String, serde_json::Value>;

fn encode(value: &Properties) -> Result<Vec<u8>, String> {
    rmp_serde::to_vec_named(value)
        .map_err(|error| format!("INVALID_ARGUMENT: share encoding failed: {error}"))
}

/// The share keys of a node, as committed.
pub fn state_of(node_id: &str, properties: &Properties) -> ShareState {
    let text = |key: &str| {
        properties
            .get(key)
            .and_then(serde_json::Value::as_str)
            .filter(|value| !value.is_empty())
            .map(str::to_string)
    };
    use medulla_isolation::isolation::share::SCOPE_PRIVATE;
    let shared_scope = text(SHARED_SCOPE_KEY).unwrap_or_else(|| SCOPE_PRIVATE.to_string());
    let readers = medulla_graph_core::rls::named_readers(properties.get(GRANTS_KEY));
    // A revoke leaves a private node with an empty list: it names nobody any more.
    let named = readers
        .as_ref()
        .is_some_and(|names| !names.is_empty() || shared_scope != SCOPE_PRIVATE);
    let mut grants = readers.unwrap_or_default();
    grants.sort();
    let mut rights: BTreeMap<String, GrantRight> = grants
        .iter()
        .map(|name| (name.clone(), GrantRight::of(properties, name)))
        .collect();
    if !named && GrantRight::of(properties, EVERY_READER) == GrantRight::Write {
        rights.insert(EVERY_READER.to_string(), GrantRight::Write);
    }
    ShareState {
        node_id: node_id.to_string(),
        owner_id: text(OWNER_ID_KEY),
        shared_scope,
        grants,
        rights,
        named,
    }
}

/// The answer for a node that does not exist, which is also the answer for a
/// node the caller cannot see.
pub fn node_absent(node_id: &str) -> String {
    format!("INVALID_ARGUMENT: node '{node_id}' does not exist")
}

/// Whether the actor may see the node: its owner, an administrator, a named
/// grantee, or anyone when the node is shared with the whole tenant.
pub fn visible_to(state: &ShareState, actor: &ShareActor) -> bool {
    actor.admin
        || actor.delegation.is_some()
        || state.owner_id.as_deref() == Some(actor.principal_id.as_str())
        || state.open_to_tenant()
        || state.grants.contains(&actor.principal_id)
}

/// Whether a write answer means the write took effect: a failed compare-and-set
/// answers `false`.
fn took_effect(response: &Response) -> bool {
    !matches!(
        &response.result,
        Some(ResultPayload::Bool(false))
            | Some(ResultPayload::Json(serde_json::Value::Bool(false)))
    )
}

/// Read one node's committed properties through the graph gateway. `Ok(None)`
/// is an absent node; a refusal (tenant mismatch, access denied) is returned as
/// the refusal text.
pub async fn read_node(
    state: &Arc<RwLock<ServerState>>,
    req: &DispatchHeader,
    verified_context: &VerifiedRequestContext,
    graph: &str,
    node_id: &str,
) -> Result<Option<Properties>, String> {
    let response = dispatch_graph_op(
        state,
        graph,
        req.id,
        req.agent_id.as_deref(),
        verified_context,
        Method::GetNodeProperties {
            node_id: node_id.to_string(),
        },
    )
    .await;
    if let Some(refusal) = response.refusal_text() {
        return Err(refusal);
    }
    match response.result {
        Some(ResultPayload::Raw(bytes)) => medulla_types::msgpack::decode_property_object(&bytes)
            .map(Some)
            .map_err(|_| "INVALID_ARGUMENT: the node properties are malformed".to_string()),
        Some(ResultPayload::Json(serde_json::Value::Object(object))) => Ok(Some(object)),
        _ => Ok(None),
    }
}

/// One durable write of a share. A commit's batch id is derived from the request's idempotency
/// key, graph and caller, so the write runs under its own derived attempt named by `purpose`
/// and never replays another committed batch of the same request.
async fn write(
    state: &Arc<RwLock<ServerState>>,
    req: &DispatchHeader,
    verified_context: &VerifiedRequestContext,
    purpose: &str,
    graph: &str,
    method: Method,
) -> Result<Response, String> {
    let step_context = verified_context.with_derived_attempt(purpose);
    let response = dispatch_graph_op(
        state,
        graph,
        req.id,
        req.agent_id.as_deref(),
        &step_context,
        method,
    )
    .await;
    match response.refusal_text() {
        Some(refusal) => Err(refusal),
        None => Ok(response),
    }
}

/// Serve one `ShareGrant` or `ShareRevoke`. Every refusal is decided before the
/// first write, so a refused share changes nothing.
pub async fn apply_share_op(
    state: &Arc<RwLock<ServerState>>,
    req: &DispatchHeader,
    verified_context: &VerifiedRequestContext,
    op: RbacAdminOp,
) -> Response {
    use medulla_protocol_types_result_contract::result_contract::security as results;
    let granting = matches!(op, RbacAdminOp::ShareGrant(_));
    match share_op_outcome(state, req, verified_context, op).await {
        Ok(shared) if granting => Response::ok(
            req.id,
            ResultPayload::scalar::<results::RbacShareGrant>(granted_text(&shared).to_string()),
        ),
        Ok(_) => Response::ok(
            req.id,
            ResultPayload::scalar::<results::RbacShareRevoke>("share_revoked".to_string()),
        ),
        Err(refusal) => Response::err(req.id, refusal),
    }
}

/// The answer of a grant: it says who reads the node when that is not a whole scope.
fn granted_text(shared: &ShareState) -> &'static str {
    match (shared.named, shared.grants.is_empty()) {
        (false, _) => "share_granted",
        (true, false) => "share_granted: only the owner and the named readers read the node",
        (true, true) => "share_granted: only the owner reads the node, no reader is named",
    }
}

/// The share a served op leaves on its node.
async fn share_op_outcome(
    state: &Arc<RwLock<ServerState>>,
    req: &DispatchHeader,
    verified_context: &VerifiedRequestContext,
    op: RbacAdminOp,
) -> Result<ShareState, String> {
    let share = match op {
        RbacAdminOp::ShareGrant(grant) => ShareOp::Grant(grant),
        RbacAdminOp::ShareRevoke(revoke) => ShareOp::Revoke(revoke),
        _ => return Err("INVALID_ARGUMENT: not a share operation".to_string()),
    };
    let node_id = match &share {
        ShareOp::Grant(grant) => grant.node_id.clone(),
        ShareOp::Revoke(revoke) => revoke.node_id.clone(),
    };
    let graph = req.graph.as_str();
    // A node the caller may not see answers exactly as an absent node does, so a
    // refusal never reveals that a hidden node exists.
    let properties = match read_node(state, req, verified_context, graph, &node_id).await {
        Ok(Some(properties)) => properties,
        Ok(None) => return Err(node_absent(&node_id)),
        Err(refusal) if refusal.starts_with("UNIT_OUT_OF_SCOPE") => {
            return Err(node_absent(&node_id))
        }
        Err(refusal) => return Err(refusal),
    };
    let current = state_of(&node_id, &properties);
    let actor = ShareActor {
        principal_id: verified_context.principal().to_string(),
        admin: verified_context.is_administrator(),
        delegation: None,
    };
    if !visible_to(&current, &actor) {
        return Err(node_absent(&node_id));
    }
    // What is kept for one agent is shared by the person only (MEDULLA-DECISION-ENGINE-R651.15).
    if medulla_graph_core::rls::KeptFor::of(&properties).is_some()
        && verified_context.reader() != medulla_graph_core::rls::Reader::Person
    {
        return Err(format!(
            "ACCESS_DENIED: node '{node_id}' is kept for one agent; only the person shares it"
        ));
    }
    let next = share_transition(&current, &share, &actor).map_err(|refusal| refusal.to_string())?;

    // No share commits unaudited: the reservation is appended before any write, and
    // a refused reservation refuses the share with the writer's own code.
    let event = ShareEvent::new(
        if matches!(share, ShareOp::Grant(_)) {
            "RbacAdmin.ShareGrant"
        } else {
            "RbacAdmin.ShareRevoke"
        },
        &node_id,
        &current.shared_scope,
        &next.shared_scope,
        &next.grants,
    );
    record_share_event(state, req, verified_context, &event, SharePhase::Reserved).await?;
    match commit_share(state, req, verified_context, &node_id, &properties, &next).await {
        Ok(()) => {
            record_share_event(state, req, verified_context, &event, SharePhase::Ok).await?;
            Ok(next)
        }
        Err(refusal) => {
            // The refusal stands; a failed audit append cannot change it.
            let _ =
                record_share_event(state, req, verified_context, &event, SharePhase::Error).await;
            Err(refusal)
        }
    }
}

/// The phase of a share's audit event: the reservation before any write, then the
/// outcome.
#[derive(Clone, Copy)]
pub enum SharePhase {
    Reserved,
    Ok,
    Error,
}

/// The audit-chain event of one served share (MEDULLA-IDENTITY-R023.13.5).
pub struct ShareEvent {
    pub op: &'static str,
    pub node_id: String,
    pub prior: String,
    pub next: String,
    pub grantee_digest: String,
    pub request_id: String,
    /// The reason the actor was allowed to change the share, when it acted under a
    /// verified product role (MEDULLA-TYPED-PACKS-R805.3); the audit entry records it.
    pub authority: Option<String>,
}

impl ShareEvent {
    /// The event of a share that moves `node_id` from `prior` to `next` and leaves
    /// `grants` as its grantee list; the digest does not depend on their order.
    pub fn new(
        op: &'static str,
        node_id: &str,
        prior: &str,
        next: &str,
        grants: &[String],
    ) -> Self {
        Self {
            op,
            node_id: node_id.to_string(),
            prior: prior.to_string(),
            next: next.to_string(),
            grantee_digest: grantee_digest(grants),
            request_id: uuid::Uuid::new_v4().to_string(),
            authority: None,
        }
    }

    /// The same event with the reason the actor was allowed to share.
    pub fn with_authority(mut self, reason: String) -> Self {
        self.authority = Some(reason);
        self
    }

    /// The operation-audit record of one phase of this share.
    #[cfg(feature = "security")]
    pub fn audit_record(
        &self,
        tenant: &str,
        principal: &str,
        reservation: bool,
        outcome: medulla_store::redb_store::audit_status::AuditStatus,
    ) -> medulla_store::redb_store::OperationAuditEvent {
        use medulla_store::redb_store::audit_status::AuditStatus;
        medulla_store::redb_store::OperationAuditEvent {
            tenant: tenant.to_string(),
            principal: principal.to_string(),
            op: self.op.to_string(),
            surface: "rbac_admin".to_string(),
            params_sha256: self.grantee_digest.clone(),
            status: if reservation {
                AuditStatus::Reserved
            } else {
                outcome
            },
            request_id: self.request_id.clone(),
            audit_class: "event".to_string(),
            subject_iri: Some(self.node_id.clone()),
            policy_iri: Some(match &self.authority {
                Some(reason) => format!("{}->{};authority={reason}", self.prior, self.next),
                None => format!("{}->{}", self.prior, self.next),
            }),
            evidence: Default::default(),
        }
    }
}

/// Lowercase-hex SHA-256 over the sorted grantee list joined by newlines (the
/// digest of the empty string when the list is empty).
fn grantee_digest(grants: &[String]) -> String {
    use sha2::{Digest, Sha256};
    let mut sorted = grants.to_vec();
    sorted.sort();
    Sha256::digest(sorted.join("\n").as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Append one phase of a share's `OP_AUDIT` event to the request graph's audit
/// chain. The commit revision of a share is the chain `seq` of its `Ok` entry.
#[cfg(feature = "security")]
pub async fn record_share_event(
    state: &Arc<RwLock<ServerState>>,
    req: &DispatchHeader,
    verified_context: &VerifiedRequestContext,
    event: &ShareEvent,
    phase: SharePhase,
) -> Result<(), String> {
    let authority =
        medulla_server_api_knob_config::carrier::CarrierAuthority::from_verified(verified_context)?;
    use medulla_store::redb_store::audit_status::AuditStatus;
    let record = match phase {
        SharePhase::Reserved => event.audit_record(
            authority.tenant_scope(),
            authority.actor_scope(),
            true,
            AuditStatus::Ok,
        ),
        SharePhase::Ok => event.audit_record(
            authority.tenant_scope(),
            authority.actor_scope(),
            false,
            AuditStatus::Ok,
        ),
        SharePhase::Error => event.audit_record(
            authority.tenant_scope(),
            authority.actor_scope(),
            false,
            AuditStatus::Error,
        ),
    };
    let response = medulla_server_graph::dispatch::graph_pipeline::dispatch_audit_append_for_graph(
        state, &req.graph, req.id, record,
    )
    .await;
    match response.refusal_text() {
        Some(refusal) => Err(refusal),
        None => Ok(()),
    }
}

#[cfg(not(feature = "security"))]
pub(super) async fn record_share_event(
    _state: &Arc<RwLock<ServerState>>,
    _req: &DispatchHeader,
    _verified_context: &VerifiedRequestContext,
    _event: &ShareEvent,
    _phase: SharePhase,
) -> Result<(), String> {
    Err("AUDIT_WRITER_UNAVAILABLE: share requires the durable audit chain".to_string())
}

/// Commit an accepted share: the node's share keys in one compare-and-set commit. A commons
/// share is the node's own `_shared_scope = commons`; no second copy of the node exists.
pub async fn commit_share(
    state: &Arc<RwLock<ServerState>>,
    req: &DispatchHeader,
    verified_context: &VerifiedRequestContext,
    node_id: &str,
    properties: &Properties,
    next: &ShareState,
) -> Result<(), String> {
    let node_id = node_id.to_string();
    let graph = req.graph.as_str();
    // Every key, so that a share decided on an older list never brings a withdrawn name back.
    let conditions: Properties = [SHARED_SCOPE_KEY, GRANTS_KEY, GRANT_RIGHTS_KEY]
        .into_iter()
        .map(|key| {
            let read = properties.get(key).cloned();
            (key.to_string(), read.unwrap_or(serde_json::Value::Null))
        })
        .collect();
    let mut updates = Properties::new();
    updates.insert(
        SHARED_SCOPE_KEY.to_string(),
        serde_json::Value::String(next.shared_scope.clone()),
    );
    updates.insert(
        GRANTS_KEY.to_string(),
        // No list says "every member"; an empty list says "nobody".
        if next.open_to_tenant() {
            serde_json::Value::Null
        } else {
            serde_json::Value::from(next.grants.clone())
        },
    );
    let rights = next.rights.iter();
    let rights: Properties = rights
        .map(|(name, right)| (name.clone(), right.stored().into()))
        .collect();
    updates.insert(
        GRANT_RIGHTS_KEY.to_string(),
        if rights.is_empty() {
            serde_json::Value::Null
        } else {
            serde_json::Value::Object(rights)
        },
    );
    let committed = write(
        state,
        req,
        verified_context,
        "share-node-commit",
        graph,
        Method::CompareAndSetNodeFields {
            node_id: node_id.clone(),
            conditions_msgpack: encode(&conditions)?,
            updates_msgpack: encode(&updates)?,
        },
    )
    .await;
    match committed {
        Ok(response) if took_effect(&response) => Ok(()),
        Ok(_) => Err("INVALID_ARGUMENT: the share changed since it was read".to_string()),
        Err(refusal) => Err(refusal),
    }
}
