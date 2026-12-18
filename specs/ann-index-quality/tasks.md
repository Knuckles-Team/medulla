# MEDULLA-ANN-INDEX-QUALITY — Implementation tasks

Governing spec: [spec.md](spec.md). Design: [plan.md](plan.md). Rows: [requirements.md](requirements.md).

- [ ] T001 [US1] MEDULLA-ANN-INDEX-QUALITY-R002 Move `search_layer` and `expand_hops` to worker-scoped pooled scratch with generation marks; prove identical results, independent concurrent marks and zero steady-state visit-container allocation.
- [ ] T002 [US2] MEDULLA-ANN-INDEX-QUALITY-R003 Wire the generation digest check to one bounded rebuild trigger with the `SEMANTIC_INDEX_CORRUPT` refusal and one audit event; prove refuse, rebuild, safe read, and the failed-rebuild refusal.
- [ ] T003 [US1] MEDULLA-ANN-INDEX-QUALITY-R004.1 model the subsystem in the planned model file, prove `ann/metric_axioms` under the pinned toolchain, and wire the bound test. Bound test: `tests/formal/test_metric_axioms.py::test_metric_axioms_hold` (planned).
- [ ] T004 [US1] MEDULLA-ANN-INDEX-QUALITY-R004.2 model the subsystem in the planned model file, prove `ann/quantizer_reconstruction_bound` under the pinned toolchain, and wire the bound test. Bound test: `tests/formal/test_quantizer_bound.py::test_reconstruction_within_declared_bound` (planned).
- [ ] T005 [US3] MEDULLA-ANN-INDEX-QUALITY-R005 Split the `ivfflat` generation build into per-partition tasks on a dedicated bounded pool at the resolved training-thread width; prove identical generations under the fixed seed, the pool width bound, and a failed build leaving the previous generation active.
- [ ] T005 [US1] MEDULLA-ANN-INDEX-QUALITY-R007 Add the `ElementType` option, the half row buffers in the flat and graph indexes, the header tag and the two refusals; prove the f32 equivalence over rounded vectors and the persist round trip.
- [ ] T006 [US1] MEDULLA-ANN-INDEX-QUALITY-R006 Add `widen_query` and call it from both search paths; prove the f32 reference ranking across the nine type pairs and the non-float refusal.
