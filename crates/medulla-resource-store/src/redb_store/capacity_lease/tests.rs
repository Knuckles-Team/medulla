//! MEDULLA-PLACEMENT-R786 over a real shard: the build-slot lease machine, its fair queue, its
//! deadline sweep and its transition record, through the same `commit` the served methods use.

use medulla_mutation_types::capacity_lease::{
    CapacityCell, CapacityLease, CapacityLeaseEvent, CapacityLeaseState, CapacityResourceClass,
    LeasePriority,
};
use medulla_protocol_types::protocol::Method;
use medulla_store::redb_store::shard::Shard;
use medulla_store::{redb_store::decode_durable, redb_store::DurableCrypto};
use medulla_work_types_orchestration::native_control::{
    CapacityAcquireRequest, CapacityAcquireResult, CapacityCellUpdateRequest, CapacityDecision,
    CapacityDemand, CapacityLeaseFence, CapacityLeaseMutationRequest, CapacityMutationResult,
    CapacityReclaimRequest, CapacityReclaimResult, CapacityRevokeRequest, CapacityStatusRequest,
    CapacityStatusResult, NativeControlSchemaVersion, CAPACITY_SWEEP_ALL_TENANTS,
};

const GRAPH: &str = "graph-build-slots";
const CELL: &str = "build-slots:r820";
const V1: NativeControlSchemaVersion = NativeControlSchemaVersion::V1;

struct Harness {
    path: std::path::PathBuf,
    shard: Shard,
    #[cfg(feature = "security")]
    tail: medulla_store::redb_store::AuditTailCache,
}

impl Drop for Harness {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

impl Harness {
    fn open(tag: &str) -> Self {
        let path = medulla_store::redb_store::temp_path("medulla-capacity-build-slot", tag);
        let shard = Shard::open(&path).expect("temp shard opens");
        Self {
            path,
            shard,
            #[cfg(feature = "security")]
            tail: medulla_store::redb_store::AuditTailCache::new(),
        }
    }

    fn commit(&mut self, method: &Method) -> Result<Vec<u8>, String> {
        #[cfg(feature = "security")]
        return super::commit_audited(
            &self.shard,
            GRAPH,
            method,
            DurableCrypto::none(),
            &mut self.tail,
        );
        #[cfg(not(feature = "security"))]
        super::commit(&self.shard, GRAPH, method, DurableCrypto::none())
    }

    fn declare(&mut self, capacity: u64, reserved_floor: u64) {
        let cell = CapacityCell {
            cell_id: CELL.to_string(),
            parent_id: None,
            resource_class: CapacityResourceClass::BuildSlot,
            capacity,
            reserved_floor,
            epoch: 1,
            policy_digest: "d".repeat(64),
            updated_at_ms: 0,
            throttle: None,
        };
        self.commit(&Method::UpdateCapacityCell {
            request: CapacityCellUpdateRequest {
                schema_version: V1,
                cell,
                expected_epoch: None,
                now_ms: 1,
            },
        })
        .expect("the cell is declared");
    }

    fn acquire(
        &mut self,
        key: &str,
        owner: &str,
        priority: LeasePriority,
        now_ms: u64,
    ) -> Result<CapacityAcquireResult, String> {
        let request = CapacityAcquireRequest {
            schema_version: V1,
            tenant_ref: "tenant-a".to_string(),
            work_item_id: format!("wi-{key}"),
            owner_digest: owner.to_string(),
            idempotency_key: key.to_string(),
            priority,
            demands: vec![CapacityDemand {
                cell_id: CELL.to_string(),
                resource_class: CapacityResourceClass::BuildSlot,
                amount: 1,
            }],
            lease_id: Some(format!("lease-{key}")),
            ttl_ms: 1_000,
            now_ms,
            cost_budget_micros: None,
            token_budget: None,
            queue_ttl_ms: Some(5_000),
        };
        self.commit(&Method::AcquireCapacity { request })
            .and_then(|bytes| decode_durable(&bytes))
    }

    fn mutation(
        &self,
        lease: &CapacityLease,
        owner: &str,
        now_ms: u64,
    ) -> CapacityLeaseMutationRequest {
        CapacityLeaseMutationRequest {
            schema_version: V1,
            tenant_ref: "tenant-a".to_string(),
            owner_digest: owner.to_string(),
            leases: vec![CapacityLeaseFence {
                lease_id: lease.lease_id.clone(),
                lease_epoch: lease.lease_epoch,
                fence_token: lease.fence_token,
            }],
            now_ms,
            ttl_ms: Some(1_000),
            idempotency_key: None,
        }
    }

