# MEDULLA-ANN-INDEX-QUALITY — Quickstart

Governing plan: [plan.md](plan.md). Each scenario runs one proof from the repository root.

## Run the pooled-scratch and rebuild proofs (R002, R003)

```text
cargo nextest run -p medulla-ann pooled_visited_marks_are_generation_scoped
cargo nextest run -p medulla-graph-core pooled_scratch_preserves_expand_results
cargo nextest run -p medulla-semantic-index-service corrupt_generation_triggers_bounded_audited_rebuild
```

The pooled-scratch scenarios pass when results and order match the unpooled path and concurrent queries keep independent marks. The rebuild scenario passes when a corrupt generation is refused, rebuilt from authoritative state, and then served safely.
