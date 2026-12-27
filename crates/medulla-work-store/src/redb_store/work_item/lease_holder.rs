//! Who holds the lease of a WorkItem (MEDULLA-IDENTITY-R760.41).
//!
//! The worker name, the epoch and the token of a lease are words of the request, and everybody
//! who reads the item can say them. The holder is the verified caller of the claim. The claim
//! stores it, and every act that needs the lease compares it with its own verified caller.

use medulla_protocol_types::protocol::Method;
use medulla_types_contract::contract::ServerErrorCode;

use super::*;

/// The verified caller that claimed the item last. It stays after the lease ended, because a
/// receipt of the effect may arrive later.
pub const LEASE_HOLDER: &str = "lease_holder";

/// Whether that claim named the submitter of the item (MEDULLA-IDENTITY-R763.3). Such a holder
/// works for the submitter and writes the state of its run (MEDULLA-IDENTITY-R760.41).
pub const LEASE_FOR_SUBMITTER: &str = "lease_for_submitter";

/// What an act needs of the holder.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Needs {
    /// The caller holds the lease while one is held.
    Lease,
    /// The caller is the last one that held it, also after its end.
    LastLease,
}

/// The item whose lease `method` uses: its tenant, its id and what the act needs.
fn lease_used<'a>(
    graph: &str,
    method: &'a Method,
) -> Result<Option<(&'a str, std::borrow::Cow<'a, str>, Needs)>, String> {
    use Needs::{LastLease, Lease};
    let of = |tenant: &'a String, item: &'a String, needs| {
        Ok(Some((tenant.as_str(), item.as_str().into(), needs)))
    };
    match method {
        Method::RenewWorkItemLease {
            tenant,
            work_item_id,
            ..
        }
        | Method::CommitWorkItemResult {
            tenant,
            work_item_id,
            ..
        }
        | Method::DeferWorkItem {
            tenant,
            work_item_id,
            ..
        } => of(tenant, work_item_id, Lease),
        Method::CasWorkItemMetadata { request } if request.expected_lease.is_some() => {
            of(&request.tenant_ref, &request.work_item_id, Lease)
        }
        Method::MarkWorkItemEffectStarted { request } => {
            of(&request.tenant, &request.work_item_id, Lease)
        }
        Method::RecordEffectReceipt { request } => {
            of(&request.tenant, &request.work_item_id, LastLease)
        }
        Method::SubmitAdmittedRequest { request } => {
            of(&request.request.tenant, &request.work_item_id, Lease)
        }
        Method::IssueControlLease { request } => match &request.pending_call_registration {
            Some(pending) => of(&request.tenant, &pending.work_item.work_item_id, Lease),
            None => Ok(None),
        },
        Method::ReserveDevelopmentLane { request } => {
            of(&request.tenant_ref, &request.work_item_id, Lease)
        }
        Method::RenewDevelopmentLane { request } => {
            of(&request.tenant_ref, &request.work_item_id, Lease)
        }
        Method::ObserveDevelopmentLane { request } => {
            of(&request.tenant_ref, &request.work_item_id, Lease)
        }
        // A lane ends after the lease of its item did as well.
        Method::FinishDevelopmentLane { request } => {
            of(&request.tenant_ref, &request.work_item_id, LastLease)
        }
        // Who cleans up holds an item of its own for it.
        Method::CleanupDevelopmentLane { request } => {
            of(&request.tenant_ref, &request.cleanup_work_item_id, Lease)
        }
        Method::PublishRunCheckpoint { request } => {
            of(&request.tenant, &request.work_item_id, Lease)
        }
        Method::PublishCurrentPlan { request } => {
            let item = run_owner::work_item_id(graph, &request.tenant, &request.snapshot.run_id)?;
            Ok(Some((request.tenant.as_str(), item.into(), Lease)))
        }
        _ => Ok(None),
    }
}

/// Store on a claimed row who holds its lease, and whether the claim named the submitter.
pub fn record_holder(
    props: &mut serde_json::Map<String, serde_json::Value>,
    claimant: Option<&str>,
    for_submitter: bool,
) {
    let holder = claimant.map_or(serde_json::Value::Null, serde_json::Value::from);
    props.insert(LEASE_HOLDER.into(), holder);
    props.insert(LEASE_FOR_SUBMITTER.into(), for_submitter.into());
}

/// Whether `caller` made the last claim of the item and named its submitter there.
pub(super) fn works_for_submitter(
    props: &serde_json::Map<String, serde_json::Value>,
    caller: &str,
) -> bool {
    !caller.is_empty()
        && props.get(LEASE_HOLDER).and_then(serde_json::Value::as_str) == Some(caller)
        && props.get(LEASE_FOR_SUBMITTER) == Some(&true.into())
}

