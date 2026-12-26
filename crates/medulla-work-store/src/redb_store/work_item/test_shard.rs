//! A throwaway graph shard for WorkItem-row store tests: rows are written in
//! one admitted maintenance transaction through the SAME scoped node table the
//! native transitions use.

use super::*;

#[cfg(any(test, feature = "test-support"))]
pub mod run_fixture;

pub const GRAPH: &str = "graph-a";

pub struct TempShard {
    pub path: std::path::PathBuf,
    pub shard: Shard,
}

impl Drop for TempShard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

pub fn open(tag: &str) -> TempShard {
    let path = medulla_store::redb_store::temp_path("medulla-work-item-rows", tag);
    let shard = Shard::open(&path).expect("temp shard opens");
    TempShard { path, shard }
}

pub fn with_write<R>(
    shard: &Shard,
    op_id: &str,
    now_ms: u64,
    write: impl FnOnce(&ShardWrite<'_>) -> Result<R, String>,
) -> Result<R, String> {
    let members = shard.graph_members(&[GRAPH]).unwrap();
    let (group, batches) = shard.admit_maintenance(&members, op_id).unwrap();
    let admitted = ShardWrite::open(shard, &group, &members, &batches).unwrap();
    let outcome = write(&admitted)?;
    admitted.finish().unwrap();
    shard.commit_drain(group, &batches, now_ms).unwrap();
    Ok(outcome)
}

/// Run `write` against `GRAPH`'s node table in one committed transaction.
pub fn with_nodes<R>(
    shard: &Shard,
    tag: &str,
    write: impl FnOnce(
        &mut ScopedOwnerTableMut<'_, (&'static str, &'static str), &'static [u8]>,
    ) -> Result<R, String>,
) -> R {
    let op_id = format!("work-item-rows-test/{tag}");
    with_write(shard, &op_id, 0, |admitted| {
        let member = admitted.graph(GRAPH).unwrap();
        let mut nodes = member.open_scoped_table(NODES).unwrap();
        write(&mut nodes)
    })
    .unwrap()
}

/// Run `write` against `GRAPH`'s node table and its WorkItem transition ledger in one committed
/// transaction: the pair `write_work_item_props` takes (MEDULLA-DURABLE-KERNEL-R028.2.1).
pub fn with_node_rows<R>(
    shard: &Shard,
    tag: &str,
    write: impl FnOnce(
        &mut ScopedOwnerTableMut<'_, (&'static str, &'static str), &'static [u8]>,
        &mut ScopedOwnerTableMut<'_, (&'static str, &'static str, u64), &'static [u8]>,
    ) -> Result<R, String>,
) -> R {
    let op_id = format!("work-item-rows-test/{tag}");
    with_write(shard, &op_id, 0, |admitted| {
        let member = admitted.graph(GRAPH).unwrap();
        let mut nodes = member.open_scoped_table(NODES).unwrap();
        let mut transitions = member.open_scoped_table(WORK_ITEM_TRANSITIONS).unwrap();
        open_items::begin(&mut transitions, GRAPH, &nodes)?;
        write(&mut nodes, &mut transitions)
    })
    .unwrap()
}

/// Take the state of the list entries away: the graph then stands as a store without them has it.
pub fn without_entries(shard: &Shard, tag: &str) {
    with_node_rows(shard, tag, |_, ledger| ledger.remove((GRAPH, "\0kept", 0)));
}

/// Write the entries a graph lacks piece by piece, as its opening does. Answers how many pieces.
pub fn write_entries(shard: &Shard, tag: &str, most: usize) -> usize {
    let mut pieces = 0;
    loop {
        let handle = shard.graph(GRAPH).unwrap();
        let read = shard.read(&handle).unwrap();
        let ledger = read.scoped_owner_table(WORK_ITEM_TRANSITIONS).unwrap();
        let nodes = read.scoped_owner_table(NODES).unwrap();
        let piece = open_items::survey(&ledger, &nodes, GRAPH, most, DurableCrypto::none());
        let Some(piece) = piece.unwrap() else {
            return pieces;
        };
        with_node_rows(shard, &format!("{tag}/{pieces}"), |nodes, ledger| {
            open_items::apply_piece(ledger, GRAPH, nodes, &piece, DurableCrypto::none())
        });
        pieces += 1;
    }
}

pub fn check_guard(shard: &Shard, tag: &str, method: Method) -> Result<(), String> {
    with_nodes(shard, tag, |nodes| {
        Ok(super::row_guard::refuse_generic_native_row_write(
            GRAPH,
            &method,
            nodes,
            DurableCrypto::none(),
        ))
    })
}

/// Apply a native WorkItem method atomically through the production row dispatch.
pub fn apply(
    shard: &Shard,
    tag: &str,
    method: Method,
    now_ms: u64,
) -> Result<medulla_protocol_contracts::support_04::ResultPayload, String> {
    let op_id = format!("work-item-test/{tag}");
    with_write(shard, &op_id, now_ms, |admitted| {
        let member = admitted.graph(GRAPH).unwrap();
        let mut graph =
            medulla_work_item_records::redb_store::graph_row_tables::GraphRowTables::open(member)
                .unwrap();
        let (mut holds, index, mut counters, mut pressure, policies) =
            medulla_lane_store::redb_store::development_lane::open_native_operation_lane_tables(
                admitted, GRAPH,
            )
            .unwrap();
        apply_work_item_rows(WorkItemApplyRequest {
            graph: GRAPH,
            batch_id: tag,
            method: &method,
            nodes: &mut graph.nodes,
            transitions: &mut graph.work_item_transitions,
            holds: &mut holds,
            work_item_index: &index,
            counters: &mut counters,
            pressure_index: &mut pressure,
            policies: &policies,
            native_work_items: &mut graph.native_work_items,
            edges: &mut graph.edges,
            command_sequences: &mut graph.command_sequences,
            committed_at_ms: now_ms,
            crypto: DurableCrypto::none(),
            effect_receipts: &mut graph.effect_receipts,
            admitted_requests: &mut graph.admitted_requests,
        })
        .map(|result| result.expect("a WorkItem-family write always answers"))
    })
}

/// Shared native run-admission fixture, with no conversation by default.
pub fn run_request() -> medulla_work_types_orchestration::native_control::SubmitWorkItemRequest {
    serde_json::from_value(serde_json::json!({
        "schema_version":"1", "run_id":"run", "work_item_id":null,
        "context": {"schema_version":"2", "request_id":"request", "subject_id":"owner",
            "tenant_id":"tenant", "agent_id":"worker", "scopes":["work:*"],
            "audience":"engine", "authentication_method":"local_process", "policy_version":"v1",
            "graph":GRAPH, "placement_epoch":null, "trace_id":"trace", "issued_at_ms":1,
            "expires_at_ms":2},
        "idempotency_key":"run-key", "command_digest":"A".repeat(64), "kind":"failure_cluster",
        "priority":2, "depends_on":[], "input_ref":"input", "policy_digest":"policy",
        "catalog_digest":"catalog", "model_digest":"model", "max_attempts":3,
        "deadline_unix":null, "metadata":{"original":true}, "provenance_refs":["source"],
        "max_tenant_in_flight":0
    }))
    .unwrap()
}

/// Submit fixture rows within the caller's existing admitted transaction.
pub fn submit_run_rows(
    admitted: &ShardWrite<'_>,
    request: &medulla_work_types_orchestration::native_control::SubmitWorkItemRequest,
    owner: &str,
) -> Result<medulla_work_types_orchestration::native_control::SubmitWorkItemResult, String> {
    let member = admitted.graph(GRAPH)?;
    let mut rows =
        medulla_work_item_records::redb_store::graph_row_tables::GraphRowTables::open(member)?;
    super::apply_submit_work_item_rows(
        GRAPH,
        request,
        &mut rows.nodes,
        &mut rows.work_item_transitions,
        &mut rows.edges,
        &mut rows.command_sequences,
        WorkItemCommitScope {
            crypto: DurableCrypto::none(),
            authoritative_now_ms: 1000,
            admitted_actor: Some(owner),
            outbox_id: "outbox",
        },
    )
}
