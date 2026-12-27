//! Decision record views (EH-066): read-only relations over the caller's VISIBLE
//! decision log, served through the SQL catalog every SQL surface reads (`Method::Sql`,
//! the KnowledgeStream SQL family, the Postgres wire) and through the UQL `DECISIONS`
//! source. No wire method of their own.
//!
//! * `decisions` — one row per visible record (question, candidate source, outcome and
//!   the chosen option, resolution kind, evidence class, policy digest, who committed it
//!   and when);
//! * `decision_evaluations` — the evaluations of those records;
//! * `decision_resolutions` — the abstention resolutions of those records;
//! * `reputation` — learned reputations over those records (EH-525, `stat_reputation`).
//!
//! Visibility is applied BEFORE a row exists — tenant-visible records plus the caller's
//! own principal-visible ones ([`visible_entries`]) — and evaluations and resolutions
//! are read only for visible records, so no statement can reach, count or join a row
//! the caller could not `DecisionLog.get`. The names are reserved in the SQL catalog
//! (no user table, view or `COPY` can take them), and the relations live only in the
//! caller's per-statement projection, so they are read-only by construction.

use medulla_decision_run_types::{
    decision::statistical::log::DecisionLogEntry, decision::statistical::log::StoredEvaluation,
    decision::statistical::log::StoredResolution,
};
use medulla_h_decide_base::decide::stat_retention::Retention;
use medulla_h_decide_base::decide::SharedState;
use medulla_h_decide_runlog_policy_activation::decide::stat_view_lo::Col;
#[cfg(feature = "redb")]
use medulla_persistence_records::agent_library::AgentLibraryStateExt;
use medulla_persistence_records::agent_library::AgentLibraryStore;
use medulla_persistence_records::decision_jobs::decode_artifact;
use medulla_server_api_knob_config::carrier::CarrierAuthority;
use medulla_server_auth::sql_catalog_acl::relations::ReadOnlyRelations;
use medulla_server_auth::sql_catalog_acl::relations::Relation;
use medulla_tables::{schema::Column, schema::ColumnType, schema::TableSchema};
use serde::Serialize;
use serde_json::{Map, Value};
use std::sync::Arc;
use {
    medulla_h_decide_base::decide::stat_log::evaluations_of,
    medulla_h_decide_base::decide::stat_log_reader::held_in_memory,
    medulla_h_decide_base::decide::stat_log_reader::visible_entries,
    medulla_h_decide_base::decide::stat_log_reader::LogReader,
};

pub(super) fn text(value: Option<String>) -> Value {
    value.map_or(Value::Null, Value::String)
}

pub(super) fn millis(value: u64) -> Value {
    Value::from(i64::try_from(value).unwrap_or(i64::MAX))
}

pub(super) fn producer(value: &str) -> Value {
    Value::from(value)
}

/// The wire name of a serde value: a unit enum's string, or `tag` of a tagged one.
pub(super) fn wire_name(value: &impl Serialize, tag: &str) -> Option<String> {
    match serde_json::to_value(value).ok()? {
        Value::String(name) => Some(name),
        Value::Object(map) => map.get(tag)?.as_str().map(str::to_string),
        _ => None,
    }
}

fn chosen(entry: &DecisionLogEntry) -> Option<String> {
    let outcome = serde_json::to_value(&entry.record.outcome).ok()?;
    outcome.get("option_id")?.as_str().map(str::to_string)
}

