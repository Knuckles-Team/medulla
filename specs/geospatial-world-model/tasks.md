# MEDULLA-GEOSPATIAL tasks

Governing spec: [spec.md](spec.md). Design: [plan.md](plan.md). Rows: [requirements.md](requirements.md).

Producer first: the vocabulary (R001) lands before the shapes (R002); the
engine rows (R003–R005) land after, each with its bound test.

- [x] T001 [US1] MEDULLA-GEOSPATIAL-R001 Declare the geospatial vocabulary module (`geospatial-v1.ttl`): asset classes, places of movement, the WGS84 motion record, the geospatial events, their properties, WGS84/SOSA skos mappings, the ethics boundary comment.
- [x] T002 [US1] MEDULLA-GEOSPATIAL-R001 Register the module in the catalog (`catalog-v1.ttl` import, load order beside the existing vocabulary modules).
- [x] T003 [US1] MEDULLA-GEOSPATIAL-R001 Land the bound vocabulary tests from [test-spec.md](test-spec.md) and run the core-closed ontology gate checks.
- [x] T004 [US2] MEDULLA-GEOSPATIAL-R002 Declare the ABox shapes (`geospatial-v1.shapes.ttl`): fix, track, prediction, coverage volume, asset mark, geospatial event and the estimate-kind flag.
- [x] T005 [US2] MEDULLA-GEOSPATIAL-R002 Land the bound shapes tests from [test-spec.md](test-spec.md).
- [ ] T006 [US3] MEDULLA-GEOSPATIAL-R003 Implement the spatial query method (native spatial index, bbox/proximity/track/rollup reads, typed refusals, no write on read, as-of replay) with its bound test.
- [ ] T007 [US4] MEDULLA-GEOSPATIAL-R004 Implement entity resolution (source-named marks, evidence-backed `sameAs`, conflict refusal) with its bound test.
- [ ] T008 [US5] MEDULLA-GEOSPATIAL-R005 Implement the retention policy (governed window fact, derived aggregates durable) with its bound test.
- Seam filing (pending; no row of this repo — tracked in [plan.md](plan.md) under "Cross-repo seams"): file the connector mapping contract consumption rows in scion-sdk (live-feed adapter), the seismic and flight connector repos, and the arbora world-query operation rows; link them by ID.
