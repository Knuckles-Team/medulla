# MEDULLA-ANN-INDEX-QUALITY — Implementation tasks

Governing spec: [spec.md](spec.md). Design: [plan.md](plan.md). Rows: [requirements.md](requirements.md).

- [ ] T001 [US1] MEDULLA-ANN-INDEX-QUALITY-R002 Move `search_layer` and `expand_hops` to worker-scoped pooled scratch with generation marks; prove identical results, independent concurrent marks and zero steady-state visit-container allocation.
- [ ] T002 [US2] MEDULLA-ANN-INDEX-QUALITY-R003 Wire the generation digest check to the existing bounded rebuild with the `SEMANTIC_INDEX_CORRUPT` refusal and one audit event; prove refuse, rebuild, safe read, and the failed-rebuild refusal.
