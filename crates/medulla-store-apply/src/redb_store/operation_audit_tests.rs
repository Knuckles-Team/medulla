//! Operation audit against a real shard file: class refusals, reconciliation
//! of a reservation whose outcome was interrupted, and what replicas hold.

use super::*;
#[cfg(test)]
use crate::redb_store::store_control::commit_ops;
#[cfg(test)]
use medulla_protocol_types::protocol::Method;
#[cfg(test)]
use medulla_protocol_types_result_contract::result_contract::security::AuditAppendReceipt;
use medulla_store::redb_store::audit_status::AuditStatus;
use medulla_store::redb_store::operation_audit::*;
#[cfg(test)]
use medulla_store::redb_store::DurableCrypto;

pub const GRAPH: &str = "g";
pub const TENANT: &str = "tenant-a";

pub fn open(dir: &std::path::Path) -> Shard {
    Shard::open(&dir.join("graph-0.redb")).unwrap()
}

/// A shard whose graph exists because one ordinary audited write created it:
/// that write is chain entry 0, so operation events start at sequence 1.
#[cfg(test)]
fn seeded(dir: &std::path::Path) -> (Shard, AuditTailCache) {
    let shard = open(dir);
    let mut tail = AuditTailCache::new();
    let seed = Method::AddNode {
        node_id: "seed".to_string(),
        properties_msgpack: rmp_serde::to_vec_named(&serde_json::json!({})).unwrap(),
    };
    commit_ops(
        &shard,
        crate::redb_store::store_control::DrainInput {
            ops: &mut vec![(GRAPH.to_string(), seed)],
            raft_log_ops: &mut Vec::new(),
            write_counts: &mut Vec::new(),
            drain_id: "operation-audit-seed",
            committed_at_ms: 0,
        },
        DurableCrypto::none(),
        &mut tail,
    )
    .unwrap();
    (shard, tail)
}

/// A valid event of [`TENANT`] with the `event` audit class, shared by every
/// operation-audit test in the crate.
pub fn event(request_id: &str, status: &str) -> OperationAuditEvent {
    OperationAuditEvent {
        tenant: TENANT.into(),
        principal: "svc:caller".into(),
        op: "graph.nodes.write".into(),
        surface: "http".into(),
        params_sha256: "a".repeat(64),
        status: AuditStatus::parse(status).expect("a stored audit status"),
        request_id: request_id.into(),
        audit_class: "event".into(),
        subject_iri: None,
        policy_iri: None,
        evidence: Default::default(),
    }
}

/// One store and the audit tail its writer keeps, as the writer thread holds
/// them.
#[cfg(test)]
struct Store {
    shard: Shard,
    tail: AuditTailCache,
}

#[cfg(test)]
impl Store {
    fn seeded(dir: &std::path::Path) -> Self {
        let (shard, tail) = seeded(dir);
        Self { shard, tail }
    }

    /// Reopen after a stop: a new process starts with a cold tail.
    fn reopened(dir: &std::path::Path) -> Self {
        Self {
            shard: open(dir),
            tail: AuditTailCache::new(),
        }
    }

    fn append(&mut self, event: &OperationAuditEvent) -> Result<AuditAppendReceipt, String> {
        operation_audit_append(&self.shard, &mut self.tail, GRAPH, event)
    }

    /// Every durable audit-chain entry of the graph, proven unbroken.
    fn chain_entries(&self) -> u64 {
        let report = verify_audit(&self.shard, GRAPH).unwrap();
        assert!(report.ok, "{report:?}");
        report.entries
    }

    fn rows<K: redb::Key + 'static>(
        &self,
        table: redb::TableDefinition<'static, K, &'static [u8]>,
    ) -> Vec<Vec<u8>>
    where
        for<'k> K::SelfType<'k>:
            medulla_storage::OwnerRowScope + medulla_storage::OwnerRowScopeStart<'k>,
    {
        let handle = self.shard.graph(GRAPH).unwrap();
        let read = self.shard.read(&handle).unwrap();
        let table = read.scoped_owner_table(table).unwrap();
        let rows = table.scope_rows().unwrap();
        rows.map(|row| row.unwrap().1.value().to_vec()).collect()
    }

    fn line(&self, seq: u64) -> String {
        let proof = operation_audit_read(&self.shard, GRAPH, TENANT, seq).unwrap();
        assert!(proof.chain_verified);
        proof.event_line
    }
}

