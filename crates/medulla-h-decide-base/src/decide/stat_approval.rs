//! Approving is an act of its own (MEDULLA-IDENTITY-R760.39).
//!
//! A person approves one record, or one tiered promotion, in a session of their own. The engine
//! stamps who approved and when; the commit or the promotion that follows, by whoever may do
//! it, only refers to the stored approval. It counts for one digest and for one record, within
//! its age, and no longer once the engine knows that the approver lost the right.

use crate::decide::SharedState;
use medulla_decision_policy_types::decision::approval::{
    check_approval, ApprovalRefusal, ApprovalSubject, RecordedApproval,
};
use medulla_persistence_records::agent_library::AgentLibraryStore;
use medulla_persistence_records::decision_jobs::{decode_artifact, encode_artifact};
use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;
use medulla_types_contract::contract::Digest256;
use serde::{Deserialize, Serialize};

const APPROVAL_PREFIX: &str = "approval:";
const APPROVAL_USE_PREFIX: &str = "approval-use:";
/// The right the act asks.
const RIGHT: &str = "approvals:decide";
/// The longest name or digest of a subject, in bytes.
const MAX_TEXT_BYTES: usize = 1_024;

/// A stored approval with what the engine knew of the approver's right.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredApproval {
    approval: RecordedApproval,
    /// Whether the engine's own identity store conferred the right when it was given. For a
    /// right that came with the request alone the engine can not see its end.
    right_from_store: bool,
}

/// The approvals a commit rests on: the one it refers to, which counts when the record's policy
/// asks for one, and every one the commit spends.
#[derive(Default)]
pub struct Approved {
    pub approval: Option<RecordedApproval>,
    pub spent: Vec<String>,
}

/// What the engine's identity store says of `principal`'s right to approve: `None` when it does
/// not hold the principal, else whether it is active, and whether a role confers the right.
async fn standing(state: &SharedState, principal: &str) -> Option<(bool, bool)> {
    let guard = state.read().await;
    let known = guard
        .isolation
        .rbac()
        .identity_store()
        .resolve(principal, &medulla_capabilities::scopes::ScopeRegistry)
        .ok()?;
    let confers = medulla_server_api_knob_config::authority_context::scopes_allow_method(
        &known.scopes.into_iter().collect::<Vec<_>>(),
        RIGHT,
        guard.isolation.has_admin_capability(principal),
    );
    Some((known.status.is_active(), confers))
}

fn check_subject(subject: &ApprovalSubject) -> Result<(), String> {
    let texts = match subject {
        ApprovalSubject::Record {
            record_id,
            record_digest,
        } => vec![record_id, record_digest],
        ApprovalSubject::SkillTier {
            skill_ref,
            revision,
            receipt_digest,
            ..
        } => vec![skill_ref, revision, receipt_digest],
    };
    let fits = |text: &&String| !text.trim().is_empty() && text.len() <= MAX_TEXT_BYTES;
    if texts.iter().all(fits) {
        return Ok(());
    }
    Err(super::stat_support::invalid_parameter(format!(
        "what is approved is named in 1 to {MAX_TEXT_BYTES} bytes"
    )))
}

/// Serve `approve`: store the approval of the verified caller, who is a person in a session of
/// their own. A service, an agent and a run on behalf of a person approve nothing.
pub async fn record(
    state: &SharedState,
    store: &AgentLibraryStore,
    verified: &VerifiedRequestContext,
    subject: ApprovalSubject,
    now_ms: u64,
) -> Result<RecordedApproval, String> {
    if !verified.is_person_in_session() {
        return Err("ACCESS_DENIED: a person approves, not a service, an agent or a run".into());
    }
    if matches!(subject, ApprovalSubject::SkillTier { .. })
        && !verified.allows_action(
            medulla_decision_statistical_types::decision::promotion_tier::SCOPE_REVIEW,
        )
    {
        return Err(super::stat_skill_tier::review_scope_required());
    }
    check_subject(&subject)?;
    let principal = verified.principal();
    let named = serde_json::to_vec(&(&subject, principal, now_ms)).map_err(|e| e.to_string())?;
    let approval = RecordedApproval {
        approval_ref: format!("{APPROVAL_PREFIX}{}", Digest256::sha256(&named).to_hex()),
        subject,
        reviewer_principal: principal.to_owned(),
        approved_at_ms: now_ms,
    };
    let row = StoredApproval {
        approval: approval.clone(),
        right_from_store: standing(state, principal)
            .await
            .is_some_and(|(_, held)| held),
    };
    store.put_decision_artifacts(
        verified.tenant(),
        &[(approval.approval_ref.clone(), encode_artifact(&row)?)],
    )?;
    Ok(approval)
}

/// The approval `approval_ref` names, when the tenant holds it and its approver may still
/// approve. An unknown reference and one of another tenant answer alike.
pub async fn referred(
    state: &SharedState,
    store: &AgentLibraryStore,
    tenant: &str,
    approval_ref: &str,
) -> Result<RecordedApproval, String> {
    let missing = || ApprovalRefusal::Missing.message();
    if !approval_ref.starts_with(APPROVAL_PREFIX) {
        return Err(missing());
    }
    let bytes = store
        .decision_artifact(tenant, approval_ref)?
        .ok_or_else(missing)?;
    let row: StoredApproval = decode_artifact(&bytes, "approval")?;
    let lost = standing(state, &row.approval.reviewer_principal)
        .await
        .is_some_and(|(active, held)| !active || (row.right_from_store && !held));
    if lost {
        return Err(ApprovalRefusal::Withdrawn.message());
    }
    Ok(row.approval)
}

/// [`referred`] for `subject`, at `now_ms`.
pub async fn admitted(
    state: &SharedState,
    store: &AgentLibraryStore,
    tenant: &str,
    approval_ref: &str,
    (subject, now_ms, max_age_s): (&ApprovalSubject, u64, u64),
) -> Result<RecordedApproval, String> {
    let approval = referred(state, store, tenant, approval_ref).await?;
    check_approval(Some(&approval), subject, now_ms, max_age_s)
        .map_err(ApprovalRefusal::message)?;
    Ok(approval)
}

/// The row that spends `approval_ref` on `record_id`: written with the record, it leaves the
/// approval to that record alone. A repeat of the same commit writes the same row.
pub fn use_row(
    store: &AgentLibraryStore,
    tenant: &str,
    approval_ref: &str,
    record_id: &str,
) -> Result<(String, Vec<u8>), String> {
    let key = format!("{APPROVAL_USE_PREFIX}{approval_ref}");
    let row = encode_artifact(&record_id.to_owned())?;
    match store.decision_artifact(tenant, &key)? {
        Some(held) if held != row => Err(ApprovalRefusal::Used.message()),
        _ => Ok((key, row)),
    }
}
