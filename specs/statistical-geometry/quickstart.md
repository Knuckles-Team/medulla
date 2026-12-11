# MEDULLA-STATISTICAL-GEOMETRY — Quickstart

Governing spec: [spec.md](spec.md). This lane files the spec; the commands
below are the proofs the implementation lanes run.

## Scenario: coordinates without a model

1. Build one corpus twice and assert the coordinate sets are bit-identical:
   `pytest tests/retrieval/test_statgeom_cooccurrence.py -v`.
2. Build a corpus below the graph floor and assert the refusal:
   `pytest tests/retrieval/test_statgeom_cooccurrence.py::test_tiny_corpus_refuses -v`.
3. Run the ship-bar benchmark against the configured embedder on the fixed
   public corpus: `uv run python scripts/bench_gate.py` records the
   `statgeom/build_5k` key; below the bar the feature stays off.

## Scenario: growth without drift

4. Insert one document after the first build and assert every existing
   coordinate keeps its exact value: `pytest tests/retrieval/test_statgeom_insertion.py -v`.
5. Force an extension error above the bound and assert the refusal:
   `pytest tests/retrieval/test_statgeom_insertion.py::test_error_above_bound_refuses -v`.

## Scenario: switching embedders

6. Register a second embedder above the anchor floor and assert the stored
   rotation and fit quality: `pytest tests/retrieval/test_statgeom_alignment.py -v`.
7. Register below the fit threshold and assert the refusal:
   `pytest tests/retrieval/test_statgeom_alignment.py::test_fit_below_threshold_refuses -v`.

## Scenario: shapes and falsification

8. Sweep the declared shapes of one space and assert the graph records:
   `pytest tests/retrieval/test_statgeom_shapes.py -v`.
9. Write one ledger record with controls and one without:
   `pytest tests/retrieval/test_statgeom_ledger.py -v` — the first stores
   with its claim links, the second refuses.
