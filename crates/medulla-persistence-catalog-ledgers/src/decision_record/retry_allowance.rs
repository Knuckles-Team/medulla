//! The durable retry allowance of a denied decision
//! (MEDULLA-DECISION-ENGINE-R113.3.1.1, the storage half of R113.3.2).
//!
//! The allowance's state machine and row live in
//! [`medulla_connector_pack_records::decision_retry_allowance`]; this module issues, takes and reads it.
//! Every write goes through the admitted pack write of the Agent Library
//! (replay identity, staged ledger batch, owner rows in one durable commit).

use medulla_agent_types::agent_library::AgentLibraryMutationContext;
use medulla_mutation_types::mutation_scope::DurabilityDomain;
use medulla_mutation_types::mutation_scope::MutationSurface;
use medulla_protocol_types::mutation_batch::MutationOperation;
use medulla_protocol_types::protocol::Method;
use redb::ReadableTable;

use medulla_connector_pack_records::decision_retry_allowance::{
    decode_row, denial_allowance_transition, DenialAllowanceReceipt, DenialAllowanceRequest,
    DenialAllowanceRow, DenialAllowanceState, RetryAllowanceError,
};
use medulla_persistence_records::agent_library::AgentLibraryStore;
use medulla_persistence_records::connector_pack_rows::admitted::{
    PackOwnerWrite, PackWriteEffects, PackWriteIdentity,
};

const RESULT_SCHEMA: &str = "decision-retry-allowance-result.v1";

fn write_event(
    write: &PackOwnerWrite<'_>,
    tenant_id: &str,
    denied_decision_id: &str,
    event: DenialAllowanceRequest,
) -> Result<DenialAllowanceReceipt, String> {
    let key = (tenant_id, denied_decision_id);
    let current = {
        let table = write.open_table(medulla_storage::DECISION_RETRY_ALLOWANCES)?;
        let row = table
            .get(key)
            .map_err(|error| error.to_string())?
            .map(|row| decode_row(row.value()))
            .transpose()?;
        row.map(|row| row.state)
    };
    let next = denial_allowance_transition(current, event).map_err(|error| error.refusal())?;
    if current != Some(next) {
        let bytes = serde_json::to_vec(&DenialAllowanceRow { state: next })
            .map_err(|error| error.to_string())?;
        write
            .open_table(medulla_storage::DECISION_RETRY_ALLOWANCES)?
            .insert(key, bytes.as_slice())
            .map_err(|error| error.to_string())?;
    }
    Ok(DenialAllowanceReceipt {
        tenant_id: tenant_id.to_string(),
        denied_decision_id: denied_decision_id.to_string(),
        state: next,
    })
}

/// Issue, take and read the retry allowance of a denied decision, over the Agent Library store.
pub trait DenialAllowanceExt {
    /// Issue the one further decision a denial grants. Writes `Issued` once and
    /// is idempotent for the same key; refuses `Exhausted` when the allowance
    /// was already consumed, because a tombstone is never reset.
    fn issue_denial_allowance(
        &self,
        context: &AgentLibraryMutationContext,
        denied_decision_id: &str,
    ) -> Result<DenialAllowanceReceipt, RetryAllowanceError>;

    /// Use the allowance: `Issued` becomes `Consumed` in one write. A second
    /// take refuses `Exhausted`; a key that was never issued, and any other
    /// tenant's key, refuse `NotIssued`.
    fn take_denial_allowance(
        &self,
        context: &AgentLibraryMutationContext,
        denied_decision_id: &str,
    ) -> Result<(), RetryAllowanceError>;

    /// `DecisionCommit`'s consumption of the one retry a capacity denial allowed
    /// (MEDULLA-DECISION-ENGINE-R113.3.2): wraps [`Self::take_denial_allowance`]. The first
    /// call moves the row to the retained `Consumed` tombstone; every later call, across
    /// restarts, is `Exhausted` (`RETRY_ALLOWANCE_EXHAUSTED`); a key the tenant was never
    /// granted, including another tenant's, is `NotIssued`.
    fn consume_denial_allowance(
        &self,
        context: &AgentLibraryMutationContext,
        denied_decision_id: &str,
    ) -> Result<(), RetryAllowanceError>;

