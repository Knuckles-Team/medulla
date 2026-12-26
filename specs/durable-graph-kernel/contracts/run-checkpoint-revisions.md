# Seam: run checkpoint revisions

Provider: medulla MEDULLA-DURABLE-KERNEL-R028.1.4
Consumer: arbora ARBORA-A2A-R028

## Wire shape

`GetRunCheckpoint` takes an optional `revision`; absent means the head read with its fence rule. `ListRunCheckpoints` takes `tenant`, `work_item_id`, `run_id`, `context_id` and `limit` (1 to 64) and returns `head_revision` and a newest-first list of `revision`, `payload_digest`, `phase`, `size_bytes`, `published_at_ms` and `lease_epoch`. Both need scope `work:read`, the item tenant and the run owner; a foreign caller gets the empty answer. A delta publish (`base_revision` and `delta`, MEDULLA-DURABLE-KERNEL-R028.1.7) stores a folded full revision, so these reads never see a delta.

## Refusal codes

`CHECKPOINT_REVISION_UNKNOWN`, `CHECKPOINT_REVISION_PRUNED`, `CHECKPOINT_LIST_LIMIT_EXCEEDED`, `CHECKPOINT_STALE_REVISION`, `CHECKPOINT_DELTA_INVALID`, all declared in `ServerErrorCode`. A refused call changes nothing.

## Authoritative types

`GetRunCheckpointRequest`, `ListRunCheckpointsRequest`, `RunCheckpointRevisionInfo` and `RunCheckpointList` in `crates/medulla-work-types/src/run_checkpoint.rs`. The read code is `crates/medulla-work-item-records/src/redb_store/work_item/checkpoint.rs`.

## Test vectors

The L3 vectors of `tests/adopt_workitem_authenticated_replay.rs` (list and read by revision over a 70-revision run: revisions 7 to 70 retained, 71 unknown, 6 pruned).
