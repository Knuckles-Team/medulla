# MEDULLA-GEOSPATIAL test spec

Governing spec: [spec.md](spec.md).

## Positive tests

- `tests/test_geospatial_ontology.py::test_module_is_registered_in_the_catalog`
  — the module file and its shapes ship, the catalog loads the module, and
  the module map resolves the IRI. Bound: `MEDULLA-GEOSPATIAL-R001`.
- `tests/test_geospatial_ontology.py::test_every_class_exists_with_a_label_and_comment`
  — all twenty classes are declared with a label and a comment. Bound:
  `MEDULLA-GEOSPATIAL-R001`.
- `tests/test_geospatial_ontology.py::test_classes_are_placed_under_the_core_hierarchy`
  — every class carries its asserted core or BFO parent. Bound:
  `MEDULLA-GEOSPATIAL-R001`.
- `tests/test_geospatial_ontology.py::test_coordinates_map_to_wgs84_and_observations_to_sosa`
  — the coordinate properties exact-match WGS84; `Fix` close-matches
  `sosa:Observation`. Bound: `MEDULLA-GEOSPATIAL-R001`.
- `tests/test_geospatial_ontology.py::test_property_domains_and_ranges_hold`
  — every property carries its asserted domain and range. Bound:
  `MEDULLA-GEOSPATIAL-R001`.
- `tests/test_geospatial_ontology.py::test_no_parallel_city_or_weather_model`
  — the module re-declares neither city nor weather classes, and `District`
  and `WeatherEvent` keep exactly one declaring module each. Bound:
  `MEDULLA-GEOSPATIAL-R001`.
- `tests/test_geospatial_ontology.py::test_the_module_never_tracks_a_person`
  — no class subclasses `:Person`, and no property has `:Person` as domain
  or range. Bound: `MEDULLA-GEOSPATIAL-R001`.
- `tests/test_geospatial_shapes.py::test_shapes_target_the_geospatial_classes`
  — every targeted class is a geospatial class; the six record classes are
  targeted. Bound: `MEDULLA-GEOSPATIAL-R002`.
- `tests/test_geospatial_shapes.py::test_a_fix_shape_requires_its_coordinates_and_time`
  — the fix shape's required paths are `geoLatitude`, `geoLongitude` and
  `observedAt`. Bound: `MEDULLA-GEOSPATIAL-R002`.
- `tests/test_geospatial_shapes.py::test_estimate_flag_is_shape_checked_with_three_kinds`
  — `estimateKind` is targeted and allows exactly `observed`, `estimated`,
  `derived`. Bound: `MEDULLA-GEOSPATIAL-R002`.

## Negative and boundary cases

- A class name colliding with an existing core local name is refused by the
  core-closed gate at load time (`test_no_local_name_repeats_across_core_namespaces`).
- A class that reaches no `bfo:0000001` through core classes is refused by
  the core-closed gate (`test_every_core_class_reaches_the_root`).
- A fix shape-valid without `estimateKind` on an estimated geometry is
  refused by the coverage-volume shape.
- A stored Track record with zero fixes breaks the track shape. A feed window with zero fixes derives no Track record.

## Failure modes

| Row | Invalid input | Missing dependency | Concurrency or race | Partial failure | Retry and idempotency | Timeout or limit | Authz boundary | Upgrade, migration, rollback |
|---|---|---|---|---|---|---|---|---|
| `MEDULLA-GEOSPATIAL-R001` | n/a: the module is packaged data with no runtime input | n/a: the core-closed gate fails the build when a parent class is absent | n/a: the catalog loads once at bootstrap | n/a: the catalog load is all or nothing | n/a: reloading the same module yields the same classes | n/a: the module size is fixed by the file | n/a: vocabulary is readable by every tenant | n/a: a vocabulary change ships as a new module version |
| `MEDULLA-GEOSPATIAL-R002` | MEDULLA-GEOSPATIAL-R002 | n/a: the shapes target only classes MEDULLA-GEOSPATIAL-R001 declares | n/a: the write guard runs inside the same commit as the write | n/a: a record that fails validation is not admitted | n/a: re-validating the same record gives the same verdict | n/a: the existing commit budget bounds validation | n/a: the write guard checks the record under the writer's own commit | n/a: a shape change ships as a new module version |
| `MEDULLA-GEOSPATIAL-R006.1` | MEDULLA-GEOSPATIAL-R006.1 (a malformed model or a wrong answer refuses with FORMAL_CHECK_FAILED) | n/a: the theorem has no row dependency and the toolchain pin is checked by its own row | n/a: the check is a pure run over files | n/a: a failed theorem fails the run and nothing partial lands | n/a: the check is deterministic over the model content | MEDULLA-GEOSPATIAL-R006.1 (the 900 s wall clock bound fails the run) | n/a: the check reads repository files and no tenant data | n/a: the model and fixture are new files, so no stored form changes |

## Row test entries

- `MEDULLA-GEOSPATIAL-R006.1`: `tests/formal/test_geospatial_predicates.py::test_predicates_match_reference_semantics` (planned; new: `tests/formal/test_geospatial_predicates.py`; new: `crates/medulla-geo/tests/predicates_reference.rs`) proves the Outcome.
  - Tests: `tests/formal/test_geospatial_predicates.py::test_predicates_match_reference_semantics`, `crates/medulla-geo/tests/predicates_reference.rs::every_answer_of_the_declared_set_matches_the_engine`, `tests/formal/test_geospatial_predicates.py::test_a_planted_relation_error_is_rejected`.
  - Fixture: `declared_set.json` (32 geometries, 1024 pairs) and the model `geospatial.lean`, checked under the pinned toolchain; a planted copy of the model whose `within` accepts a vertex on a hole boundary.
  - Asserts: the theorem checks and the verdict is `ok`; for every one of the 1024 pairs the engine's `within`, `intersects`, `contains` and the five distance bounds equal the fixture answers.
  - Negative: the planted model is rejected with `FORMAL_CHECK_FAILED` and the verdict names the theorem; a fixture answer flipped for one pair makes the Rust test fail naming the pair.