#[test]
fn operation_audit_accepts_only_bounded_privacy_safe_fields() {
    assert!(event("req-1", "ok").validate().is_ok());
    let mut smuggled = event("req-1", "ok");
    smuggled.op = "graph.nodes.write|params=secret".into();
    assert!(smuggled.validate().is_err());
    let mut raw = event("req-1", "ok");
    raw.params_sha256 = "raw params".into();
    assert!(raw.validate().is_err());
    assert!(event(&"x".repeat(129), "ok").validate().is_err());
}

/// An append refused for its audit class leaves the chain and the request
/// index exactly as they were, for a reservation and for an outcome alike.
#[cfg(test)]
fn assert_class_refused(class: &str, code: &str) {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::seeded(dir.path());
    let reserved = store.append(&event("request-a", "reserved")).unwrap();
    for status in ["reserved", "ok"] {
        let mut refused = event("request-b", status);
        refused.audit_class = class.into();
        assert_eq!(store.append(&refused).unwrap_err(), code, "{class:?}");
        let mut outcome = event("request-a", "ok");
        outcome.audit_class = class.into();
        assert_eq!(store.append(&outcome).unwrap_err(), code, "{class:?}");
    }
    assert_eq!(store.chain_entries(), 2, "seed and the one reservation");
    assert_eq!(store.rows(AUDIT_REQUESTS).len(), 1);
    // The refused request was never recorded: it is appended now as a first
    // attempt, at the very next sequence.
    let first = store.append(&event("request-b", "reserved")).unwrap();
    assert!(!first.replayed);
    assert_eq!(first.seq, reserved.seq + 1);
}

#[test]
fn an_append_without_an_audit_class_is_refused_and_writes_nothing() {
    for missing in ["", "none"] {
        assert_class_refused(missing, AUDIT_CLASS_REQUIRED);
    }
}

#[test]
fn an_append_with_an_undefined_audit_class_is_refused_and_writes_nothing() {
    for undefined in ["bogus", "EVENT", "identity", "event "] {
        assert_class_refused(undefined, AUDIT_CLASS_UNKNOWN);
    }
}

/// A request that leaves the class off the wire decodes, so the refusal is
/// the engine's declared one and not a decoder error.
#[test]
fn a_wire_request_without_an_audit_class_reaches_the_declared_refusal() {
    let method: Method = serde_json::from_value(serde_json::json!({
        "method": "AuditAppend",
        "params": {
            "op": "graph.nodes.write",
            "surface": "http",
            "params_sha256": "a".repeat(64),
            "status": "reserved",
            "request_id": "request-a",
        },
    }))
    .unwrap();
    let Method::AuditAppend { audit_class, .. } = method else {
        panic!("decoded another method");
    };
    let mut undeclared = event("request-a", "reserved");
    undeclared.audit_class = audit_class;
    assert_eq!(undeclared.validate().unwrap_err(), AUDIT_CLASS_REQUIRED);
}