/// Refuse an act that needs the lease of an item when its verified caller did not claim it.
/// An absent item and one of another tenant are left to the act, which answers for them.
pub fn refuse_foreign_lease(
    graph: &str,
    method: &Method,
    caller: Option<&str>,
    nodes: &ScopedOwnerTableMut<'_, (&'static str, &'static str), &'static [u8]>,
    crypto: DurableCrypto<'_>,
) -> Result<(), String> {
    let Some((tenant, item, needs)) = lease_used(graph, method)? else {
        return Ok(());
    };
    let Some(row) = nodes.get((graph, item.as_ref()))? else {
        return Ok(());
    };
    let props: serde_json::Map<String, serde_json::Value> =
        decode_durable(&crypto.unseal(row.value())?)?;
    if holds(&props, tenant, needs, caller) {
        return Ok(());
    }
    Err(format!(
        "{}: the lease of this WorkItem belongs to the caller that claimed it",
        ServerErrorCode::LeaseHeldByAnother
    ))
}

/// End the lease of an item for an administrator, as if it had expired now. The old holder is
/// fenced from then on; nobody needs its token.
pub fn apply_recover_lease_row(
    (graph, tenant, work_item_id): (&str, &str, &str),
    recoverer: Option<&medulla_result_types::epistemic_operations::WorkItemActor>,
    now_ms: u64,
    nodes: &mut ScopedOwnerTableMut<'_, (&'static str, &'static str), &'static [u8]>,
    transitions: &mut ScopedOwnerTableMut<'_, (&'static str, &'static str, u64), &'static [u8]>,
    crypto: DurableCrypto<'_>,
) -> Result<Option<medulla_protocol_types_result_contract::support_04::ResultPayload>, String> {
    use medulla_protocol_types_result_contract::result_contract::coordination::{
        RecoverWorkItemLease, WorkItemRecoverOutcome, WorkItemTransition,
    };
    let answer = |transition| {
        medulla_protocol_types_result_contract::support_04::ResultPayload::of::<RecoverWorkItemLease>(
            transition,
        )
        .map(Some)
    };
    let visible = super::control_lease::load_row(nodes, graph, work_item_id, crypto)?
        .filter(|_| recoverer.is_some_and(|actor| actor.any_item))
        .filter(|props| {
            property_string(props, medulla_types::tenant_identity::NODE_TENANT_PROPERTY) == tenant
        });
    let Some(mut props) = visible else {
        return answer(unchanged_transition(WorkItemRecoverOutcome::Missing, None));
    };
    if !super::machine::holds_lease_row(&props) {
        let outcome = WorkItemRecoverOutcome::NotLeased;
        return answer(unchanged_transition(outcome, Some(work_item_id)));
    }
    let now_s = now_ms as f64 / 1000.0;
    let status = property_string(&props, "status").to_string();
    props.insert("lease_expires_at".into(), (now_s - 0.001).into());
    super::claim::claim_reclaim_expired_lease(&mut props, work_item_id, &status, now_s)?;
    props.insert("updated_at".into(), now_s.into());
    write_work_item_props(nodes, transitions, graph, work_item_id, &mut props, crypto)?;
    answer(WorkItemTransition {
        outcome: WorkItemRecoverOutcome::Recovered,
        work_item_id: Some(work_item_id.to_string()),
        lease_epoch: Some(property_u64(&props, "lease_epoch")),
        fencing_token: Some(property_u64(&props, "fencing_token")),
        changed_work_item_ids: vec![work_item_id.to_string()],
    })
}

fn holds(
    props: &serde_json::Map<String, serde_json::Value>,
    tenant: &str,
    needs: Needs,
    caller: Option<&str>,
) -> bool {
    if property_string(props, medulla_types::tenant_identity::NODE_TENANT_PROPERTY) != tenant
        || (needs == Needs::Lease && !super::machine::holds_lease_row(props))
    {
        return true;
    }
    let holder = props.get(LEASE_HOLDER).and_then(serde_json::Value::as_str);
    holder == caller || (needs == Needs::LastLease && !props.contains_key(LEASE_HOLDER))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(status: &str, holder: Option<&str>) -> serde_json::Map<String, serde_json::Value> {
        let mut props = serde_json::Map::new();
        props.insert("status".into(), status.into());
        props.insert(
            medulla_types::tenant_identity::NODE_TENANT_PROPERTY.into(),
            "acme".into(),
        );
        record_holder(&mut props, holder, false);
        props
    }

    // spec: MEDULLA-IDENTITY-R760.41
    #[test]
    fn a_lease_serves_who_claimed_it_only() {
        let held = row("leased", Some("ada"));
        assert!(holds(&held, "acme", Needs::Lease, Some("ada")));
        assert!(!holds(&held, "acme", Needs::Lease, Some("bea")));
        assert!(!holds(&held, "acme", Needs::Lease, None));
        // A lease that nobody is known to hold serves no caller.
        assert!(!holds(
            &row("leased", None),
            "acme",
            Needs::Lease,
            Some("ada")
        ));
        // The act itself answers for a row of another tenant and for one without a lease.
        assert!(holds(&held, "other", Needs::Lease, Some("bea")));
        let ended = row("ready", Some("ada"));
        assert!(holds(&ended, "acme", Needs::Lease, Some("bea")));
        assert!(!holds(&ended, "acme", Needs::LastLease, Some("bea")));
        assert!(holds(&ended, "acme", Needs::LastLease, Some("ada")));
    }
}