const DECISION_COLUMNS: &[Col<DecisionLogEntry>] = &[
    ("record_id", ColumnType::Text, |e| {
        Value::from(e.record.record_id.clone())
    }),
    ("question_id", ColumnType::Text, |e| {
        Value::from(e.record.question.question_id.clone())
    }),
    ("question_kind", ColumnType::Text, |e| {
        text(wire_name(&e.record.question.kind, ""))
    }),
    ("safety", ColumnType::Text, |e| {
        text(wire_name(&e.record.question.safety, ""))
    }),
    ("source", ColumnType::Text, |e| {
        text(wire_name(&e.record.candidate_source, "source"))
    }),
    ("outcome", ColumnType::Text, |e| {
        text(wire_name(&e.record.outcome, "outcome"))
    }),
    ("option_id", ColumnType::Text, |e| text(chosen(e))),
    ("resolution_kind", ColumnType::Text, |e| {
        text(wire_name(&e.record.resolution_kind, ""))
    }),
    ("evidence_class", ColumnType::Text, |e| {
        text(wire_name(&e.record.evidence_class, ""))
    }),
    ("policy_digest", ColumnType::Text, |e| {
        Value::from(e.record.inputs.policy_digest.clone())
    }),
    ("committed_by", ColumnType::Text, |e| {
        Value::from(e.committed_by.clone())
    }),
    ("created_at_ms", ColumnType::BigInt, |e| {
        millis(e.record.created_at_ms)
    }),
    ("committed_at_ms", ColumnType::BigInt, |e| {
        millis(e.committed_at_ms)
    }),
];

const EVALUATION_COLUMNS: &[Col<StoredEvaluation>] = &[
    ("record_id", ColumnType::Text, |r| {
        Value::from(r.evaluation.record_id.clone())
    }),
    ("evaluation_id", ColumnType::Text, |r| {
        Value::from(r.evaluation.evaluation_id.clone())
    }),
    ("class", ColumnType::Text, |r| {
        text(wire_name(&r.evaluation.class, ""))
    }),
    ("fidelity", ColumnType::Text, |r| {
        text(wire_name(&r.evaluation.fidelity, ""))
    }),
    ("producer", ColumnType::Text, |r| producer(&r.producer)),
    ("success", ColumnType::Bool, |r| {
        r.evaluation.success.map_or(Value::Null, Value::Bool)
    }),
    ("recorded_at_ms", ColumnType::BigInt, |r| {
        millis(r.recorded_at_ms)
    }),
];

const RESOLUTION_COLUMNS: &[Col<StoredResolution>] = &[
    ("record_id", ColumnType::Text, |r| {
        Value::from(r.resolution.record_id.clone())
    }),
    ("resolution_id", ColumnType::Text, |r| {
        Value::from(r.resolution.resolution_id.clone())
    }),
    ("option_id", ColumnType::Text, |r| {
        Value::from(r.resolution.option_id.clone())
    }),
    ("resolver", ColumnType::Text, |r| {
        text(wire_name(&r.resolution.resolver, "resolver"))
    }),
    ("class", ColumnType::Text, |r| text(wire_name(&r.class, ""))),
    ("producer", ColumnType::Text, |r| producer(&r.producer)),
    ("recorded_at_ms", ColumnType::BigInt, |r| {
        millis(r.recorded_at_ms)
    }),
];

fn schema_of<T>(name: &str, columns: &[Col<T>]) -> TableSchema {
    let columns = columns
        .iter()
        .map(|(column, ty, _)| Column::new(*column, *ty, true, false))
        .collect();
    TableSchema::new(name, columns)
}

pub(super) fn relation<T>(name: &str, columns: &[Col<T>], items: &[T]) -> Relation {
    let rows = items
        .iter()
        .map(|item| columns.iter().map(|(_, _, cell)| cell(item)).collect())
        .collect();
    (schema_of(name, columns), rows)
}

/// The rows of one read, or its one refusal.
fn each<T>(found: Result<Vec<T>, String>) -> Vec<Result<T, String>> {
    match found {
        Ok(rows) => rows.into_iter().map(Ok).collect(),
        Err(error) => vec![Err(error)],
    }
}

/// The caller's view of one tenant's decision log.
pub struct DecisionViews {
    store: Arc<AgentLibraryStore>,
    reader: LogReader,
    /// The verified carrier's tenant scope: where governed pointers live.
    served_tenant: String,
}

