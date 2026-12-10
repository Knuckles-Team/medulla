//! The retry allowance of a denied decision: its state machine and its stored row
//! (MEDULLA-DECISION-ENGINE-R113.3.1.1, the storage half of R113.3.2).
//!
//! A denied acquisition grants exactly one further decision. The allowance is
//! one row in the Agent Library owner table `decision_retry_allowance`, keyed
//! `(tenant, denied_decision_id)`, and its lifecycle is an explicit state
//! machine: the closed states [`DenialAllowanceState`], the closed events
//! [`DenialAllowanceEvent`], and ONE transition function,
//! [`denial_allowance_transition`], which is the only code that computes the
//! next state. The state is persisted as one field. `Consumed` is the
//! tombstone: it is retained forever and no event leaves it, so a restart or a
//! reopen never restores the allowance.
//!
//! The Agent Library admission participant issues the allowance inside its own owner
//! transaction through [`issue_in_table`]; the decision record's admitted writes issue
//! and take it through the same transition function.

use medulla_agent_graph_types::agent_topology::capacity_commit::RetryAllowance;
use medulla_types_contract::transition_refused::{
    transition, Edge, MachineDef, MachineEvent, MachineState, TransitionRefused,
};
use redb::ReadableTable;
use serde::{Deserialize, Serialize};

const EXHAUSTED_CODE: &str = "RETRY_ALLOWANCE_EXHAUSTED";
const NOT_ISSUED_CODE: &str = "RETRY_ALLOWANCE_NOT_ISSUED";

/// The states of one denial allowance. `Issued` holds one decision;
/// `Consumed` holds none and is terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DenialAllowanceState {
    /// One further decision is granted and unspent.
    Issued,
    /// The allowance is spent: the tombstone is kept forever and no event leaves it.
    Consumed,
}

/// The one event of the allowance machine: the follow-up commit that names the
/// denied decision uses the allowance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DenialAllowanceEvent {
    /// The follow-up commit that names the denied decision takes the allowance.
    Take,
}

impl MachineState for DenialAllowanceState {
    fn stored(self) -> &'static str {
        match self {
            Self::Issued => "issued",
            Self::Consumed => "consumed",
        }
    }
}

impl MachineEvent for DenialAllowanceEvent {
    fn name(self) -> &'static str {
        match self {
            Self::Take => "Take",
        }
    }
}

/// `DenialAllowanceMachine`: `Issued` is the initial state a denial creates,
/// `Consumed` is terminal. The one edge is `Issued --Take--> Consumed`; every
/// other pair is refused with the typed `TRANSITION_REFUSED`.
pub static DENIAL_ALLOWANCE_MACHINE: MachineDef<
    DenialAllowanceState,
    DenialAllowanceEvent,
    &'static str,
> = MachineDef {
    name: "DenialAllowanceMachine",
    states: &[DenialAllowanceState::Issued, DenialAllowanceState::Consumed],
    initial: DenialAllowanceState::Issued,
    terminals: &[DenialAllowanceState::Consumed],
    events: &[DenialAllowanceEvent::Take],
    guards: &[],
    edges: &[Edge {
        id: "A01",
        from: DenialAllowanceState::Issued,
        event: DenialAllowanceEvent::Take,
        guard: None,
        to: DenialAllowanceState::Consumed,
    }],
};

impl DenialAllowanceState {
    /// The one function that produces a new allowance state from an event.
    pub fn apply(self, event: DenialAllowanceEvent) -> Result<Self, TransitionRefused> {
        transition(&DENIAL_ALLOWANCE_MACHINE, self, event, |_| false).map(|edge| edge.to)
    }
}

/// What a caller asks of one allowance row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DenialAllowanceRequest {
    /// A denial grants the one further decision (creates the initial state).
    Issue,
    /// A follow-up commit uses it (fires `Take`).
    Take,
}

/// Why an allowance event was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RetryAllowanceError {
    /// The allowance was already consumed. No event restores it.
    Exhausted,
    /// No allowance was issued under this tenant and denied decision.
    NotIssued,
    /// The store refused or failed; the text names the cause.
    Storage(String),
}