/// The store stops after the reservation is durable and before any outcome is
/// recorded. After reopening, the reservation is still there and still pending;
/// presenting the same request identity finds it, the outcome links to it once,
/// and every further retry is a replay.
#[test]
fn a_reservation_interrupted_before_its_outcome_is_reconciled_after_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::seeded(dir.path());
    let reserved = store.append(&event("request-a", "reserved")).unwrap();
    assert_eq!(
        (
            reserved.replayed,
            reserved.reservation_seq,
            reserved.outcome_seq
        ),
        (false, reserved.seq, None)
    );
    drop(store);

    let mut store = Store::reopened(dir.path());
    assert_eq!(store.chain_entries(), 2, "seed and the pending reservation");
    assert_eq!(store.rows(AUDIT_REQUESTS).len(), 1);
    let found = store.append(&event("request-a", "reserved")).unwrap();
    assert_eq!(
        found,
        AuditAppendReceipt {
            replayed: true,
            ..reserved.clone()
        },
        "the pending reservation is found, with no outcome linked"
    );

    let outcome = store.append(&event("request-a", "ok")).unwrap();
    assert_eq!(
        (
            outcome.replayed,
            outcome.reservation_seq,
            outcome.outcome_seq
        ),
        (false, reserved.seq, Some(reserved.seq + 1))
    );
    assert_eq!(outcome.seq, reserved.seq + 1);

    let resolved = store.append(&event("request-a", "reserved")).unwrap();
    assert_eq!(
        (resolved.replayed, resolved.seq, resolved.outcome_seq),
        (true, reserved.seq, Some(outcome.seq))
    );
    let again = store.append(&event("request-a", "ok")).unwrap();
    assert_eq!(
        again,
        AuditAppendReceipt {
            replayed: true,
            ..outcome.clone()
        }
    );
    let other = store.append(&event("request-a", "error")).unwrap_err();
    assert_eq!(other, AUDIT_IDEMPOTENCY_CONFLICT);

    assert_eq!(store.chain_entries(), 3, "no duplicate audit record");
    assert_eq!(store.rows(AUDIT_REQUESTS).len(), 2);
    assert!(store.line(reserved.seq).contains("|status=reserved|"));
    let closing = store.line(outcome.seq);
    assert!(closing.contains("|status=ok|"), "{closing}");
    assert!(
        closing.ends_with(&format!("|reservation={}", reserved.seq)),
        "{closing}"
    );
    drop(store);

    let mut store = Store::reopened(dir.path());
    assert!(store.append(&event("request-a", "ok")).unwrap().replayed);
    assert_eq!(store.chain_entries(), 3);
}

/// A pending reservation can only be closed by the request it was made for.
#[test]
fn a_pending_reservation_is_not_closed_by_another_request_context() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::seeded(dir.path());
    store.append(&event("request-a", "reserved")).unwrap();
    drop(store);

    let mut store = Store::reopened(dir.path());
    let mut altered = event("request-a", "ok");
    altered.params_sha256 = "b".repeat(64);
    assert_eq!(
        store.append(&altered).unwrap_err(),
        AUDIT_RESERVATION_MISMATCH
    );
    let unreserved = store.append(&event("request-z", "ok")).unwrap_err();
    assert_eq!(unreserved, AUDIT_RESERVATION_REQUIRED);
    assert_eq!(store.chain_entries(), 2);
    let pending = store.append(&event("request-a", "reserved")).unwrap();
    assert_eq!((pending.replayed, pending.outcome_seq), (true, None));
}

/// A duplicate AuditAppend reservation for the same request identity, made
/// again before any outcome and with no restart in between, is a replay: it
/// returns the original reservation receipt unchanged and adds neither a
/// second audit-chain entry nor a second request-index row.
// spec: MEDULLA-DURABLE-KERNEL-R031
#[test]
fn a_duplicate_reservation_is_replayed_without_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::seeded(dir.path());
    let first = store.append(&event("request-a", "reserved")).unwrap();
    assert!(!first.replayed);
    let duplicate = store.append(&event("request-a", "reserved")).unwrap();
    assert_eq!(
        duplicate,
        AuditAppendReceipt {
            replayed: true,
            ..first.clone()
        },
        "the duplicate reservation replays the original receipt"
    );
    assert_eq!(
        store.chain_entries(),
        2,
        "seed and the one reservation, no duplicate entry"
    );
    assert_eq!(
        store.rows(AUDIT_REQUESTS).len(),
        1,
        "no second request-index row for the duplicate"
    );
}

