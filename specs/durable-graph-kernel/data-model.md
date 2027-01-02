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
- **Change** (`MEDULLA-DURABLE-KERNEL-R958.1`): the final rows of one write to one graph, in key order, with what was read. Its stored form is the body. Fields: section "Stored form of a change".
- **Erasure** (`MEDULLA-DURABLE-KERNEL-R958.9`): the rows named, its state, and the list of change id and leaf number, kept in the control store.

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

### Stored form of a change

Rows: `MEDULLA-DURABLE-KERNEL-R958.1`, `MEDULLA-DURABLE-KERNEL-R958.7`, `MEDULLA-DURABLE-KERNEL-R958.9`, `MEDULLA-DURABLE-KERNEL-R958.14`. Head, part, leaf, line, receipt and erasure entry each begin with a format version and the name of the hash. In every hash each field is preceded by its length.

| Record | Key | Fields |
|---|---|---|
| Head | graph incarnation, change id | state (`put`, `prepared`, `counted`), tenant, coordinator and leader term where there are any, number of parts and rows |
| Part | graph incarnation, change id, part number | its leaves in key order, compressed |
| Leaf | place in its part | salt of 16 random bytes; row family; exact store key, for an edge with its ordinal; class; added, replaced, removed or all rows; version that wrote the old row; encoded new row |
| Audit line | graph incarnation, number in the chain | change id, root, number of parts and rows, person id, run, request number, door, purpose, version before and after, committed time, counts of added, replaced and removed rows |
| Line of a refusal | the same chain, or that of the tenant | person id, request number, door, reason code, the graph if the caller may know it, number of equal refusals |
| Receipt | graph incarnation, batch id | salted digest of the request, change id, version, result. An erasure clears salt and result |
| Version entry | graph incarnation, version | change id. Can be built again from the lines |
| Mark | graph incarnation | version up to which the rows stand in the row tables. Each member of a group has its own |

- The server draws the change id anew for each attempt; it is never the batch id of the caller. The incarnation is a random id drawn when a graph is created.
- Root: a leaf is `H(0x00, leaf)`, a node inside a part `H(0x01, left, right)`, and the root `H(0x02, number, rows, root of the part)` over all parts in order. The size of a part is no part of the format. A part that is written again gets new salts.
- Counts by class stand in the body. The line names no row and no class.
- A stored row carries the version that wrote it. With the version entry this leads to its body, and from leaf to leaf to every earlier one.
- First and last key and a filter for each part are not stored. When they come, they lie outside the root and are built again by an erasure.
- The mark is at the end after every transaction of this release. A server that finds another one refuses the store by name. Every reader of a body handles several parts.
- Derived entries are written in the transaction of the change and are no leaves: open items, outbox, projections, source budget, count of writes per day.

### Copies that an erasure clears

Row tables and their indexes, bodies with the one of the removing change, change ids that were put and never counted, outbox and private payloads, receipts and results, change blobs, features, evidence, lineage, content versions, transitions of work items, materialized views and the state of their operators, vectors, text index, checkpoints, prepare records, node history in memory, replicas, replication log, stored segments, and the freed pages of the store file. Anchors of provenance with a digest without salt no longer exist. Backups are named in the answer.

### ChangeMachine

- Row: `MEDULLA-DURABLE-KERNEL-R958`. Only `Durable` is known from the store, through the audit line. The other states live in memory.

| From | Event | To |
|---|---|---|
| none | resolved | Resolved |
| none | cannot be resolved | Refused |
| Resolved | rights and reads stand | Confirmed |
| Resolved | reads changed | Resolved |
| Resolved | right missing, held, or tries used up | Refused |
| Confirmed | check passed and committed | Durable |
| Confirmed | version of the rights moved, or a change before it was refused | Resolved |
| Confirmed | check refused | Refused |
| Confirmed | transaction failed | Failed |
| Durable | shown | Visible |
| Visible | feed moved | Announced |

### ErasureMachine

- Row: `MEDULLA-DURABLE-KERNEL-R958.9`. States: `Requested`, `Removed`, `Cleared`, `Copies`, `Done`, in this order, and `Refused` from `Requested`. `Cleared` begins when the mark has passed the removing change. Persisted state: one field.

## State machine: work-halt

Row: `MEDULLA-DURABLE-KERNEL-R962.1`. Owner: `WorkHaltMachine` in `crates/medulla-jobs/src/work_halt.rs` (planned). One stored field `state` in the jobs store. Each graph shard holds a copy.

| From | Event | To |
|---|---|---|
| `Free` | `raise` | `Raising` |
| `Raising` | `copies_written` | `Held` |
| `Held` | `lift` | `Lifting` |
| `Lifting` | `entries_settled` | `Free` |
| `Lifting` | `raise` | `Raising` |

- Initial: `Free`.
- Terminal: none; a halt can be raised again at any time.
- Refusal: `TRANSITION_REFUSED`; the state stays as it was.
- Illegal pairs: every pair that is not in the table. A `raise` in `Raising` or `Held` is no transition and returns the present record.
