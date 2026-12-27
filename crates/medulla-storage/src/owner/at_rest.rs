//! Which tables of a graph shard file `MEDULLA_ENCRYPTION_KEY` seals
//! (MEDULLA-DURABLE-KERNEL-R960).
//!
//! The two lists hold every table of the shard registry once, so a new table has to say where it
//! belongs. The operator documentation prints the same lists, and the server names the uncovered
//! part when it starts. The tables of the mutation ledger and every other store file are not
//! covered.

/// Tables whose values are sealed. The keys of their rows (names, ids) are not.
pub const SEALED_TABLES: &[&str] = &[
    "nodes",
    "edges",
    "semantic_store",
    "change_envelopes",
    "content_versions",
    "change_cursors",
    "change_blobs",
    "change_features",
    "change_evidence",
    "change_policies",
    "change_lineage",
    "resource_reservations",
    "resource_hosts",
    "resource_fairness",
    "resource_disk_policies",
    "capacity_cells",
    "capacity_leases",
    "capacity_usage",
    "capacity_idempotency",
    "repository_enrichment_budgets",
    "repository_enrichment_policy_revisions",
    "repository_enrichment_supersessions",
    "repository_enrichment_parks",
    "work_item_current_plans",
    "work_item_run_checkpoints",
    "work_item_effect_receipts",
    "work_item_admitted_requests",
    "work_item_claim_capabilities",
    "work_item_claim_capability_invocations",
    "native_work_item_authority",
    "development_lane_holds",
    "development_lane_counters",
    "development_lane_policies",
    "development_lane_invocations",
    "xshard_prepare",
    "xshard_decision_certificate",
];

/// Tables whose values are stored as they are, all or some of them: of `work_item_transitions` the
/// history is sealed and the index of the open items is not.
pub const UNSEALED_TABLES: &[&str] = &[
    "audit_chain",
    "audit_requests",
    "provenance_anchor_members",
    "observer_events",
    "graph_meta",
    "graph_creator",
    "write_days",
    "matviews",
    "plan_matviews",
    "matview_operator_state",
    "work_item_command_sequence",
    "work_item_transitions",
    "resource_reservation_tenant_index",
    "resource_reservation_attempts",
    "resource_exclusivity",
    "resource_concurrency",
    "resource_anti_affinity",
    "development_lane_tenant_index",
    "development_lane_lane_index",
    "development_lane_repository_branch_index",
    "development_lane_worktree_index",
    "development_lane_work_item_index",
    "development_lane_pressure_index",
    "raft_log",
    "raft_meta",
    "xshard_decision",
    "series_chunks",
    "series_meta",
    "series_projection_state",
    "encryption_canary",
    "storage_scrub_cursor",
];

/// What the start message says about the part the key does not cover.
pub const NOT_COVERED: &str = "NOT sealed by this key: the write journal (which holds the content \
     of each write), the audit log, events, materialized views, names and other row keys, and \
     every other store: files, time series, SQL tables, key-value entries, jobs, identity \
     records, the full-text and vector index files. Put the data directory on an encrypted disk";

/// Hand every row of an open graph shard file to `visit`: its table, its key and its value.
#[cfg(any(test, feature = "test-support"))]
pub fn visit_stored_rows(
    shard: &crate::StorageKernel,
    visit: &mut dyn FnMut(&str, &[u8], &[u8]),
) -> Result<(), String> {
    use redb::ReadableTable;
    let read = shard.store().begin_read()?;
    macro_rules! rows {
        ($table:expr) => {{
            table_rows(&read, $table, visit)?;
        }};
    }
    fn table_rows<K: redb::Key + 'static, V: redb::Value + 'static>(
        read: &redb::ReadTransaction,
        definition: redb::TableDefinition<'static, K, V>,
        visit: &mut dyn FnMut(&str, &[u8], &[u8]),
    ) -> Result<(), String> {
        use redb::TableHandle;
        let table = read.open_table(definition).map_err(|e| e.to_string())?;
        for row in table.iter().map_err(|e| e.to_string())? {
            let (key, value) = row.map_err(|e| e.to_string())?;
            visit(
                definition.name(),
                K::as_bytes(&key.value()).as_ref(),
                V::as_bytes(&value.value()).as_ref(),
            );
        }
        Ok(())
    }
    crate::owner::graph_shard::visit_graph_shard_tables!(rows);
    medulla_storage_recovery::visit_ledger_content_tables!(rows);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::owner::layout::OwnerLayout;
    use std::collections::BTreeSet;

    const RUNBOOK: &str = include_str!("../../../../docs/operations/runbook.md");

    /// The table names in backticks between the marker `name` and the end marker after it.
    fn printed(name: &str) -> Vec<&'static str> {
        let begin = format!("<!-- at-rest:{name} -->");
        let list = RUNBOOK.split_once(begin.as_str()).expect("the list").1;
        let list = list.split_once("<!-- at-rest:end -->").expect("its end").0;
        list.split('`').skip(1).step_by(2).collect()
    }

    // spec: MEDULLA-DURABLE-KERNEL-R960
    #[test]
    fn every_shard_table_says_whether_the_key_seals_it() {
        let listed: Vec<_> = SEALED_TABLES.iter().chain(UNSEALED_TABLES).collect();
        let known: BTreeSet<_> = crate::owner::registry::owner_table_names(OwnerLayout::GraphShard)
            .iter()
            .collect();
        assert_eq!(listed.iter().copied().collect::<BTreeSet<_>>(), known);
        assert_eq!(listed.len(), known.len(), "a table is in one list only");
    }

    // spec: MEDULLA-DURABLE-KERNEL-R960
    #[test]
    fn the_runbook_prints_the_two_lists() {
        assert_eq!(printed("sealed"), SEALED_TABLES);
        assert_eq!(printed("unsealed"), UNSEALED_TABLES);
    }
}
