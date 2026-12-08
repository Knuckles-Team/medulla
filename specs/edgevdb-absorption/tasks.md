# MEDULLA-EDGEVDB-ABSORPTION — Implementation tasks

Governing spec: [spec.md](spec.md). Design: [plan.md](plan.md). Rows: [requirements.md](requirements.md).

Each task line reads `- [ ] T001 [P] [US1] <ID>-R012.4 description`. The task number and the row ID are required. `[P]` marks a task that may run in parallel. Order tasks producer first. Rows land after the current release train completes (plan.md, Cross-repo seams and Decisions); this spec-only change lands no code.

- [ ] T001 [P] [US1] MEDULLA-EDGEVDB-ABSORPTION-R001 Inventory the HNSW construction path, `select_neighbors`, the reverse-link backfill of `insert`, the optional `PrunePolicy`, and the named recall benchmark and bar; record the pre-change baseline (recall@10 at narrow `ef`, recall/latency/footprint trade).
- [ ] T002 [US1] MEDULLA-EDGEVDB-ABSORPTION-R001 Implement diversity-aware neighbor selection with incremental per-node diverse-link accounting and ordered backfill; preserve the ascending-id tie-break; leave `PrunePolicy` and the query path unchanged when inactive.
- [ ] T003 [P] [US1] MEDULLA-EDGEVDB-ABSORPTION-R001 Prove the diversity invariant (`diversity_selection_rejects_redundant_neighbors`) and the recall-bench band against the recorded baseline.
- [ ] T004 [P] [US2] MEDULLA-EDGEVDB-ABSORPTION-R002 Inventory the per-query allocations of the ANN kNN beam and `expand_hops` and the dependency-generation marking precedent; record the allocation baseline.
- [ ] T005 [US2] MEDULLA-EDGEVDB-ABSORPTION-R002 Implement worker-scoped pooled scratch with monotonic generation marking in the ANN kNN beam; prove identical results and ordering.
- [ ] T006 [P] [US2] MEDULLA-EDGEVDB-ABSORPTION-R002 Apply the pooled scratch to `expand_hops`; prove invariance, zero steady-state per-query visit-container allocation, and race-free concurrency.
- [ ] T007 [US3] MEDULLA-EDGEVDB-ABSORPTION-R003 Wire the generation-digest corruption check to the existing bounded audited rebuild (fail-closed, no CRC layer); prove refuse-then-rebuild-then-safe-read and the failed-rebuild negative.
- [ ] T008 [P] [US1] MEDULLA-EDGEVDB-ABSORPTION-R001 Run the named recall benchmark, the program-level do-not-absorb landing scan (spec.md Non-goals), and the applicable quality scanners; record the landing evidence for each row.