impl RetryAllowanceError {
    /// The stable code of a typed refusal.
    pub fn code(&self) -> Option<&'static str> {
        match self {
            Self::Exhausted => Some(EXHAUSTED_CODE),
            Self::NotIssued => Some(NOT_ISSUED_CODE),
            Self::Storage(_) => None,
        }
    }

    /// The refusal text of the error, led by its stable code when it has one.
    pub fn refusal(&self) -> String {
        match self {
            Self::Exhausted => format!("{EXHAUSTED_CODE}: the denial allowance was already used"),
            Self::NotIssued => {
                format!("{NOT_ISSUED_CODE}: no allowance was issued for this denied decision")
            }
            Self::Storage(text) => text.clone(),
        }
    }

    /// Recover the typed refusal from the text a write carried out.
    pub fn classify(text: String) -> Self {
        if text.starts_with(EXHAUSTED_CODE) {
            Self::Exhausted
        } else if text.starts_with(NOT_ISSUED_CODE) {
            Self::NotIssued
        } else {
            Self::Storage(text)
        }
    }
}

impl std::fmt::Display for RetryAllowanceError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.refusal())
    }
}

/// Resolve one request against the stored state: the single place that turns a
/// request into the next state. `current` is `None` before the first `Issue`.
///
/// Legal: `(none, Issue) -> Issued`, `(Issued, Issue) -> Issued` (idempotent),
/// `(Issued, Take) -> Consumed` through [`DenialAllowanceState::apply`].
/// Illegal: `(none, Take)` is `NotIssued`; `(Consumed, Issue)` and
/// `(Consumed, Take)` are `Exhausted`, because no event leaves the tombstone.
pub fn denial_allowance_transition(
    current: Option<DenialAllowanceState>,
    request: DenialAllowanceRequest,
) -> Result<DenialAllowanceState, RetryAllowanceError> {
    match (current, request) {
        (None | Some(DenialAllowanceState::Issued), DenialAllowanceRequest::Issue) => {
            Ok(DenialAllowanceState::Issued)
        }
        (None, DenialAllowanceRequest::Take) => Err(RetryAllowanceError::NotIssued),
        (Some(DenialAllowanceState::Consumed), DenialAllowanceRequest::Issue) => {
            Err(RetryAllowanceError::Exhausted)
        }
        (Some(state), DenialAllowanceRequest::Take) => {
            let next = state
                .apply(DenialAllowanceEvent::Take)
                .map_err(|_| RetryAllowanceError::Exhausted)?;
            // The checked model transition is the consumer of the one
            // remaining decision; it agrees with the machine edge.
            let mut model = RetryAllowance {
                further_decisions: 1,
            };
            match model.consume() {
                Ok(()) => Ok(next),
                Err(_) => Err(RetryAllowanceError::Exhausted),
            }
        }
    }
}

/// The persisted row: the state is the only field.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DenialAllowanceRow {
    /// The allowance's current state.
    pub state: DenialAllowanceState,
}

/// The typed result an allowance write records in the ledger.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DenialAllowanceReceipt {
    /// The tenant the allowance belongs to.
    pub tenant_id: String,
    /// The denied decision the allowance was granted for.
    pub denied_decision_id: String,
    /// The allowance's state after the write.
    pub state: DenialAllowanceState,
}

/// Decode one stored allowance row.
pub fn decode_row(bytes: &[u8]) -> Result<DenialAllowanceRow, String> {
    serde_json::from_slice(bytes)
        .map_err(|error| format!("stored retry allowance does not decode: {error}"))
}

/// Issue the allowance of `denied_decision_id` inside an owner transaction that already holds
/// the allowance table (MEDULLA-DECISION-ENGINE-R113.3.2). The Agent Library reservation of the
/// denied commit calls this when the coordinator's ABORT resolves it, so the allowance row is
/// written in the same owner transaction that applies the abort. Issuing is idempotent, and a
/// consumed allowance stays the tombstone: a repeated denial grants nothing.
pub fn issue_in_table(
    rows: &mut redb::Table<'_, (&'static str, &'static str), &'static [u8]>,
    tenant_id: &str,
    denied_decision_id: &str,
) -> Result<(), String> {
    let key = (tenant_id, denied_decision_id);
    let current = rows
        .get(key)
        .map_err(|error| error.to_string())?
        .map(|row| decode_row(row.value()))
        .transpose()?
        .map(|row| row.state);
    match denial_allowance_transition(current, DenialAllowanceRequest::Issue) {
        Ok(next) if current != Some(next) => {
            let bytes = serde_json::to_vec(&DenialAllowanceRow { state: next })
                .map_err(|error| error.to_string())?;
            rows.insert(key, bytes.as_slice())
                .map_err(|error| error.to_string())?;
            Ok(())
        }
        Ok(_) | Err(RetryAllowanceError::Exhausted) => Ok(()),
        Err(other) => Err(other.to_string()),
    }
}
