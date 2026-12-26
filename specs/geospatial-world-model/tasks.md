# MEDULLA-GEOSPATIAL tasks

Governing spec: [spec.md](spec.md). Design: [plan.md](plan.md). Rows: [requirements.md](requirements.md).

Producer first: the vocabulary (R001) lands before the shapes (R002).

- [ ] T001 [US1] MEDULLA-GEOSPATIAL-R001 Declare the geospatial vocabulary module (`geospatial-v1.ttl`): asset classes, places of movement, the WGS84 motion record, the geospatial events, their properties, WGS84/SOSA skos mappings, the ethics boundary comment.
- [ ] T002 [US1] MEDULLA-GEOSPATIAL-R001 Register the module in the catalog (`catalog-v1.ttl` import, load order beside the existing vocabulary modules).
- [ ] T003 [US1] MEDULLA-GEOSPATIAL-R001 Land the bound vocabulary tests from [test-spec.md](test-spec.md) and run the core-closed ontology gate checks.
- [ ] T004 [US2] MEDULLA-GEOSPATIAL-R002 Declare the ABox shapes (`geospatial-v1.shapes.ttl`): fix, track, prediction, coverage volume, asset mark, geospatial event and the estimate-kind flag.
- [ ] T005 [US2] MEDULLA-GEOSPATIAL-R002 Land the bound shapes tests from [test-spec.md](test-spec.md).
- [ ] T006 [US1] MEDULLA-GEOSPATIAL-R006.1 model the subsystem in the planned model file, prove `geo/predicates_match_reference_semantics` under the pinned toolchain, and wire the bound test. Bound test: `tests/formal/test_geospatial_predicates.py::test_predicates_match_reference_semantics` (planned).
  - Files: `crates/medulla-geo/src/predicates.rs`, `crates/medulla-geo/src/geometry.rs`, `crates/medulla-prover/src/lib.rs`, `crates/medulla-method-contract/src/contract/server_error_code.rs`, new: `crates/medulla-prover/src/proof_check.rs` (declared by MEDULLA-FORMAL-VERIFICATION-R001.1), new: `crates/medulla-geo/tests`, new: `crates/medulla-geo/tests/predicates_reference.rs`, new: `crates/medulla-geo/tests/fixtures`, new: `crates/medulla-geo/tests/fixtures/declared_set.json`, new: `tests/formal`, new: `tests/formal/test_geospatial_predicates.py`; the model file `formal/models/geospatial.lean` and the pin `formal/toolchain.toml` are created by this row and by MEDULLA-FORMAL-VERIFICATION-R001.1.
  - Types: n/a: the row adds no production type, the proof is a model file and a fixture. The fixture `declared_set.json` is `{"geometries": [{"id": "g00", "kind": "point|linestring|polygon|multipoint|multilinestring|multipolygon|collection", "wkt": "<WKT>"}], "answers": [{"a": "g00", "b": "g01", "within": false, "intersects": true, "contains": false, "dist_le": {"0": false, "1": true, "2": true, "4": true, "8": true}}]}` with 32 geometries and 1024 ordered pairs.
  - Wire: n/a: the row exposes no method. Wire change: no.
  - Refusal triggers: FORMAL_CHECK_FAILED: the theorem `geo/predicates_match_reference_semantics` does not check against the current model content, or an `answers` entry of the fixture differs from `within`, `intersects`, `contains` or `distance(a, b) <= d` of `crates/medulla-geo/src/predicates.rs` (declared in `crates/medulla-prover/src/proof_check.rs`).
  - Machine: n/a: a theorem check is one run with a verdict and holds no lifecycle.
  - Storage: the model file `formal/models/geospatial.lean` and the fixture `crates/medulla-geo/tests/fixtures/declared_set.json` are repository files. Migration: none, both are new.
  - Flags: no cargo feature; knob `formal.check_timeout_s` default 900, `Fixed` per deployment (declared by MEDULLA-FORMAL-VERIFICATION-R001.1); the CI job `formal-proofs` runs the check.
  - Semantics: concurrency: the check is a pure run over files and holds no lock; idempotency: the same model, fixture and pinned toolchain give the same verdict; durability: the run writes only its verdict file in the job workspace.
  - Limits: the declared geometry set is 32 geometries with integer coordinates in [-16, 16], 1024 ordered pairs, distance bounds d in {0, 1, 2, 4, 8}; one check at most 900 s wall clock and 8 GiB resident memory. Past the wall clock the run fails with `FORMAL_CHECK_FAILED`.
  - Observability: metric `medulla_formal_check_seconds{model}` and log line `formal.check.verdict` with `model`, `theorem` and `verdict` (both declared by MEDULLA-FORMAL-VERIFICATION-R001.1); this row adds no name.
  - Security: the check reads repository files only, holds no tenant data and needs no scope; the fixture holds synthetic geometries only.
  - Out of scope: the toolchain pin and the check runner (MEDULLA-FORMAL-VERIFICATION-R001.1), geodesic and WGS84 distance (the model covers the planar predicates only), and the vocabulary and shapes (MEDULLA-GEOSPATIAL-R001 and R002).
  - Accept: `python3 -m pytest tests/formal/test_geospatial_predicates.py` and `cargo test -p medulla-geo --test predicates_reference`.
  - Docs: `specs/geospatial-world-model/data-model.md`.