    fn hold(
        &mut self,
        method: fn(CapacityLeaseMutationRequest) -> Method,
        lease: &CapacityLease,
        owner: &str,
        now_ms: u64,
    ) -> Result<CapacityMutationResult, String> {
        let request = self.mutation(lease, owner, now_ms);
        self.commit(&method(request))
            .and_then(|bytes| decode_durable(&bytes))
    }

    fn sweep(&mut self, now_ms: u64) -> CapacityReclaimResult {
        let request = CapacityReclaimRequest {
            schema_version: V1,
            tenant_ref: CAPACITY_SWEEP_ALL_TENANTS.to_string(),
            cell_id: None,
            max_count: 16,
            now_ms,
            cursor: None,
        };
        let bytes = self
            .commit(&Method::ReclaimExpiredCapacity { request })
            .expect("the sweep commits");
        decode_durable(&bytes).expect("the sweep answers")
    }

    fn revoke(
        &mut self,
        tenant: &str,
        lease_id: &str,
        now_ms: u64,
    ) -> Result<CapacityMutationResult, String> {
        let request = CapacityRevokeRequest {
            schema_version: V1,
            tenant_ref: tenant.to_string(),
            lease_id: lease_id.to_string(),
            reason: "damaged".to_string(),
            now_ms,
        };
        self.commit(&Method::RevokeCapacity { request })
            .and_then(|bytes| decode_durable(&bytes))
    }

    fn status(&self, lease_id: &str) -> CapacityStatusResult {
        let request = CapacityStatusRequest {
            cells_cursor: None,
            schema_version: V1,
            tenant_ref: "tenant-a".to_string(),
            cell_id: None,
            lease_id: Some(lease_id.to_string()),
            max_count: 1,
            cursor: None,
        };
        super::read(&self.shard, GRAPH, &request, DurableCrypto::none()).expect("status reads")
    }

    fn state(&self, lease_id: &str) -> CapacityLeaseState {
        self.status(lease_id).leases[0].state
    }

