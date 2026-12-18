# Seam: run step effects

Provider: medulla MEDULLA-DURABLE-KERNEL-R820.7
Consumer: meristem MERISTEM-RUN-R027
Consumer: arbora ARBORA-A2A-R028

## Wire shape

`MarkRunStepStarted`, `RecordRunStepReceipt` and `GetRunStepEffects` key a record by `(work_item_id, step_key)` where `step_key` is the 64-hex SHA-256 of the length-prefixed run id, plan digest, step id and attempt group. A receipt carries `result_digest` and an inline `result` of at most 262,144 bytes. A resumed run uses a `Resolved` result, asks the tool reconcile hook for a `Started` key, and refuses as uncertain when no hook exists.

## Refusal codes

`STEP_EFFECT_CONFLICT`, `STEP_EFFECT_NOT_STARTED`, `EFFECT_RESULT_TOO_LARGE`, `STEP_EFFECT_LIMIT_EXCEEDED`, `WORK_ITEM_CLAIM_STALE`, all in `ServerErrorCode`.

## Authoritative types

`StepEffectRecord` and the three request types in `crates/medulla-work-types/src/work_item_read.rs`; the code is `crates/medulla-work-store/src/redb_store/work_item/step_effect.rs`.

## Test vectors

`tests/run_resume_exactly_once.rs`: 1,000 seeded runs killed at four phase boundaries, zero duplicate effects.
