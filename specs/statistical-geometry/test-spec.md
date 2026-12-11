# MEDULLA-STATISTICAL-GEOMETRY — Test specification

Governing spec: [spec.md](spec.md).

## Row test entries

- `MEDULLA-STATISTICAL-GEOMETRY-R001.1`: planned `tests/retrieval/test_statgeom_cooccurrence.py::test_same_corpus_yields_identical_coordinates` observes that two builds of one corpus produce bit-identical coordinates; planned `tests/retrieval/test_statgeom_cooccurrence.py::test_tiny_corpus_refuses` observes the COCO_GRAPH_TOO_SMALL refusal; the benchmark run against the configured embedder records the ship-bar measurement of the row.
- `MEDULLA-STATISTICAL-GEOMETRY-R001.2`: planned `tests/retrieval/test_statgeom_insertion.py::test_extension_moves_no_existing_coordinate` observes the zero-drift oracle, a maximum absolute delta of 0; planned `tests/retrieval/test_statgeom_insertion.py::test_error_above_bound_refuses` observes the extension-error refusal.
- `MEDULLA-STATISTICAL-GEOMETRY-R001.3`: planned `tests/retrieval/test_statgeom_alignment.py::test_rotation_maps_and_records_fit` observes the stored rotation and its recorded fit quality; planned `tests/retrieval/test_statgeom_alignment.py::test_fit_below_threshold_refuses` observes the threshold refusal.
- `MEDULLA-STATISTICAL-GEOMETRY-R001.4`: planned `tests/retrieval/test_statgeom_shapes.py::test_cyclic_months_fit_the_circle` observes the cyclic fit graph record; planned `tests/retrieval/test_statgeom_shapes.py::test_undeclared_shape_refuses` observes the unsupported-shape refusal.
- `MEDULLA-STATISTICAL-GEOMETRY-R001.5`: planned `tests/retrieval/test_statgeom_ledger.py::test_record_links_claim_and_controls` observes the stored record and its claim links; planned `tests/retrieval/test_statgeom_ledger.py::test_missing_controls_refuse` observes the controls refusal.

## Failure modes

| Row | Invalid input | Missing dependency | Concurrency or race | Partial failure | Retry and idempotency | Timeout or limit | Authz boundary | Upgrade, migration, rollback |
|---|---|---|---|---|---|---|---|---|
| `MEDULLA-STATISTICAL-GEOMETRY-R001.1` | `MEDULLA-STATISTICAL-GEOMETRY-R001.1` | n/a: the builder stands alone on the ingest seam | `MEDULLA-STATISTICAL-GEOMETRY-R001.2` | `MEDULLA-STATISTICAL-GEOMETRY-R001.1` | `MEDULLA-STATISTICAL-GEOMETRY-R001.1` | `MEDULLA-STATISTICAL-GEOMETRY-R001.1` | `MEDULLA-STATISTICAL-GEOMETRY-R001.1` | `MEDULLA-STATISTICAL-GEOMETRY-R001.3` |
| `MEDULLA-STATISTICAL-GEOMETRY-R001.2` | `MEDULLA-STATISTICAL-GEOMETRY-R001.2` | `MEDULLA-STATISTICAL-GEOMETRY-R001.1` | `MEDULLA-STATISTICAL-GEOMETRY-R001.2` | `MEDULLA-STATISTICAL-GEOMETRY-R001.2` | `MEDULLA-STATISTICAL-GEOMETRY-R001.2` | `MEDULLA-STATISTICAL-GEOMETRY-R001.2` | `MEDULLA-STATISTICAL-GEOMETRY-R001.2` | `MEDULLA-STATISTICAL-GEOMETRY-R001.2` |
| `MEDULLA-STATISTICAL-GEOMETRY-R001.3` | `MEDULLA-STATISTICAL-GEOMETRY-R001.3` | n/a: alignment stands alone on the anchor set | n/a: registration is one writer per space, serialized by the index service | `MEDULLA-STATISTICAL-GEOMETRY-R001.3` | `MEDULLA-STATISTICAL-GEOMETRY-R001.3` | `MEDULLA-STATISTICAL-GEOMETRY-R001.3` | `MEDULLA-STATISTICAL-GEOMETRY-R001.3` | `MEDULLA-STATISTICAL-GEOMETRY-R001.3` |
| `MEDULLA-STATISTICAL-GEOMETRY-R001.4` | `MEDULLA-STATISTICAL-GEOMETRY-R001.4` | n/a: the sweep reads the ontologies and the space directly | n/a: the sweep runs once per registration on the served quality path | `MEDULLA-STATISTICAL-GEOMETRY-R001.4` | `MEDULLA-STATISTICAL-GEOMETRY-R001.4` | `MEDULLA-STATISTICAL-GEOMETRY-R001.4` | `MEDULLA-STATISTICAL-GEOMETRY-R001.4` | `MEDULLA-STATISTICAL-GEOMETRY-R001.4` |
| `MEDULLA-STATISTICAL-GEOMETRY-R001.5` | `MEDULLA-STATISTICAL-GEOMETRY-R001.5` | n/a: the record type stands alone | n/a: the evidence write path serializes record writes | `MEDULLA-STATISTICAL-GEOMETRY-R001.5` | `MEDULLA-STATISTICAL-GEOMETRY-R001.5` | `MEDULLA-STATISTICAL-GEOMETRY-R001.5` | `MEDULLA-STATISTICAL-GEOMETRY-R001.5` | n/a: the record type is additive, no migration |
