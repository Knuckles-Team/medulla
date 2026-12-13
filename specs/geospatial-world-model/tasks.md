# MEDULLA-GEOSPATIAL tasks

Governing spec: [spec.md](spec.md). Design: [plan.md](plan.md). Rows: [requirements.md](requirements.md).

Producer first: the vocabulary (R001) lands before the shapes (R002).

- [ ] T001 [US1] MEDULLA-GEOSPATIAL-R001 Declare the geospatial vocabulary module (`geospatial-v1.ttl`): asset classes, places of movement, the WGS84 motion record, the geospatial events, their properties, WGS84/SOSA skos mappings, the ethics boundary comment.
- [ ] T002 [US1] MEDULLA-GEOSPATIAL-R001 Register the module in the catalog (`catalog-v1.ttl` import, load order beside the existing vocabulary modules).
- [ ] T003 [US1] MEDULLA-GEOSPATIAL-R001 Land the bound vocabulary tests from [test-spec.md](test-spec.md) and run the core-closed ontology gate checks.
- [ ] T004 [US2] MEDULLA-GEOSPATIAL-R002 Declare the ABox shapes (`geospatial-v1.shapes.ttl`): fix, track, prediction, coverage volume, asset mark, geospatial event and the estimate-kind flag.
- [ ] T005 [US2] MEDULLA-GEOSPATIAL-R002 Land the bound shapes tests from [test-spec.md](test-spec.md).
- [ ] T006 [US1] MEDULLA-GEOSPATIAL-R006.1 model the subsystem in the planned model file, prove `geo/predicates_match_reference_semantics` under the pinned toolchain, and wire the bound test. Bound test: `tests/formal/test_geospatial_predicates.py::test_predicates_match_reference_semantics` (planned).