/// Two stores that apply the same events, as two replicas of one graph do, end
/// with byte-identical audit-chain and request-index rows and return the same
/// receipts. The per-attempt admission id differs between them on every call
/// (it is built from the local clock and a process counter), so this holds only
/// because that id is never written into either table.
#[test]
fn stores_applying_the_same_events_hold_identical_audit_rows() {
    let events = [
        event("request-a", "reserved"),
        event("request-b", "reserved"),
        event("request-a", "reserved"),
        event("request-a", "ok"),
        event("request-b", "denied"),
        event("request-a", "ok"),
    ];
    let replica = || {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::seeded(dir.path());
        let receipts: Vec<_> = events
            .iter()
            .map(|event| store.append(event).unwrap())
            .collect();
        (receipts, store.rows(AUDIT), store.rows(AUDIT_REQUESTS))
    };
    let (first, second) = (replica(), replica());
    assert_eq!(first, second);
    assert_eq!((first.1.len(), first.2.len()), (5, 4));
}

// spec: MEDULLA-IDENTITY-R008.5
#[test]
fn scope_refusal_iris_pass_the_two_kib_bound() {
    let mut at_bound = event("req-iri", "ok");
    at_bound.subject_iri = Some("x".repeat(2048));
    at_bound.policy_iri = Some("y".repeat(2048));
    assert!(
        at_bound.validate().is_ok(),
        "2048 bytes is inside the bound"
    );
    for smuggled in [
        "x".repeat(2049),
        "urn:bad IRI".to_string(),
        "urn\u{1c}bad".to_string(),
        String::new(),
    ] {
        let mut over = at_bound.clone();
        over.subject_iri = Some(smuggled);
        assert_eq!(
            over.validate().unwrap_err(),
            "invalid privacy-safe audit event fields"
        );
    }
    let mut clean = at_bound.clone();
    clean.subject_iri = Some("urn:ex.org/tools/erase".into());
    clean.policy_iri = Some("urn:policy:run-scope:worker-1".into());
    assert!(clean.validate().is_ok());
    assert!(
        event("req-iri", "ok").validate().is_ok(),
        "absent IRIs stay legal"
    );
}

// spec: MEDULLA-IDENTITY-R008.5
#[test]
fn a_refused_scope_refusal_iri_appends_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::seeded(dir.path());
    let reserved = store.append(&event("request-a", "reserved")).unwrap();
    let mut refused = event("request-b", "reserved");
    refused.subject_iri = Some("x".repeat(2049));
    assert_eq!(
        store.append(&refused).unwrap_err(),
        "invalid privacy-safe audit event fields"
    );
    assert_eq!(store.chain_entries(), 2, "seed and the one reservation");
    assert_eq!(store.rows(AUDIT_REQUESTS).len(), 1);
    // The refused request was never recorded: appended now as a first
    // attempt, at the very next sequence.
    let first = store.append(&event("request-b", "reserved")).unwrap();
    assert!(!first.replayed);
    assert_eq!(first.seq, reserved.seq + 1);
}

// spec: MEDULLA-IDENTITY-R008.5
#[test]
fn refusal_iris_are_part_of_the_reservation_outcome_equality() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::seeded(dir.path());
    let mut reserved = event("request-a", "reserved");
    reserved.subject_iri = Some("urn:ex.org/tools/erase".into());
    reserved.policy_iri = Some("urn:policy:run-scope:worker-1".into());
    store.append(&reserved).unwrap();
    let mut same = reserved.clone();
    same.status = AuditStatus::Ok;
    let closed = store.append(&same).unwrap();
    assert_eq!(closed.outcome_seq, Some(closed.seq));
    let line = store.line(closed.seq);
    assert!(
        line.contains("subject_iri=urn:ex.org/tools/erase"),
        "{line}"
    );
    assert!(
        line.contains("policy_iri=urn:policy:run-scope:worker-1"),
        "{line}"
    );
    // An outcome under the same request identity that names a different
    // subject IRI does not close the reservation: the IRIs are inside the
    // equality check, and nothing is appended by it.
    let mut other = reserved.clone();
    other.status = AuditStatus::Ok;
    other.subject_iri = Some("urn:ex.org/tools/write".into());
    assert!(store.append(&other).is_err());
    assert_eq!(
        store.chain_entries(),
        3,
        "seed, reservation and one outcome"
    );
    let next = store.append(&event("request-b", "reserved")).unwrap();
    assert_eq!(next.seq, 3);
}

