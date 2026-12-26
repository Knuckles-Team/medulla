# Seam: run checkpoint fork

Provider: medulla MEDULLA-DURABLE-KERNEL-R028.1.5
Consumer: arbora ARBORA-A2A-R029
Consumer: meristem MERISTEM-RUN-R025

## Wire shape

`ForkRunCheckpoint` takes `tenant`, `work_item_id`, `run_id`, `context_id`, `revision`, `new_run_id`, `new_context_id` and `idempotency_key` and returns `new_work_item_id`, `forked_from_revision`, revision 1, `payload_digest` and `replayed`. The new item is `ready`, carries `forked_from`, and holds no effect receipt. A state patch is not part of the call: the consumer publishes revision 2 under its own claim.

## Refusal codes

`CHECKPOINT_REVISION_UNKNOWN`, `CHECKPOINT_REVISION_PRUNED`, `FORK_TARGET_EXISTS`. A refused fork writes no row.

## Authoritative types

`ForkRunCheckpointRequest` and `RunCheckpointForked` in `crates/medulla-work-types/src/run_checkpoint.rs`; the code is `fork` in `crates/medulla-work-item-records/src/redb_store/work_item/checkpoint.rs`.

## Test vectors

`tests/adopt_workitem_authenticated_replay.rs` fork vectors: fork of revision 40, replay by key, target conflict, 100 forks leaving 64 retained revisions.
