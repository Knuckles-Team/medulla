# MEDULLA-DURABLE-KERNEL — Data model

The types below are the durable entities that rows of this spec define or extend. Each lives in the crate shown and has one owner.

## Entities

- **MutationBatch** (`crates/medulla-types`): the sole persistent write envelope. Fields: members, idempotency key, expected versions, actor. One admission decision and one terminal outcome per batch.
- **KvBlockKey** (`crates/medulla-kvcache/src/version.rs`): model id, model revision and token-prefix hash. Equal prefixes give equal keys; a different model revision gives a different key (`MEDULLA-DURABLE-KERNEL-R083.1`).
- **KvPrecision** (`crates/medulla-kvcache/src/precision.rs`): the closed rendition precision `raw`, `q8` or `k2v1-g128`, and `rendition_key(hash, precision)` (`MEDULLA-DURABLE-KERNEL-R083.9.1`).
- **AttentionReport, BlockMass, PromotionPlan, PromoteKnobs** (`crates/medulla-kvcache/src/promote.rs`): the per-session report of attention mass in token order, the plan of blocks to promote and demote, and the predictor knobs. Session state is in memory only and never a stored row (`MEDULLA-DURABLE-KERNEL-R083.9.3`).
- **TaskEnqueue, TaskClaim, TaskAck** (`crates/medulla-work-types/src/task_queue.rs`): the typed durable task-queue model. Bounds: queue name 1 to 128 characters of `[a-z0-9._-]`, payload reference at most 512 bytes, priority 0 to 9, lease 1 000 to 300 000 ms (`MEDULLA-DURABLE-KERNEL-R071`).
- **WorkerRegistration, WorkerRecord** (`crates/medulla-work-types/src/worker_registry.rs`): capacity-bearing worker facts with deterministic register, heartbeat and expiry transitions (`MEDULLA-DURABLE-KERNEL-R074.1`).
- **SchedulerConfig** (`crates/medulla-work-types/src/scheduler_config.rs`): total workers, queue depth, per-lane floors and the worker time-to-live (`MEDULLA-DURABLE-KERNEL-R076.1`).
- **GraphSnapshot, GraphChangeEvent** (`crates/medulla-mutation-types/src/graph_change_feed.rs`): the snapshot with its high-water cursor and the ordered change event with its commit-to-visible timing (`MEDULLA-DURABLE-KERNEL-R043.100.1`).
- **CheckpointContent, CheckpointMemoryRef** (`crates/medulla-work-types/src/run_checkpoint.rs`): the run checkpoint and its memory references (`MEDULLA-DURABLE-KERNEL-R028.1`).
- **RequiredTestModule** (`crates/medulla-types`): a typed category and validated declaration of the test modules a gate must run (`MEDULLA-DURABLE-KERNEL-R011.1`).
- **RunCheckpointRevisionInfo, RunCheckpointList, ForkRunCheckpointRequest, RunCheckpointForked** (`crates/medulla-work-types/src/run_checkpoint.rs`): the revision list entry and the fork request and answer (`MEDULLA-DURABLE-KERNEL-R028.1.4`, `MEDULLA-DURABLE-KERNEL-R028.1.5`).
- **StepEffectRecord** (`crates/medulla-work-types/src/work_item_read.rs`): one journaled step effect keyed `(work_item_id, step_key)` (`MEDULLA-DURABLE-KERNEL-R820.7`).
- **SemanticDelta** (`crates/medulla-store-apply/src/redb_store/crossmodal.rs`): one committed vector row keyed `(graph, node_id, binding)` (`MEDULLA-DURABLE-KERNEL-R891`).
- **StreamAppendOutcome** (`crates/medulla-protocol-types-result-contract/src/result_contract/messaging.rs`): the verdict of a conditional batch append: `appended`, `first_offset`, `next_offset` (`MEDULLA-DURABLE-KERNEL-R899`).
- **ShardMapRecord** (`crates/medulla-raft/src/raft/multi.rs`): the property shard map of a logical graph (`MEDULLA-DURABLE-KERNEL-R892`).
- **Change** (`MEDULLA-DURABLE-KERNEL-R958.1`): the final rows of one write to one graph. Fields: head (graph, door, purpose, principal, run, batch id, counts by kind), leaves in key order, reads (dropped after the commit).
- **Leaf** (`MEDULLA-DURABLE-KERNEL-R958.7`): one row of a change. Fields: salt of 16 random bytes, key, class, kind of change, encoded new row, digest of the old row. An erased leaf keeps its digest only.
- **Body** (`MEDULLA-DURABLE-KERNEL-R958.7`): the stored change, compressed, with a filter over keyed hashes of its keys. The filter is outside the root. Root: `H(0x00, salt, content)` for a leaf, `H(0x01, left, right)` for a node.
- **Audit line** (`MEDULLA-DURABLE-KERNEL-R958.7`, `MEDULLA-DURABLE-KERNEL-R958.8`): principal as an opaque id, run, door, purpose, graph, version before and after, counts by kind, root. A refused change: principal, door, reason code, and the graph if the caller may know it.
- **Reads** (`MEDULLA-DURABLE-KERNEL-R958.4`): row, edges, class, value, range, everything; each also for what was absent.
- **Erasure** (`MEDULLA-DURABLE-KERNEL-R958.9`): the rows named, its state, and the list of body and leaf number that a restore applies.

