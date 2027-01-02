# Seam: Usage counts of each run

Seam between the session usage read of the engine and `usage.read` of arbora. Owner row: `MEDULLA-ORCH-VOCAB-R826`.

Provider: medulla MEDULLA-ORCH-VOCAB-R826
Consumer: arbora ARBORA-OPS-R024.3.4

## Wire shape

The session usage result gains `turns`, one record for each committed run of the context with `run_id`, `turn_index` and `counts`.

## Refusal codes

- `ACCESS_DENIED` for a context of another person.

## Authoritative types

- The usage types of the engine.

## Test vectors

- `crates/medulla-server-served-handler-tests/src/split_tests/medulla_h_jobs_session_usage_tests.rs::each_run_keeps_its_own_counts` (planned).