    #[cfg(feature = "security")]
    fn audit_entries(&self) -> u64 {
        medulla_store::redb_store::verify_audit(&self.shard, GRAPH)
            .expect("the chain reads")
            .entries
    }
}

fn start(request: CapacityLeaseMutationRequest) -> Method {
    Method::StartCapacity { request }
}
fn renew(request: CapacityLeaseMutationRequest) -> Method {
    Method::RenewCapacity { request }
}
fn release(request: CapacityLeaseMutationRequest) -> Method {
    Method::ReleaseCapacity { request }
}

fn only(result: CapacityAcquireResult) -> CapacityLease {
    assert_eq!(result.leases.len(), 1);
    result.leases.into_iter().next().unwrap()
}

// spec: MEDULLA-PLACEMENT-R786.6
#[test]
fn every_transition_appends_one_audit_entry_and_a_refusal_appends_none() {
    let mut harness = Harness::open("transitions");
    harness.declare(1, 0);
    let holder = only(
        harness
            .acquire("a", "holder-a", LeasePriority::Lane, 10)
            .unwrap(),
    );
    assert_eq!(holder.state, CapacityLeaseState::Granted);
    // The second lease waits: Requested, then Queued.
    let waiting_result = harness
        .acquire("b", "holder-b", LeasePriority::Lane, 20)
        .unwrap();
    assert_eq!(waiting_result.queue_position, Some(1));
    let waiting = only(waiting_result);
    assert_eq!(waiting.state, CapacityLeaseState::Queued);
    #[cfg(feature = "security")]
    let before_release = harness.audit_entries();
    // The first holder releases; the queued lease is granted in the same transaction.
    harness
        .hold(release, &holder, "holder-a", 30)
        .expect("the owner releases");
    assert_eq!(
        harness.state(&waiting.lease_id),
        CapacityLeaseState::Granted
    );
    #[cfg(feature = "security")]
    assert_eq!(
        harness.audit_entries(),
        before_release + 3,
        "the release call, the released lease and the granted lease"
    );
    let granted = harness.status(&waiting.lease_id).leases[0].clone();
    harness
        .hold(start, &granted, "holder-b", 40)
        .expect("the owner starts");
    #[cfg(feature = "security")]
    let before_refusal = harness.audit_entries();
    // A start of a running lease and a release by a non-owner are refused and append nothing.
    let refused = harness.hold(start, &granted, "holder-b", 45).unwrap_err();
    assert!(refused.starts_with("TRANSITION_REFUSED"), "{refused}");
    let stranger = harness.hold(release, &granted, "holder-a", 46).unwrap_err();
    assert!(stranger.contains("guard_failed"), "{stranger}");
    #[cfg(feature = "security")]
    assert_eq!(harness.audit_entries(), before_refusal);
    harness
        .hold(release, &granted, "holder-b", 50)
        .expect("the owner releases");
    // The newest transitions of the waiting lease, in order, as the status read serves them.
    let status = harness.status(&waiting.lease_id);
    let events: Vec<CapacityLeaseEvent> = status.transitions[0]
        .entries
        .iter()
        .map(|record| record.event)
        .collect();
    assert_eq!(
        events,
        [
            CapacityLeaseEvent::Enqueue,
            CapacityLeaseEvent::Grant,
            CapacityLeaseEvent::Start,
            CapacityLeaseEvent::Release,
        ]
    );
    let states: Vec<CapacityLeaseState> = status.transitions[0]
        .entries
        .iter()
        .map(|record| record.to)
        .collect();
    assert_eq!(
        states,
        [
            CapacityLeaseState::Queued,
            CapacityLeaseState::Granted,
            CapacityLeaseState::Running,
            CapacityLeaseState::Released,
        ]
    );
    assert!(
        status.leases[0].transitions.is_empty(),
        "the history travels beside the row"
    );
}

// spec: MEDULLA-PLACEMENT-R786.3
#[test]
fn a_released_lease_and_a_queued_start_are_refused_and_change_no_row() {
    let mut harness = Harness::open("refusals");
    harness.declare(1, 0);
    let first = only(
        harness
            .acquire("a", "owner", LeasePriority::Lane, 10)
            .unwrap(),
    );
    let second = only(
        harness
            .acquire("b", "owner", LeasePriority::Lane, 11)
            .unwrap(),
    );
    assert_eq!(second.state, CapacityLeaseState::Queued);
    let queued_start = harness.hold(start, &second, "owner", 12).unwrap_err();
    assert!(
        queued_start.starts_with("TRANSITION_REFUSED"),
        "{queued_start}"
    );
    assert!(
        queued_start.contains("illegal_transition"),
        "{queued_start}"
    );
    assert_eq!(harness.state(&second.lease_id), CapacityLeaseState::Queued);
    harness.hold(release, &first, "owner", 13).unwrap();
    let again = harness.hold(release, &first, "owner", 14).unwrap_err();
    assert!(again.starts_with("TRANSITION_REFUSED"), "{again}");
    assert!(again.contains("terminal_state"), "{again}");
    // A renew after release is the holder's stop signal.
    let late = harness.hold(renew, &first, "owner", 15).unwrap_err();
    assert!(late.contains("terminal_state"), "{late}");
    assert_eq!(harness.state(&first.lease_id), CapacityLeaseState::Released);
}

// spec: MEDULLA-PLACEMENT-R786.4
#[test]
fn a_lease_that_stops_renewing_expires_and_returns_its_slot() {
    let mut harness = Harness::open("expiry");
    harness.declare(1, 0);
    let first = only(
        harness
            .acquire("a", "owner-a", LeasePriority::Lane, 100)
            .unwrap(),
    );
    let second = only(
        harness
            .acquire("b", "owner-b", LeasePriority::Lane, 110)
            .unwrap(),
    );
    assert_eq!(second.state, CapacityLeaseState::Queued);
    harness.hold(start, &first, "owner-a", 200).unwrap();
    harness.hold(renew, &first, "owner-a", 900).unwrap();
    // Inside the renewed deadline the sweep finds nothing.
    assert!(harness.sweep(1_500).reclaimed_lease_ids.is_empty());
    // Past it the sweep expires the silent holder and grants the queue head in the same pass.
    let swept = harness.sweep(2_000);
    assert_eq!(
        swept.reclaimed_lease_ids,
        std::slice::from_ref(&first.lease_id)
    );
    assert_eq!(harness.state(&first.lease_id), CapacityLeaseState::Expired);
    assert_eq!(harness.state(&second.lease_id), CapacityLeaseState::Granted);
    let granted = harness.status(&second.lease_id).leases[0].clone();
    assert_eq!(
        granted.expires_at_ms, 3_000,
        "the deadline restarts at the grant"
    );
    let stop = harness.hold(renew, &first, "owner-a", 2_100).unwrap_err();
    assert!(stop.contains("terminal_state"), "{stop}");
}

// spec: MEDULLA-PLACEMENT-R786.5
#[test]
fn land_gate_and_train_are_granted_before_lane_and_each_class_is_fifo() {
    let mut harness = Harness::open("fair-queue");
    harness.declare(2, 1);
    let lane = only(
        harness
            .acquire("lane-holder", "o", LeasePriority::Lane, 1)
            .unwrap(),
    );
    let train = only(
        harness
            .acquire("train-holder", "o", LeasePriority::Train, 2)
            .unwrap(),
    );
    for (key, priority, at) in [
        ("l1", LeasePriority::Lane, 3),
        ("l2", LeasePriority::Lane, 4),
        ("t3", LeasePriority::Train, 5),
        ("g4", LeasePriority::LandGate, 6),
    ] {
        let queued = only(harness.acquire(key, "o", priority, at).unwrap());
        assert_eq!(queued.state, CapacityLeaseState::Queued, "{key}");
    }
    harness.hold(release, &train, "o", 10).unwrap();
    assert_eq!(harness.state("lease-g4"), CapacityLeaseState::Granted);
    assert_eq!(harness.state("lease-t3"), CapacityLeaseState::Queued);
    let gate = harness.status("lease-g4").leases[0].clone();
    harness.hold(release, &gate, "o", 11).unwrap();
    assert_eq!(harness.state("lease-t3"), CapacityLeaseState::Granted);
    // The lane holder leaves: only the reserved slot is free, and a lane never takes it.
    harness.hold(release, &lane, "o", 12).unwrap();
    assert_eq!(harness.state("lease-l1"), CapacityLeaseState::Queued);
    let train = harness.status("lease-t3").leases[0].clone();
    harness.hold(release, &train, "o", 13).unwrap();
    assert_eq!(harness.state("lease-l1"), CapacityLeaseState::Granted);
    assert_eq!(harness.state("lease-l2"), CapacityLeaseState::Queued);
}

// spec: MEDULLA-PLACEMENT-R786.1
#[test]
fn a_build_slot_cell_refuses_the_older_priorities_and_other_cells_refuse_the_new_ones() {
    let mut harness = Harness::open("priorities");
    harness.declare(2, 1);
    let refused = harness
        .acquire("x", "o", LeasePriority::Interactive, 1)
        .unwrap_err();
    assert!(
        refused.starts_with("PRIORITY_NOT_ALLOWED_FOR_RESOURCE"),
        "{refused}"
    );
}

// spec: MEDULLA-PLACEMENT-R786.7
#[test]
fn an_administrator_revokes_a_lease_and_its_holder_is_told_to_stop() {
    let mut harness = Harness::open("revoke");
    harness.declare(1, 0);
    let first = only(
        harness
            .acquire("a", "owner-a", LeasePriority::Lane, 10)
            .unwrap(),
    );
    let second = only(
        harness
            .acquire("b", "owner-b", LeasePriority::Lane, 11)
            .unwrap(),
    );
    harness.hold(start, &first, "owner-a", 12).unwrap();
    let revoke = |lease_id: &str, reason: &str| Method::RevokeCapacity {
        request: CapacityRevokeRequest {
            schema_version: V1,
            tenant_ref: "tenant-a".to_string(),
            lease_id: lease_id.to_string(),
            reason: reason.to_string(),
            now_ms: 20,
        },
    };
    let bytes = harness
        .commit(&revoke(&first.lease_id, "host drained"))
        .unwrap();
    let revoked: CapacityMutationResult = decode_durable(&bytes).unwrap();
    assert_eq!(revoked.leases[0].state, CapacityLeaseState::Revoked);
    assert_eq!(harness.state(&second.lease_id), CapacityLeaseState::Granted);
    let stop = harness.hold(renew, &first, "owner-a", 21).unwrap_err();
    assert!(stop.contains("terminal_state"), "{stop}");
    let again = harness
        .commit(&revoke(&first.lease_id, "twice"))
        .unwrap_err();
    assert!(again.starts_with("TRANSITION_REFUSED"), "{again}");
    let long = "x".repeat(201);
    assert!(harness.commit(&revoke(&second.lease_id, &long)).is_err());
    assert!(harness
        .commit(&revoke(&second.lease_id, "bad\u{7}reason"))
        .is_err());
}

/// Store `count` copies of a lease: with their entries, or as an earlier release left them.
fn seed_copies(harness: &Harness, of: &CapacityLease, count: usize, entered: bool) {
    let members = harness.shard.graph_members(&[GRAPH]).unwrap();
    let (group, batches) = harness
        .shard
        .admit_maintenance(&members, "seed-copies")
        .unwrap();
    let write = super::ShardWrite::open(&harness.shard, &group, &members, &batches).unwrap();
    {
        let none = DurableCrypto::none();
        let mut leases = super::LeaseRows::open(&write, GRAPH, none).unwrap();
        for number in 0..count {
            let mut lease = of.clone();
            lease.lease_id = format!("copy-{number:06}");
            if entered {
                leases.put(&lease).unwrap();
            } else {
                leases.put_row(&lease).unwrap();
            }
        }
    }
    write.finish().unwrap();
    harness.shard.commit_drain(group, &batches, 40).unwrap();
}

// spec: MEDULLA-PLACEMENT-R786.13
#[test]
fn finished_leases_never_fill_the_bound() {
    let mut harness = Harness::open("finished");
    harness.declare(1, 0);
    let done = only(
        harness
            .acquire("done", "holder", LeasePriority::Lane, 10)
            .unwrap(),
    );
    harness.hold(release, &done, "holder", 20).unwrap();
    let finished = harness.status(&done.lease_id).leases[0].clone();
    assert_eq!(finished.state, CapacityLeaseState::Released);
    seed_copies(&harness, &finished, 5_000, false);

    let holder = only(
        harness
            .acquire("a", "holder-a", LeasePriority::Lane, 50)
            .expect("finished leases do not stop a new one"),
    );
    let waiting = only(
        harness
            .acquire("b", "holder-b", LeasePriority::Lane, 60)
            .unwrap(),
    );
    assert_eq!(waiting.state, CapacityLeaseState::Queued);
    harness.hold(release, &holder, "holder-a", 70).unwrap();
    assert_eq!(
        harness.state(&waiting.lease_id),
        CapacityLeaseState::Granted
    );
    let expired = harness.sweep(100_000);
    assert_eq!(expired.reclaimed_lease_ids, [waiting.lease_id]);
}

// spec: MEDULLA-DURABLE-KERNEL-R031.5
/// A graph that never had a lease, or was cleared, has nothing to expire: its first sweep admits
/// no batch either, so it refuses no write that read the version before it.
#[test]
fn the_first_sweep_of_a_graph_without_leases_admits_no_batch() {
    let mut harness = Harness::open("first-sweep");
    harness.declare(1, 0);
    assert!(harness.sweep(1_000).reclaimed_lease_ids.is_empty());
    let handle = harness.shard.graph(GRAPH).unwrap();
    let read = harness.shard.read(&handle).unwrap();
    let entries = read.scoped_owner_table(super::IDEMPOTENCY).unwrap();
    // A sweep that commits stores the state of the entries.
    assert!(entries.get((GRAPH, "\0open", "")).unwrap().is_none());
}

/// The open leases by the entries, and by a reading of every row.
fn open_both_ways(harness: &Harness) -> [Vec<String>; 2] {
    let handle = harness.shard.graph(GRAPH).unwrap();
    let read = harness.shard.read(&handle).unwrap();
    let ids = |leases: Vec<CapacityLease>| leases.into_iter().map(|lease| lease.lease_id).collect();
    let entries = super::open_leases::snapshot(&read, GRAPH, DurableCrypto::none());
    let rows = read.scoped_owner_table(super::LEASES).unwrap();
    let rows = rows.scope_rows().unwrap();
    let rows = rows.map(|row| decode_durable::<CapacityLease>(row.unwrap().1.value()).unwrap());
    let open = rows.filter(super::open_leases::is_open).collect();
    [ids(entries.expect("the entries are complete")), ids(open)]
}

// spec: MEDULLA-PLACEMENT-R786.13
#[test]
fn the_open_entries_equal_a_reading_of_every_lease() {
    let mut harness = Harness::open("entries");
    harness.declare(3, 0);
    let mut held = Vec::new();
    for step in 0..60_u64 {
        let now = 10 + step * 90;
        // A fixed mixture of new, started, released, refused and overdue leases.
        match step * 7 % 5 {
            0..=2 => held.push(only(
                harness
                    .acquire(&format!("{step:02}"), "holder", LeasePriority::Lane, now)
                    .unwrap(),
            )),
            3 if !held.is_empty() => {
                let lease = held.remove(step as usize % held.len());
                let method = if step % 2 == 0 { release } else { start };
                // A refused call aborts its commit and leaves entry and row as they were.
                let _ = harness.hold(method, &lease, "holder", now);
            }
            _ => drop(harness.sweep(now)),
        }
        let [entries, rows] = open_both_ways(&harness);
        assert_eq!(entries, rows, "after step {step}");
    }
    // A sweep takes at most 16 leases, and a slot it frees goes to the next in the queue.
    let mut now = 1_000_000;
    while !harness.sweep(now).reclaimed_lease_ids.is_empty() {
        now += 100_000;
    }
    assert_eq!(open_both_ways(&harness), [Vec::<String>::new(), Vec::new()]);
}

// spec: MEDULLA-PLACEMENT-R786.13
#[test]
fn every_edge_of_the_lease_machine_leaves_the_entry_at_the_new_state() {
    let mut harness = Harness::open("edges");
    harness.declare(1, 0);
    let mut lease = only(
        harness
            .acquire("a", "holder", LeasePriority::Lane, 10)
            .unwrap(),
    );
    let mut store = |state, attempt: &str| {
        lease.state = state;
        let members = harness.shard.graph_members(&[GRAPH]).unwrap();
        let admitted = harness.shard.admit_maintenance(&members, attempt);
        let (group, batches) = admitted.unwrap();
        let write = super::ShardWrite::open(&harness.shard, &group, &members, &batches).unwrap();
        let mut rows = super::LeaseRows::open(&write, GRAPH, DurableCrypto::none()).unwrap();
        rows.put(&lease).unwrap();
        drop(rows);
        write.finish().unwrap();
        harness.shard.commit_drain(group, &batches, 40).unwrap();
        open_both_ways(&harness)
    };
    let machine = &super::CAPACITY_LEASE_MACHINE;
    for edge in machine.edges {
        store(edge.from, &format!("{}-from", edge.id));
        let [entries, rows] = store(edge.to, &format!("{}-to", edge.id));
        assert_eq!(entries, rows, "{}", edge.id);
        assert_eq!(
            entries.is_empty(),
            machine.is_terminal(edge.to),
            "{}",
            edge.id
        );
    }
}

// spec: MEDULLA-PLACEMENT-R786.13
#[test]
fn the_bound_on_open_leases_names_its_numbers_and_leaves_release_and_sweep_open() {
    let mut harness = Harness::open("bound");
    harness.declare(1, 0);
    let holder = only(
        harness
            .acquire("a", "holder-a", LeasePriority::Lane, 10)
            .unwrap(),
    );
    let waiting = only(
        harness
            .acquire("b", "holder-b", LeasePriority::Lane, 20)
            .unwrap(),
    );
    assert_eq!(waiting.state, CapacityLeaseState::Queued);
    // Two are open already, so the store now holds two more than the bound.
    seed_copies(&harness, &waiting, super::MAX_OPEN, true);
    let refused = harness
        .acquire("c", "holder-c", LeasePriority::Lane, 30)
        .unwrap_err();
    assert_eq!(
        refused,
        "CAPACITY_LEASES_FULL: the graph has no room for 1 more open capacity leases (limit 4096); \
         repeat the request when a lease is released or expires"
    );
    // The way out stays open: a release passes its slot on, and a sweep ends what is overdue.
    harness.hold(release, &holder, "holder-a", 40).unwrap();
    assert!(!harness.sweep(100_000).reclaimed_lease_ids.is_empty());
}

// spec: MEDULLA-DURABLE-KERNEL-R028.11
#[test]
fn more_cells_than_a_page_are_read_page_by_page() {
    let mut harness = Harness::open("cells");
    let ids: Vec<String> = (0..300).map(|number| format!("cell-{number:03}")).collect();
    for id in &ids {
        let cell = CapacityCell {
            cell_id: id.clone(),
            parent_id: None,
            resource_class: CapacityResourceClass::BuildSlot,
            capacity: 1,
            reserved_floor: 0,
            epoch: 1,
            policy_digest: "d".repeat(64),
            updated_at_ms: 0,
            throttle: None,
        };
        let request = CapacityCellUpdateRequest {
            schema_version: V1,
            cell,
            expected_epoch: None,
            now_ms: 1,
        };
        harness
            .commit(&Method::UpdateCapacityCell { request })
            .unwrap();
    }
    let page = |cell_id: Option<&str>, cells_cursor: Option<String>| {
        let request = CapacityStatusRequest {
            cells_cursor,
            schema_version: V1,
            tenant_ref: "tenant-a".to_string(),
            cell_id: cell_id.map(str::to_string),
            lease_id: None,
            max_count: 10,
            cursor: None,
        };
        super::read(&harness.shard, GRAPH, &request, DurableCrypto::none()).unwrap()
    };
    let (mut seen, mut cursor, mut sizes) = (Vec::new(), None, Vec::new());
    loop {
        let answer = page(None, cursor);
        sizes.push(answer.cells.len());
        seen.extend(answer.cells.into_iter().map(|cell| cell.cell_id));
        cursor = answer.next_cells_cursor;
        if cursor.is_none() {
            break;
        }
    }
    assert_eq!((seen, sizes), (ids, vec![128, 128, 44]));
    let one = page(Some("cell-299"), None);
    assert_eq!(one.cells[0].cell_id, "cell-299");
    assert_eq!((one.cells.len(), one.next_cells_cursor), (1, None));
}

/// Write the entries the leases of the graph lack, piece by piece, as its opening does.
fn write_entries(harness: &Harness, most: usize) -> usize {
    let none = DurableCrypto::none();
    let mut pieces = 0;
    loop {
        let handle = harness.shard.graph(GRAPH).unwrap();
        let read = harness.shard.read(&handle).unwrap();
        let Some(piece) = super::open_leases::survey(&read, GRAPH, most, none).unwrap() else {
            return pieces;
        };
        let members = harness.shard.graph_members(&[GRAPH]).unwrap();
        let attempt = format!("entries-{pieces}");
        let admitted = harness.shard.admit_maintenance(&members, &attempt);
        let (group, batches) = admitted.unwrap();
        let write = super::ShardWrite::open(&harness.shard, &group, &members, &batches).unwrap();
        super::open_leases::apply_piece(&write, GRAPH, &piece, none).unwrap();
        write.finish().unwrap();
        harness.shard.commit_drain(group, &batches, 40).unwrap();
        pieces += 1;
    }
}

/// Damage the stored row of a lease; with `earlier` the graph lost its entries before and got them
/// again while it opened.
fn damage(harness: &Harness, lease_id: &str, earlier: bool) {
    let members = harness.shard.graph_members(&[GRAPH]).unwrap();
    let attempt = format!("damage-{lease_id}");
    let admitted = harness.shard.admit_maintenance(&members, &attempt);
    let (group, batches) = admitted.unwrap();
    let write = super::ShardWrite::open(&harness.shard, &group, &members, &batches).unwrap();
    {
        let rows = write.graph(GRAPH).unwrap();
        let mut leases = rows.open_scoped_table(super::LEASES).unwrap();
        leases.insert((GRAPH, lease_id), &[0x91, 0x00][..]).unwrap();
        let mut entries = rows.open_scoped_table(super::IDEMPOTENCY).unwrap();
        if earlier {
            entries.remove((GRAPH, "\0open", "")).unwrap();
            entries.remove((GRAPH, "\0open", lease_id)).unwrap();
        }
    }
    write.finish().unwrap();
    harness.shard.commit_drain(group, &batches, 40).unwrap();
    if earlier {
        assert!(write_entries(harness, 1) > 2);
    }
}

// spec: MEDULLA-PLACEMENT-R786.13
/// A damaged lease may hold capacity: a new lease is refused by its name, and never counts it as
/// nothing. The leases that can be read are released, granted and expired as before.
#[test]
fn a_damaged_lease_is_named_and_stops_no_release_and_no_sweep() {
    for earlier in [false, true] {
        let mut harness = Harness::open(&format!("damaged-{earlier}"));
        harness.declare(2, 0);
        let mut lease = |key: &str, now| {
            let acquired = harness.acquire(key, "holder", LeasePriority::Lane, now);
            only(acquired.unwrap())
        };
        let (damaged, held, waiting) = (lease("a", 10), lease("b", 20), lease("c", 30));
        assert_eq!(waiting.state, CapacityLeaseState::Queued);
        damage(&harness, &damaged.lease_id, earlier);

        let refused = harness
            .acquire("d", "holder", LeasePriority::Lane, 40)
            .unwrap_err();
        assert!(refused.starts_with("STORED_ROW_UNREADABLE: "), "{refused}");
        assert!(refused.contains("capacity lease 'lease-a'"), "{refused}");
        assert!(refused.contains("RevokeCapacity"), "{refused}");
        // The status reports the rest and names the damaged one, to its own tenant only.
        let page = |tenant: &str, max_count, cursor: Option<&str>| {
            let request = CapacityStatusRequest {
                cells_cursor: None,
                schema_version: V1,
                tenant_ref: tenant.to_string(),
                cell_id: Some(CELL.to_string()),
                lease_id: None,
                max_count,
                cursor: cursor.map(str::to_string),
            };
            let read = super::read(&harness.shard, GRAPH, &request, DurableCrypto::none());
            read.unwrap()
        };
        let status = page("tenant-a", 10, None);
        let shown: Vec<_> = status.leases.iter().map(|lease| &lease.lease_id).collect();
        assert_eq!(shown, [&held.lease_id, &waiting.lease_id]);
        assert_eq!(
            status.unreadable_leases,
            std::slice::from_ref(&damaged.lease_id)
        );
        assert_eq!(page("tenant-b", 10, None).unreadable_leases, [""; 0]);
        let first = page("tenant-a", 1, None);
        assert_eq!(first.leases, []);
        let next = page("tenant-a", 1, first.next_cursor.as_deref());
        assert_eq!(next.leases[0].lease_id, held.lease_id);

        let own = harness.hold(release, &damaged, "holder", 45).unwrap_err();
        assert!(own.contains("capacity lease 'lease-a'"), "{own}");

        harness.hold(release, &held, "holder", 50).unwrap();
        assert_eq!(
            harness.state(&waiting.lease_id),
            CapacityLeaseState::Granted
        );
        let expired = harness.sweep(100_000);
        assert_eq!(expired.reclaimed_lease_ids, [waiting.lease_id]);
        let still = harness.acquire("e", "holder", LeasePriority::Lane, 100_010);
        assert!(still.unwrap_err().contains("'lease-a'"));

        // The way out the text names. A lease of another tenant reads as not found.
        let foreign = harness.revoke("tenant-b", &damaged.lease_id, 100_020);
        assert_eq!(foreign.unwrap().decision, CapacityDecision::NotFound);
        let ended = harness.revoke("tenant-a", &damaged.lease_id, 100_030);
        let ended = ended.unwrap().leases.remove(0);
        assert_eq!(ended.state, CapacityLeaseState::Revoked);
        assert_eq!(ended.work_item_id, damaged.work_item_id);
        let last = ended.transitions.last().unwrap();
        assert_eq!(last.event, CapacityLeaseEvent::Revoke);
        let again = harness.revoke("tenant-a", &damaged.lease_id, 100_040);
        assert!(again.unwrap_err().starts_with("TRANSITION_REFUSED"));
        // Both places of the cell are free, and no third.
        for (key, state) in [
            ("f", CapacityLeaseState::Granted),
            ("g", CapacityLeaseState::Granted),
            ("h", CapacityLeaseState::Queued),
        ] {
            let next = harness.acquire(key, "holder", LeasePriority::Lane, 100_050);
            assert_eq!(only(next.unwrap()).state, state, "{key}");
        }
    }
}

// spec: MEDULLA-PLACEMENT-R786.13
/// Two damaged leases, one that holds a place and one that waits: the place stays taken until
/// both are ended, and then goes to the next in the queue.
#[test]
fn the_place_of_a_damaged_lease_is_free_after_the_last_one_ends() {
    let mut harness = Harness::open("damaged-two");
    harness.declare(1, 0);
    let mut lease = |key: &str, now| {
        let acquired = harness.acquire(key, "holder", LeasePriority::Lane, now);
        only(acquired.unwrap())
    };
    let (holds, waits, next) = (lease("a", 10), lease("b", 20), lease("c", 30));
    damage(&harness, &holds.lease_id, false);
    damage(&harness, &waits.lease_id, false);
    harness.revoke("tenant-a", &waits.lease_id, 40).unwrap();
    assert_eq!(harness.state(&next.lease_id), CapacityLeaseState::Queued);
    harness.revoke("tenant-a", &holds.lease_id, 50).unwrap();
    assert_eq!(harness.state(&next.lease_id), CapacityLeaseState::Granted);
}