## Relationships

A MutationBatch commits graph, table, KV and time-series members together or none. An outbox row follows a committed batch and keeps its delivery state on the owning node. A TaskEnqueue becomes a job of the job store, and a TaskClaim leases it to a registered worker. A GraphChangeEvent follows a committed change envelope and never precedes it.

## State machine types

- Rows `MEDULLA-DURABLE-KERNEL-R872`: each machine type stores one state field and exposes one `apply` (or `step`) function that returns `TransitionRefused` for an illegal transition.
- Deleted fields: the dual-truth flags and literals named in the rows (for example `terminal`, `tombstone`, `reclaimed`, `cancel_requested`, `active`, `revoked`, `destination_installed`).

### State machine fields

- `SemanticIndexUpgradeMachine`. States: `Inspect`, `Installing`, `Installed`. Persisted state: `phase` (enum `UpgradePhase`, replacing `destination_installed: bool` at `crates/medulla-h-retrieve/src/semantic_index_runtime/upgrade.rs:132`).

### StorageFaultLatch

- Row: `MEDULLA-DURABLE-KERNEL-R884.1`.
- Fields: path of the store file, time of the first fault. Reports and metrics show the file name only.
- Rule: the latch is set once per process and never cleared. Only a process restart reopens the store.
## Spend ceiling cell

- `CapacityCell` gains `consumed` (settled tokens, monotonic) and a class `spend_tokens`; the cell id is `spend:<workstream key>`.
- `CapacityDenial::CeilingExceeded` carries capacity, consumed, leased and requested.
- Owner: `crates/medulla-mutation-types/src/capacity_lease.rs`; stored by `crates/medulla-resource-store/src/redb_store/capacity_lease.rs`.
- A spend lease names its run through the idempotency key `spend:<run id>`, and the work item names its lease in the metadata key `spend_lease_id`.

### ChangeMachine

- Row: `MEDULLA-DURABLE-KERNEL-R958`. Only `Durable` is known from the store, through the audit line. The other states live in memory.

| From | Event | To |
|---|---|---|
| none | resolved | Resolved |
| none | cannot be resolved | Refused |
| Resolved | rights and reads stand | Confirmed |
| Resolved | reads changed | Resolved |
| Resolved | right missing, held, or fourth conflict | Refused |
| Confirmed | check passed and committed | Durable |
| Confirmed | version of the rights moved, or a change before it was refused | Resolved |
| Confirmed | check refused | Refused |
| Confirmed | transaction failed | Failed |
| Durable | shown | Visible |
| Visible | feed moved | Announced |

### ErasureMachine

- Row: `MEDULLA-DURABLE-KERNEL-R958.9`. States: `Requested`, `Removed`, `Cleared`, `Copies`, `Done`, in this order, and `Refused` from `Requested`. Persisted state: one field.