// spec: MEDULLA-DURABLE-KERNEL-R031.3
#[test]
fn evidence_is_bounded_rendered_in_the_chain_line_and_part_of_the_outcome_equality() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::seeded(dir.path());
    let mut reserved = event("request-ev", "reserved");
    reserved.evidence.insert("rule_ids".into(), "r1,r2".into());
    reserved
        .evidence
        .insert("redaction_count".into(), "3".into());
    store.append(&reserved).unwrap();
    let mut same = reserved.clone();
    same.status = AuditStatus::Ok;
    let closed = store.append(&same).unwrap();
    assert_eq!(closed.outcome_seq, Some(closed.seq));
    let line = store.line(closed.seq);
    assert!(
        line.contains("|evidence=redaction_count=3;rule_ids=r1,r2|"),
        "{line}"
    );

    // Another map after the close is another outcome of the same request.
    let mut other = same.clone();
    other.evidence.insert("redaction_count".into(), "4".into());
    assert!(store.append(&other).is_err());

    // An entry without evidence carries no evidence field.
    let plain = event("request-plain", "reserved");
    let receipt = store.append(&plain).unwrap();
    assert!(!store.line(receipt.seq).contains("evidence="));

    // Bounds: 16 keys and 256 bytes pass; 17 keys, a 257-byte value, a bad key
    // and a value with a separator or control character are refused.
    let mut at_bound = event("request-bound", "ok");
    for n in 0..16 {
        at_bound.evidence.insert(format!("k{n}"), "v".repeat(256));
    }
    assert!(at_bound.validate().is_ok());
    let invalid = "invalid privacy-safe audit event fields";
    let mut too_many = at_bound.clone();
    too_many.evidence.insert("k16".into(), "v".into());
    let mut too_long = at_bound.clone();
    too_long.evidence.insert("k0".into(), "v".repeat(257));
    let mut bad_key = at_bound.clone();
    bad_key.evidence.insert("bad key".into(), "v".into());
    let mut pipe = at_bound.clone();
    pipe.evidence.insert("k0".into(), "a|b".into());
    let mut semicolon = at_bound.clone();
    semicolon.evidence.insert("k0".into(), "a;b".into());
    let mut control = at_bound.clone();
    control.evidence.insert("k0".into(), "a\nb".into());
    for refused in [too_many, too_long, bad_key, pipe, semicolon, control] {
        assert_eq!(refused.validate().unwrap_err(), invalid);
    }
}

// spec: MEDULLA-DURABLE-KERNEL-R031.3
#[test]
fn an_outcome_adds_its_own_evidence_and_never_changes_or_drops_the_reserved_part() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::seeded(dir.path());
    let mut reserved = event("request-add", "reserved");
    reserved.evidence.insert("grant".into(), "g1".into());
    let reservation = store.append(&reserved).unwrap();
    // The reservation stays open for a process that starts later.
    drop(store);
    let mut store = Store::reopened(dir.path());

    let mut outcome = reserved.clone();
    outcome.status = AuditStatus::Ok;
    outcome
        .evidence
        .insert("redaction_count".into(), "2".into());
    outcome.evidence.insert("hooks".into(), "one:allow".into());
    let mut changed = outcome.clone();
    changed.evidence.insert("grant".into(), "g2".into());
    let mut dropped = outcome.clone();
    dropped.evidence.remove("grant");
    let mut unknown = outcome.clone();
    unknown.evidence.insert("approval".into(), "given".into());
    let entries = store.chain_entries();
    for refused in [&changed, &dropped, &unknown] {
        assert_eq!(
            store.append(refused).unwrap_err(),
            AUDIT_RESERVATION_MISMATCH
        );
    }
    assert_eq!(store.chain_entries(), entries, "a refusal writes nothing");

    let closed = store.append(&outcome).unwrap();
    assert_eq!(closed.reservation_seq, reservation.seq);
    let line = store.line(closed.seq);
    let tail = format!(
        "|evidence=grant=g1;hooks=one:allow;redaction_count=2\
         |evidence_added=hooks,redaction_count|reservation={}",
        reservation.seq
    );
    assert!(line.ends_with(&tail), "{line}");

    // An exact retry answers the stored outcome; other evidence is a conflict.
    assert!(store.append(&outcome).unwrap().replayed);
    outcome.evidence.insert("rule_ids".into(), "r1".into());
    assert_eq!(
        store.append(&outcome).unwrap_err(),
        AUDIT_IDEMPOTENCY_CONFLICT
    );
    // The added keys are part of the hashed entry, and the chain verifies.
    store.chain_entries();
}

