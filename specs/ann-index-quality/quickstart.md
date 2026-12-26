# MEDULLA-ANN-INDEX-QUALITY — Quickstart

Governing plan: [plan.md](plan.md). Each scenario runs one proof from the repository root.

## Run the pooled-scratch and rebuild proofs (R002, R003)

```text
cargo nextest run -p medulla-ann pooled_visited_marks_are_generation_scoped
cargo nextest run -p medulla-graph-core pooled_scratch_preserves_expand_results
cargo nextest run -p medulla-semantic-index-service corrupt_generation_triggers_bounded_audited_rebuild
```

The pooled-scratch scenarios pass when results and order match the unpooled path and concurrent queries keep independent marks. The rebuild scenario passes when a corrupt generation is refused, rebuilt from authoritative state, and then served safely.

## Run the competitive-gap proofs (R008, R009, R010, R011, R012)

```text
cargo bench -p medulla-ann --bench recall_qps
cargo test -p medulla-semantic-index --lib filtered_path_switches_at_the_knob`.
python3 -m pytest tests/test_bench_helix_compare.py -k prefilter_served_gates
cargo test -p medulla-semantic-index --lib`.
cargo test -p medulla-ann --lib simd_and_scalar_orders_are_identical
cargo bench -p medulla-ann --bench recall_qps -- quantized`.
cargo test -p medulla-ann --features disk-index --lib crash_during_build_keeps_previous_generation
cargo bench -p medulla-ann --features disk-index --bench disk_index`.
cargo test -p medulla-handler-retrieve --lib hibernated_graphs_hold_no_index_memory`.
```

Each row passes when its bench receipt or test meets the numbers in its row.
