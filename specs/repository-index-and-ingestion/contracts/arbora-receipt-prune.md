# Seam: the engine bounds its own stage receipts and arbora prunes earlier

Provider: medulla MEDULLA-REPO-INGEST-R006.1.1
Consumer: arbora ARBORA-OPS-R886

The engine retains `StageReceipt` nodes for the knob `ingest.receipt_retention` (default 2592000 s, range [86400, 31536000]) and prunes older ones itself, so the throughput measure of `MEDULLA-REPO-INGEST-R006.1` never scans an unbounded set. The scheduled maintenance operation of `ARBORA-OPS-R886` prunes the same nodes at 7 days. The two bounds are independent: the arbora prune runs earlier and stays as is; the engine bound holds when it does not run.

## Wire shape

None. The prune adds no served method, request field or result field. It removes `:StageReceipt` nodes of the verified tenant through one `BatchUpdate` of `remove_node` operations, at most 10000 per sweep and at most one sweep per 3600000 ms per process.

## Refusal codes

None. A failed prune is logged as `ingest_throughput.receipts_prune_failed`, never fails the ack, and the next sweep retries.

## Authoritative types

- `crates/medulla-handler-ingest/src/ingest_throughput.rs` (`prune_receipts`, `PruneReport`)
- the knob table of `specs/public-engine-contract-and-release/contracts/knob-table.md` (`ingest.receipt_retention`)

## Test vectors

- `crates/medulla-handler-ingest/src/ingest_throughput.rs::tests::prune_removes_only_receipts_older_than_retention` (planned)
- `tests/test_ingest_throughput_served.py::test_receipts_older_than_retention_are_pruned_and_the_window_is_unchanged` (planned)

## Owner rows

- medulla: MEDULLA-REPO-INGEST-R006.1.1 (the 30-day engine prune).
- arbora: ARBORA-OPS-R886 (the 7-day scheduled prune; unchanged).