    /// The current state of one allowance, if any was issued.
    fn denial_allowance_state(
        &self,
        tenant_id: &str,
        denied_decision_id: &str,
    ) -> Result<Option<DenialAllowanceState>, RetryAllowanceError>;
}

impl DenialAllowanceExt for AgentLibraryStore {
    fn issue_denial_allowance(
        &self,
        context: &AgentLibraryMutationContext,
        denied_decision_id: &str,
    ) -> Result<DenialAllowanceReceipt, RetryAllowanceError> {
        commit_allowance_event(
            self,
            context,
            denied_decision_id,
            DenialAllowanceRequest::Issue,
        )
    }

    fn take_denial_allowance(
        &self,
        context: &AgentLibraryMutationContext,
        denied_decision_id: &str,
    ) -> Result<(), RetryAllowanceError> {
        commit_allowance_event(
            self,
            context,
            denied_decision_id,
            DenialAllowanceRequest::Take,
        )
        .map(drop)
    }

    fn consume_denial_allowance(
        &self,
        context: &AgentLibraryMutationContext,
        denied_decision_id: &str,
    ) -> Result<(), RetryAllowanceError> {
        self.take_denial_allowance(context, denied_decision_id)
    }

    fn denial_allowance_state(
        &self,
        tenant_id: &str,
        denied_decision_id: &str,
    ) -> Result<Option<DenialAllowanceState>, RetryAllowanceError> {
        let read = self.read().map_err(RetryAllowanceError::Storage)?;
        let table = read
            .open_owner_table(medulla_storage::DECISION_RETRY_ALLOWANCES)
            .map_err(RetryAllowanceError::Storage)?;
        let row = table
            .get((tenant_id, denied_decision_id))
            .map_err(|error| RetryAllowanceError::Storage(error.to_string()))?
            .map(|row| decode_row(row.value()))
            .transpose()
            .map_err(RetryAllowanceError::Storage)?;
        Ok(row.map(|row| row.state))
    }
}

fn commit_allowance_event(
    store: &AgentLibraryStore,
    context: &AgentLibraryMutationContext,
    denied_decision_id: &str,
    event: DenialAllowanceRequest,
) -> Result<DenialAllowanceReceipt, RetryAllowanceError> {
    medulla_agent_types::agent_library::validate_key(&context.tenant_id, denied_decision_id)
        .map_err(RetryAllowanceError::Storage)?;
    let (purpose, kind, event_type) = match event {
        DenialAllowanceRequest::Issue => (
            "decision-retry-allowance:issue",
            "decision-retry-allowance-issue",
            "decision_retry_allowance_issue",
        ),
        DenialAllowanceRequest::Take => (
            "decision-retry-allowance:take",
            "decision-retry-allowance-take",
            "decision_retry_allowance_take",
        ),
    };
    let identity = PackWriteIdentity {
        purpose,
        kind,
        slug: kind,
        subject: denied_decision_id,
        revision: 0,
        discriminator: None,
        result_schema: RESULT_SCHEMA,
        noun: "decision retry allowance",
    };
    let effects = PackWriteEffects {
        operations: vec![MutationOperation {
            ordinal: 0,
            surface: MutationSurface::Lifecycle,
            domain: DurabilityDomain::ControlPlane,
            method: Method::ApplyMutation {
                event_type: event_type.into(),
                query: denied_decision_id.to_string(),
                idempotency_key: None,
            },
        }],
        outbox: Vec::new(),
    };
    let tenant = context.tenant_id.clone();
    store
        .commit_pack_write(context, identity, effects, |write, _staged| {
            write_event(write, &tenant, denied_decision_id, event)
        })
        .map_err(RetryAllowanceError::classify)
}