// spec: MEDULLA-IDENTITY-R023.14
#[test]
fn the_audit_list_keeps_the_callers_tenant_and_one_operation_and_pages_by_sequence() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::seeded(dir.path());
    store.append(&event("request-a", "reserved")).unwrap();
    let mut edges = event("request-b", "reserved");
    edges.op = "graph.edges.write".into();
    store.append(&edges).unwrap();
    let mut foreign = event("request-c", "reserved");
    foreign.tenant = "other-tenant".into();
    store.append(&foreign).unwrap();
    store.append(&event("request-d", "reserved")).unwrap();

    let all = operation_audit_list(&store.shard, GRAPH, TENANT, None, None, None, 100).unwrap();
    assert!(all
        .records
        .iter()
        .all(|r| r.event_line.contains(&format!("tenant={TENANT}|"))));
    assert!(all
        .records
        .iter()
        .all(|r| !r.event_line.contains("other-tenant")));
    assert_eq!(all.records.len(), 3);
    assert_eq!(all.next_after_seq, None);

    let writes = operation_audit_list(
        &store.shard,
        GRAPH,
        TENANT,
        Some("graph.nodes.write"),
        None,
        None,
        100,
    )
    .unwrap();
    assert_eq!(writes.records.len(), 2);
    assert!(writes
        .records
        .iter()
        .all(|r| r.event_line.contains("|op=graph.nodes.write|")));

    let first = operation_audit_list(&store.shard, GRAPH, TENANT, None, None, None, 1).unwrap();
    assert_eq!(first.records.len(), 1);
    let resume = first.next_after_seq.expect("more records remain");
    let rest =
        operation_audit_list(&store.shard, GRAPH, TENANT, None, None, Some(resume), 100).unwrap();
    assert_eq!(rest.records.len(), 2);
    assert!(rest.records[0].seq > resume);
}

// spec: MEDULLA-IDENTITY-R023.15
#[test]
fn an_operator_record_is_listed_by_request_id_and_never_read_back_as_a_tenant_event() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::seeded(dir.path());
    store.append(&event("request-a", "reserved")).unwrap();
    let mut withheld = event("request-w", "reserved");
    withheld.audit_class = OPERATOR_AUDIT_CLASS.into();
    withheld.op = "query.projections".into();
    withheld
        .evidence
        .insert("withheld_count".into(), "3".into());
    let receipt = store.append(&withheld).unwrap();

    let listed = operation_audit_list(
        &store.shard,
        GRAPH,
        TENANT,
        None,
        Some("request-w"),
        None,
        100,
    )
    .unwrap();
    assert_eq!(listed.records.len(), 1);
    assert!(listed.records[0].event_line.contains("|class=operator"));
    assert!(listed.records[0].event_line.contains("withheld_count=3"));
    // The tenant's own read of the same sequence finds nothing.
    let refused = operation_audit_read(&store.shard, GRAPH, TENANT, receipt.seq).unwrap_err();
    assert_eq!(refused, "AUDIT_EVENT_NOT_FOUND");
    // An ordinary event of the same chain still reads back.
    let ordinary = store.append(&event("request-b", "reserved")).unwrap();
    assert!(operation_audit_read(&store.shard, GRAPH, TENANT, ordinary.seq).is_ok());
}
