# MEDULLA-EDGEVDB-ABSORPTION — Quickstart

Governing plan: [plan.md](plan.md). Each scenario runs one proof from the repository root.

## Run the HNSW construction-diversity proof (R001)

The construction-diversity row is proven by the named recall benchmark and its bound unit test:

```text
cargo bench -p medulla-ann --bench recall
cargo nextest run -p medulla-ann diversity_selection_rejects_redundant_neighbors
```

The scenario builds an index with diversity-aware neighbor selection and passes when recall@10 at narrow `ef` meets or exceeds the existing bar (>= 0.95 against brute force) with a measured improvement over the recorded baseline, and the diversity-invariant unit test passes.

## Run the pooled-scratch and rebuild proofs (R002, R003)

```text
cargo nextest run -p medulla-ann pooled_visited_marks_are_generation_scoped
cargo nextest run -p medulla-graph-core pooled_scratch_preserves_expand_results
cargo nextest run -p medulla-ann-codes corrupt_generation_triggers_bounded_audited_rebuild
```

The pooled-scratch scenarios pass when results and ordering are identical to the pre-change path, the steady-state hot path allocates no visit container per query, and concurrent queries keep independent generation-scoped marks. The rebuild scenario passes when a corrupt derived-index generation is refused from serving, a bounded audited rebuild re-derives it from authoritative shard state, and reads are safe after materialization.
