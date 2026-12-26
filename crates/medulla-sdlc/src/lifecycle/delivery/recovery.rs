//! Restart recovery never repeats an outside effect blindly (MEDULLA-SDLC-R019.13).
//!
//! A running assignment whose lane lease expired ends with reason `host_restarted`. The engine
//! opens a new pending assignment that carries a recovery note: the outside effects the old
//! assignment recorded with their receipt state (an effect without a receipt is `uncertain`
//! and must be reconciled before a retry), and the inputs the old assignment had not read,
//! which move to the new assignment once.

use std::collections::BTreeSet;

use medulla_source_types::delivery::{
    AssignmentEvent, AssignmentState, Delivery, DeliveryAssignment, ReceiptState, RecoveredEffect,
    RecoveryNote, DELIVERY_SCHEMA_VERSION,
};
use medulla_source_types::lifecycle::sha256_hex;

/// The reason a restart gives for ending an assignment.
pub const HOST_RESTARTED: &str = "host_restarted";

/// One outside effect an assignment recorded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecordedEffect {
    /// The assignment that recorded the effect.
    pub assignment_id: String,
    /// What the effect did outside.
    pub description: String,
    /// The receipt of the effect, when the outside system gave one.
    pub receipt: Option<String>,
}

/// One lane lease as the lane store reports it (MEDULLA-SDLC-R019.13): the hold's work item id,
/// its expiry and whether the hold is still active.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LaneLease {
    /// The id of the work item the lane hold is for.
    pub work_item_id: String,
    /// When the hold expires, in milliseconds since the Unix epoch.
    pub expires_at_ms: i64,
    /// Whether the hold is still active.
    pub active: bool,
}

/// The lane work item that runs `assignment` of `delivery`: the delivery id and the
/// assignment's run trace id. This is how a lane lease maps back to its assignment.
pub fn lane_work_item_id(delivery: &Delivery, assignment: &DeliveryAssignment) -> String {
    format!("{}/{}", delivery.id, assignment.run_trace_id)
}

/// The ids of the running assignments whose lane lease has lapsed at `now_ms`: the lease is
/// found by the delivery id and run trace in its work item id, and it lapsed when its hold is
/// no longer active or its expiry passed. An assignment with no lane lease is not named: the
/// lane store holds no lease for it, so there is nothing to lapse.
pub fn expired_by_lane_leases(
    deliveries: &[Delivery],
    leases: &[LaneLease],
    now_ms: i64,
) -> BTreeSet<String> {
    deliveries
        .iter()
        .flat_map(|delivery| {
            delivery
                .assignments
                .iter()
                .filter(|assignment| assignment.state == AssignmentState::Running)
                .filter(move |assignment| {
                    let work_item = lane_work_item_id(delivery, assignment);
                    leases.iter().any(|lease| {
                        lease.work_item_id == work_item
                            && (!lease.active || lease.expires_at_ms < now_ms)
                    })
                })
                .map(|assignment| assignment.id.clone())
        })
        .collect()
}

/// Recover the assignments of `delivery` whose lease is in `expired`. `mint_run_trace` maps
/// the id of an ended assignment to the run trace id arbora minted for its replacement.
/// A second call finds the replacement already there and changes nothing.
pub fn recover_assignments(
    delivery: &Delivery,
    expired: &BTreeSet<String>,
    effects: &[RecordedEffect],
    mint_run_trace: &dyn Fn(&str) -> String,
    now_ms: i64,
) -> Delivery {
    let mut next = delivery.clone();
    let replaced: BTreeSet<String> = delivery
        .assignments
        .iter()
        .filter_map(|a| a.recovery.as_ref().map(|note| note.replaces.clone()))
        .collect();
    let mut opened: Vec<DeliveryAssignment> = Vec::new();
    for assignment in &mut next.assignments {
        let assignment: &mut DeliveryAssignment = assignment;
        if assignment.state != AssignmentState::Running
            || !expired.contains(&assignment.id)
            || replaced.contains(&assignment.id)
        {
            continue;
        }
        let Ok(ended) = assignment.state.apply(AssignmentEvent::End) else {
            continue;
        };
        assignment.state = ended;
        assignment.ended_at = Some(now_ms);
        assignment.ended_reason = Some(HOST_RESTARTED.to_owned());
        let read_up_to = assignment.report.as_ref().map_or(0, |report| report.seq);
        let note = RecoveryNote {
            replaces: assignment.id.clone(),
            effects: effects
                .iter()
                .filter(|effect| effect.assignment_id == assignment.id)
                .map(|effect| RecoveredEffect {
                    description: effect.description.clone(),
                    receipt: if effect.receipt.is_some() {
                        ReceiptState::Confirmed
                    } else {
                        ReceiptState::Uncertain
                    },
                })
                .collect(),
            moved_inputs: delivery
                .inputs
                .iter()
                .filter(|input| input.seq > read_up_to)
                .map(|input| input.seq)
                .collect(),
        };
        let run_trace_id = mint_run_trace(&assignment.id);
        opened.push(DeliveryAssignment {
            schema_version: DELIVERY_SCHEMA_VERSION,
            id: format!(
                "assignment:{}",
                &sha256_hex(format!("{}\n{run_trace_id}", delivery.id).as_bytes())[..32]
            ),
            run_trace_id,
            state: AssignmentState::Pending,
            report: None,
            started_at: None,
            ended_at: None,
            ended_reason: None,
            recovery: Some(note),
        });
    }
    next.assignments.extend(opened);
    next
}
