# source-authority — Research

## Decision: Authority comes from the typed contract

**Decision.** `SourceAuthority` is detected from the typed `RecordContract` carried by `AttachApproved`. The Turtle path is removed (hard cutover). `medulla-h-admin` gains the `medulla-virtual-graph` dependency, and the governed-ledger harness (`MEDULLA-SRC-AUTH-R003.6`) is built for the served test.

## Decision: where served SourceCoverage lives

**Decision.** The wire reply and its verdict type live in `medulla-identity-types` beside `AuthorityAudit`, which the reply embeds (`medulla-types` cannot see that crate). The handler lives in `medulla-h-query`, whose context holds the request graph's core, the schema sources and the verified carrier; the foreign-source dispatch in `medulla-h-sparql` has none of these. The verdict leaves as its own serializable struct with premises rendered to text; `CoverageResult` and `Premise` stay internal to selection. A source is connected only when it is in the caller's own owner-scoped registry and an approved mapping of the schema sources names it; the request graph is the selection partition and the verified tenant the selection scope. The two limits are the registry knobs `source_coverage.hop_budget` and `source_coverage.max_classes`.
## Decision: the native graph is the individual `vg:NativeGraph`

**Decision.** "Only the native graph may hold `system_of_record`" is checked by naming the native graph as one fixed `vg:SourceConnection` individual, `vg:NativeGraph`, declared in `virtual_graph-v1.ttl`. A `vg:SourceAuthority` row with `vg:recordRole "system_of_record"` must name it as its `vg:authoritativeSource`; a connected source cannot. The native graph's contract and mapping are ordinary data, so every other authority shape applies to its row unchanged. The role sets (`recordRole`, `syncDirection`, `conflictRule`) are closed by `sh:in`. One class has at most one `system_of_record` row per `vg:scopeTenant`.

## Decision: where the served sync proof runs, and how an approver finds the queue

**Decision.** The L3 proof of `SourceSync` runs in `medulla-h-admin`'s served connector-pack harness, not in `medulla-h-graph`: it needs the real signed dispatch, a pack import, source approval and the bounded foreign read, and that harness already hosts them with the full server. The test file sits at `crates/medulla-h-admin-tests/src/connector_pack_served/source_sync.rs`. The router names the write-back queue in `SyncReport.queue_id` next to the queued proposal ids, because an approver must name the queue to approve and release it. A conflict is recorded as a `vg:SyncConflict` node (a `vg:SyncState` subclass carrying `vg:graphDigest`, `vg:sourceDigest` and `vg:conflictRuleApplied`) written inside the sync batch, so a failed batch leaves neither the state nor the conflict.

## Review

- Author: the crate-split spec lane, which re-pointed paths and added row clauses
- Reviewer: independent-review-split-B
- R-1: R012.9 named `Harness`, `pub(in crate::admin)` and `source_sync.rs:187`; the code has `SyncHarness`, `pub(crate)` and line 249. Closed by: MEDULLA-SRC-AUTH-R012.9
- R-2: R012.10 cited `reconcile` at `source_sync.rs:187` and named no Shape; `reconcile` is at line 249. Closed by: MEDULLA-SRC-AUTH-R012.10
