//! Delegation records for background work (MEDULLA-IDENTITY-R701): one record
//! per WorkItem naming the tenant, the principal the work runs for, the tool
//! scope it may use, and when the grant expires or was revoked. A second kind,
//! an agent run, names the run and the set of operations it may perform for
//! the principal (MEDULLA-IDENTITY-R742).

use std::collections::BTreeSet;

use medulla_types_contract::transition_refused::{
    transition, Edge, MachineDef, MachineEvent, MachineState, TransitionRefused,
};
use serde::{Deserialize, Serialize};

/// Most operations one agent-run delegation may name: every operation that a run can hold, with
/// room for later ones.
pub const MAX_DELEGATION_OPERATIONS: usize = 512;

/// What a delegation record authorizes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum DelegationKind {
    /// One tool scope for one WorkItem; the record id is the WorkItem id.
    #[default]
    ToolTask,
    /// An agent run on behalf of the principal, scoped to a set of operations; the record id is
    /// the delegation id a WorkItem names in its `delegation_id` metadata.
    AgentRun,
}

impl DelegationKind {
    fn is_tool_task(&self) -> bool {
        matches!(self, Self::ToolTask)
    }
}

/// The stored delegation of one WorkItem or agent run. Times are engine milliseconds.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct DelegationRecord {
    pub tenant: String,
    pub principal: String,
    /// The tool scope of a `tool_task`; empty for an `agent_run`.
    pub tool: String,
    pub expires_at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revoked_at: Option<u64>,
    #[serde(default, skip_serializing_if = "DelegationKind::is_tool_task")]
    pub kind: DelegationKind,
    /// The run an `agent_run` delegation is for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run_id: Option<String>,
    /// The agent whose run an `agent_run` delegation is for (MEDULLA-DECISION-ENGINE-R651.14).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    /// The operations (scopes) an `agent_run` may perform for the principal.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub operations: BTreeSet<String>,
    /// When the engine recorded it. The engine writes this and the fields below; a request that
    /// states one of them is refused.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recorded_at: Option<u64>,
    /// The end it was recorded with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_expires_at: Option<u64>,
    /// The WorkItem of the run whose end was moved: the delegation ends with it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run_item: Option<DelegationRunItem>,
}

impl DelegationRecord {
    /// The longest a request may ask for beyond an approval: the lifetime it was recorded with.
    pub fn first_lifetime_ms(&self) -> u64 {
        let first = self.first_expires_at.unwrap_or_default();
        first.saturating_sub(self.recorded_at.unwrap_or_default())
    }
}

/// Where the WorkItem of a run is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct DelegationRunItem {
    pub graph: String,
    pub work_item_id: String,
}

/// Most approvals one request may name.
pub const MAX_EXTENSION_APPROVALS: usize = 64;

/// Move the end of the agent-run delegation the request acts under (MEDULLA-IDENTITY-R742.5).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct DelegationExtend {
    pub tenant: String,
    pub delegation_id: String,
    /// The WorkItem of the run. Its metadata names the delegation.
    pub work_item_id: String,
    /// Open approvals of this run. Without one the request can only shorten.
    #[serde(default)]
    pub approval_ids: BTreeSet<String>,
    /// The time the run needs after the last of the approvals, or from now without one.
    pub remaining_work_ms: u64,
}

/// What the request boundary read for a [`DelegationExtend`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct DelegationExtensionFacts {
    /// The delegation the verified request acts under.
    pub acting_under: String,
    pub run_item: DelegationRunItem,
    /// The latest end of the named approvals.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approvals_end_ms: Option<u64>,
    /// The longest a delegation may last from its first recording.
    pub longest_ms: u64,
}

/// Write one WorkItem's delegation record (`identity:admin`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct DelegationRecordWrite {
    pub work_item_id: String,
    pub record: DelegationRecord,
}

/// Where a delegation stands at the engine's clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum DelegationStanding {
    Active,
    Expired,
    Revoked,
}

impl MachineState for DelegationStanding {
    fn stored(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Expired => "expired",
            Self::Revoked => "revoked",
        }
    }
}

/// The closed event set of `DelegationMachine`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DelegationEvent {
    /// The delegation itself moves its end, later or earlier.
    MoveEnd,
    /// The clock of the engine reaches the end.
    Expire,
    /// It is withdrawn, its run ends, or its person signs out everywhere or is disabled.
    Revoke,
}

impl MachineEvent for DelegationEvent {
    fn name(self) -> &'static str {
        match self {
            Self::MoveEnd => "MoveEnd",
            Self::Expire => "Expire",
            Self::Revoke => "Revoke",
        }
    }
}

/// `DelegationMachine`: the closed edge table. An ended delegation is never active again.
pub static DELEGATION_MACHINE: MachineDef<DelegationStanding, DelegationEvent, &'static str> =
    MachineDef {
        name: "DelegationMachine",
        states: &[
            DelegationStanding::Active,
            DelegationStanding::Expired,
            DelegationStanding::Revoked,
        ],
        initial: DelegationStanding::Active,
        terminals: &[DelegationStanding::Revoked],
        events: &[
            DelegationEvent::MoveEnd,
            DelegationEvent::Expire,
            DelegationEvent::Revoke,
        ],
        guards: &[],
        edges: &[
            Edge {
                id: "L01",
                from: DelegationStanding::Active,
                event: DelegationEvent::MoveEnd,
                guard: None,
                to: DelegationStanding::Active,
            },
            Edge {
                id: "L02",
                from: DelegationStanding::Active,
                event: DelegationEvent::Expire,
                guard: None,
                to: DelegationStanding::Expired,
            },
            Edge {
                id: "L03",
                from: DelegationStanding::Active,
                event: DelegationEvent::Revoke,
                guard: None,
                to: DelegationStanding::Revoked,
            },
            Edge {
                id: "L04",
                from: DelegationStanding::Expired,
                event: DelegationEvent::Revoke,
                guard: None,
                to: DelegationStanding::Revoked,
            },
        ],
    };

impl DelegationStanding {
    /// The one transition function of `DelegationMachine`.
    pub fn apply(self, event: DelegationEvent) -> Result<Self, TransitionRefused> {
        transition(&DELEGATION_MACHINE, self, event, |_| true).map(|edge| edge.to)
    }
}

/// The served read of a delegation record: its current state, and whether the
/// principal is active and holds the tool scope right now (for an agent run: every
/// operation of the set).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct DelegationState {
    pub record: DelegationRecord,
    pub standing: DelegationStanding,
    pub principal_active: bool,
    pub holds_tool_scope: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: MEDULLA-IDENTITY-R742.5
    #[test]
    fn only_an_active_delegation_moves_its_end() {
        for state in DELEGATION_MACHINE.states {
            for event in DELEGATION_MACHINE.events {
                let edge = DELEGATION_MACHINE
                    .edges
                    .iter()
                    .find(|edge| edge.from == *state && edge.event == *event);
                match edge {
                    Some(edge) => assert_eq!(state.apply(*event), Ok(edge.to), "{}", edge.id),
                    None => {
                        let refused = state.apply(*event).unwrap_err();
                        assert_eq!(refused.code().as_str(), "TRANSITION_REFUSED");
                    }
                }
            }
        }
        let moved = |state: DelegationStanding| state.apply(DelegationEvent::MoveEnd).is_ok();
        assert!(moved(DelegationStanding::Active));
        assert!(!moved(DelegationStanding::Expired) && !moved(DelegationStanding::Revoked));
    }
}