impl DecisionViews {
    /// The views of `authority`'s tenant log as its principal sees it.
    pub fn of(store: Arc<AgentLibraryStore>, authority: &CarrierAuthority) -> Self {
        let (tenant_id, principal) = authority.log_owner();
        Self {
            store,
            reader: LogReader {
                tenant_id: tenant_id.to_string(),
                principal: principal.to_string(),
                roles: Vec::new(),
                retention: Retention::none(),
                packs: medulla_isolation::isolation::PackSight::nothing(),
            },
            served_tenant: authority.tenant_scope().to_string(),
        }
    }

    /// [`Self::of`] over the server's decision log; `None` when the log cannot be
    /// opened (no persistence directory) — the relations are then simply absent.
    pub async fn served(state: &SharedState, authority: &CarrierAuthority) -> Option<Arc<Self>> {
        let open = state.read().await.agent_library();
        let store = match open {
            Some(store) => store,
            None => match state.write().await.ensure_agent_library() {
                Ok(store) => store,
                Err(error) => {
                    tracing::warn!(%error, "decision record views unavailable");
                    return None;
                }
            },
        };
        Some(Arc::new(Self::of(store, authority)))
    }

    fn entries(&self) -> Result<Vec<DecisionLogEntry>, String> {
        held_in_memory(visible_entries(&self.store, &self.reader))
    }

    fn resolutions_of(&self, record_id: &str) -> Result<Vec<StoredResolution>, String> {
        self.store
            .decision_rows(&self.reader.tenant_id, &format!("resolution:{record_id}:"))
            .map(|row| decode_artifact(&row?.1, "abstention resolution"))
            .collect()
    }
}

impl ReadOnlyRelations for DecisionViews {
    fn materialize(&self) -> Result<Vec<Relation>, String> {
        let entries = self.entries()?;
        let tenant = &self.reader.tenant_id;
        let evaluations = held_in_memory(entries.iter().flat_map(|entry| {
            let found = evaluations_of(&self.store, tenant, &entry.record.record_id);
            each(found)
        }))?;
        let resolutions = held_in_memory(
            entries
                .iter()
                .flat_map(|entry| each(self.resolutions_of(&entry.record.record_id))),
        )?;
        let mut relations = vec![
            relation("decisions", DECISION_COLUMNS, &entries),
            relation("decision_evaluations", EVALUATION_COLUMNS, &evaluations),
            relation("decision_resolutions", RESOLUTION_COLUMNS, &resolutions),
        ];
        // EH-394..EH-397: the retrieval-learning relations, over the same reader.
        relations.extend(super::stat_retrieval_views::learning_relations(
            &self.store,
            &self.reader,
            &self.served_tenant,
        )?);
        // EH-525: learned reputations over the same visible log.
        relations.push(super::stat_reputation_hi::reputation_relation(
            &self.store,
            &self.reader,
        )?);
        Ok(relations)
    }
}

impl medulla_exec_incremental::exec::DecisionSource for DecisionViews {
    /// EH-525: `SOURCE RELIABILITY` reads the subject's learned reputation.
    fn learned_reliability(
        &self,
        subject: &str,
    ) -> Result<medulla_decision_policy_types::decision::reputation::SourceReliability, String>
    {
        medulla_h_decide_runlog_policy_activation::decide::stat_reputation::learned_reliability(
            &self.store,
            &self.reader,
            subject,
        )
    }

    fn decision_rows(&self) -> Result<Vec<Map<String, Value>>, String> {
        let (_, rows) = relation("decisions", DECISION_COLUMNS, &self.entries()?);
        Ok(rows
            .into_iter()
            .map(|cells| {
                DECISION_COLUMNS
                    .iter()
                    .map(|(name, _, _)| name.to_string())
                    .zip(cells)
                    .collect()
            })
            .collect())
    }
}

#[cfg(test)]
mod decision_column_tests {
    // spec: MEDULLA-FEDERATED-QUERY-R058.4.7.2.1
    #[test]
    fn the_grounding_column_list_is_the_relation_the_log_serves() {
        let served: Vec<&str> = super::DECISION_COLUMNS.iter().map(|c| c.0).collect();
        assert_eq!(
            served,
            medulla_decision_statistical_types::decision::DECISION_LOG_COLUMNS
        );
    }
}
