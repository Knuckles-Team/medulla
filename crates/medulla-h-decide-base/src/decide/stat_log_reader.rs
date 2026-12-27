//! The decision-log reader and its visibility rule, split out so the executor and the learning jobs read the log without the serving path.

use super::stat_executor::ExecutionContext;
use super::stat_retention::Retention;
use super::stat_support::refusal;
use super::SharedState;
use medulla_decision_statistical_types::decision::statistical::errors::StatisticalErrorCode;
use medulla_isolation::isolation::PackSight;
use medulla_persistence_records::agent_library::AgentLibraryStore;
use medulla_persistence_records::connector_pack_rows::{component_is_shown, pack_is_shown};
use medulla_persistence_records::decision_jobs::decode_artifact;
use medulla_persistence_records::decision_jobs::encode_artifact;
use medulla_persistence_records::decision_jobs::record_key;
use medulla_persistence_records::decision_log_index::LogFamily;
use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;
use {
    medulla_decision_run_types::decision::statistical::log::DecisionLogEntry,
    medulla_decision_run_types::decision::statistical::log::RecordVisibility,
};

/// Who is reading or writing the log.
pub struct LogReader {
    pub tenant_id: String,
    pub principal: String,
    /// The verified request context's role names: a role-named evaluator's
    /// grant admits a holder (EH-395). Empty where no evaluation is served.
    pub roles: Vec<String>,
    /// How compacted inputs are restored when a read needs them.
    pub retention: Retention,
    /// What it may read of the connector packs of its tenant.
    pub packs: PackSight,
}

impl LogReader {
    /// A reader that needs no compacted inputs and no pack (aggregates, visibility).
    pub fn of(verified: &VerifiedRequestContext) -> Self {
        Self {
            tenant_id: verified.tenant().to_string(),
            principal: verified.principal_persistence_id(),
            roles: verified.roles().to_vec(),
            retention: Retention::none(),
            packs: PackSight::nothing(),
        }
    }

    /// A reader of the rows `principal` keeps under its own key; it holds no role and no pack.
    pub fn of_principal(tenant_id: &str, principal: &str) -> Self {
        Self {
            tenant_id: tenant_id.to_string(),
            principal: principal.to_string(),
            roles: Vec::new(),
            retention: Retention::none(),
            packs: PackSight::nothing(),
        }
    }

    /// A reader that restores compacted inputs from the served Blob CAS.
    pub async fn served(state: &SharedState, verified: &VerifiedRequestContext) -> Self {
        let (retention, packs) = {
            let state = state.read().await;
            let packs = state.isolation.pack_sight(verified.agent_id());
            (Retention::of(&state, verified), packs)
        };
        Self {
            retention,
            packs,
            ..Self::of(verified)
        }
    }

    /// Whether the connector is shown to this reader: no rule denies it the graph of its pack.
    pub fn shows_connector(&self, connector: &str) -> bool {
        pack_is_shown(|graph| self.packs.reads(graph), &self.tenant_id, connector)
    }

    /// Whether the component `component_id` is shown: that of a pack with the pack.
    pub fn shows_component(&self, component_id: &str) -> bool {
        component_is_shown(
            |graph| self.packs.reads(graph),
            &self.tenant_id,
            component_id,
        )
    }

    pub(super) fn sees(&self, entry: &DecisionLogEntry) -> bool {
        match &entry.visibility {
            RecordVisibility::Tenant => true,
            RecordVisibility::Principal { principal } => *principal == self.principal,
        }
    }
}

/// The records of the log the reader may see, in record id order, read as they are walked:
/// however many the log holds, one page of them is in memory (MEDULLA-DECISION-ENGINE-R066.5).
pub fn visible_entries<'a>(
    store: &'a AgentLibraryStore,
    reader: &'a LogReader,
) -> impl Iterator<Item = Result<DecisionLogEntry, String>> + 'a {
    store
        .decision_rows(&reader.tenant_id, "record:")
        .map(|row| decode_artifact::<DecisionLogEntry>(&row?.1, "decision log entry"))
        .filter(|entry| !matches!(entry, Ok(e) if !reader.sees(e)))
}

/// The records `family` leads to that are not younger than `newest`, newest first. Each is
/// loaded and judged for the reader: one it may not see is passed over and takes no place.
/// The id beside a record names the outcome that led to it.
pub fn newest_entries<'a>(
    store: &'a AgentLibraryStore,
    reader: &'a LogReader,
    family: LogFamily<'_>,
    newest: u64,
) -> impl Iterator<Item = Result<(DecisionLogEntry, Option<String>), String>> + 'a {
    store
        .log_refs(&reader.tenant_id, family, newest)
        .filter_map(move |led| {
            let led = match led {
                Ok(led) => led,
                Err(error) => return Some(Err(error)),
            };
            visible_entry(store, reader, &led.record_id)
                .map(|entry| entry.map(|entry| (entry, led.evaluation_id)))
                .transpose()
        })
}

/// All of `rows` at once, for a reader that needs them together: a relation of a SQL query, a
/// fit, a reputation. More than `decision_log.rows_in_memory` is refused by name.
pub fn held_in_memory<T>(rows: impl Iterator<Item = Result<T, String>>) -> Result<Vec<T>, String> {
    let most = medulla_server_api_knob_config::knob_config::knobs().decision_log_rows_in_memory;
    let mut out = Vec::new();
    for row in rows {
        if out.len() as u64 == most {
            return Err(format!(
                "DECISION_LOG_TOO_LARGE: more than {most} rows are needed at once; the bound is \
                 the setting decision_log.rows_in_memory"
            ));
        }
        out.push(row?);
    }
    Ok(out)
}

/// One earlier decision that shares the current decision's context.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchedTrajectory {
    pub record_id: String,
    /// The option that record executed.
    pub option_id: String,
}

pub fn visible_entry(
    store: &AgentLibraryStore,
    reader: &LogReader,
    record_id: &str,
) -> Result<Option<DecisionLogEntry>, String> {
    let Some(bytes) = store.decision_artifact(&reader.tenant_id, &record_key(record_id))? else {
        return Ok(None);
    };
    let entry: DecisionLogEntry = decode_artifact(&bytes, "decision log entry")?;
    Ok(reader.sees(&entry).then_some(entry))
}

/// Store `fresh` under `key` exactly once. A re-send with the same content
/// from the same producer answers the stored row (idempotent replay);
/// anything else under that key is a conflict, never an overwrite.
pub fn store_once<T: serde::Serialize + serde::de::DeserializeOwned>(
    ctx: &ExecutionContext,
    key: String,
    noun: &str,
    fresh: T,
    same: impl Fn(&T, &T) -> bool,
) -> Result<T, String> {
    if let Some(bytes) = ctx.store.decision_artifact(ctx.tenant_id, &key)? {
        let existing: T = decode_artifact(&bytes, noun)?;
        if same(&existing, &fresh) {
            return Ok(existing);
        }
        return Err(refusal(
            StatisticalErrorCode::IdempotencyConflict,
            format!("the {noun} id is recorded with other content"),
        ));
    }
    ctx.store
        .put_decision_artifacts(ctx.tenant_id, &[(key, encode_artifact(&fresh)?)])?;
    Ok(fresh)
}
