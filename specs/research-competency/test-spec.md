# MEDULLA-CQ-RESEARCH test spec

Every row of `requirements.md` has bound tests at the tiers below. L1 unit, L2 RDF/fixture,
L3 served (python), L4 client-level. A test is bound with `mark.spec("ID")` or
`// spec: ID`. Expected proofs are listed per row. Files marked (planned) land with the
implementation of their row.

## Vocabulary and shapes

- `MEDULLA-CQ-RESEARCH-R001.1`: `crates/medulla-rdf/tests/research_declarations.rs::research_terms_are_declared_once` (planned) (L2): proves every new IRI is declared once in `research-v1.ttl` (planned) and that `:Document`, `:cites`, `:ResearchPaper` and `:formalizes` are not redeclared.
- `MEDULLA-CQ-RESEARCH-R001.2`: `crates/medulla-rdf/tests/research_shapes.rs::each_discipline_violation_is_refused_with_its_code` (planned) (L2): proves one fixture per violation (`RESEARCH_CLAIM_UNSOURCED`, `RESEARCH_STATUS_OPEN_SET`, `RESEARCH_EXCLUDED_UNLINKED`, `RESEARCH_UNREPLICATED_UNTESTED`, `RESEARCH_LAYER_MISMATCH`, `RESEARCH_INTERPRETIVE_VERIFIED`) is refused with its code.
- `MEDULLA-CQ-RESEARCH-R001.2`: `crates/medulla-rdf/tests/research_shapes.rs::a_compliant_corpus_passes_every_shape` (planned) (L2): proves the compliant fixture admits every statement.
- `MEDULLA-CQ-RESEARCH-R001.3`: `crates/medulla-rdf/tests/research_declarations.rs::the_bootstrap_load_lists_every_research_iri_once` (planned) (L2): proves the bootstrap entry loads the file and the load lists each IRI once.

## Report model

- `MEDULLA-CQ-RESEARCH-R002.1`: crates/medulla-source-types/src/research_report.rs::tests::a_valid_report_builds_and_round_trips_the_wire_encoding` (planned) (L1): proves a valid report builds and round-trips.
- `MEDULLA-CQ-RESEARCH-R002.1`: crates/medulla-source-types/src/research_report.rs::tests::a_row_without_quote_or_span_is_refused` (planned) (L1): proves the source-less row refusal.
- `MEDULLA-CQ-RESEARCH-R002.2`: crates/medulla-source-types/src/research_report.rs::tests::assembly_is_byte_for_byte_deterministic_over_recorded_rows` (planned) (L1): proves the assembly is deterministic.

## Served method and abstentions

- `MEDULLA-CQ-RESEARCH-R003`: `tests/research_competency/test_competency_served.py::test_question_served` (planned) (L3): proves the table-driven run answers all five kinds from ingested facts.
- `MEDULLA-CQ-RESEARCH-R004`: `crates/medulla-h-sparql/tests/research_abstentions.rs::one_report_per_abstention_kind` (planned) (L2): proves one report per abstention kind and the name sets match the engine reasons.
- `MEDULLA-CQ-RESEARCH-R004`: `tests/research_competency/test_competency_served.py::test_engine_refusal_abstains_without_fallback` (planned) (L3): proves a refusing claims path yields `EngineUnavailable` and no invented rows.

## Authority and fixtures

- `MEDULLA-CQ-RESEARCH-R005`: `crates/medulla-rdf/tests/source_authority_fixture.rs::research_seed_passes_shape` (L2): proves the seed passes the registered shapes.
- `MEDULLA-CQ-RESEARCH-R005`: `tests/federated/test_source_coverage_served.py::research_concept_selects_literature_source` (L3): proves the served verdict names the rank-1 literature source.
- `MEDULLA-CQ-RESEARCH-R006`: `crates/medulla-rdf/tests/research_query_fixtures.rs::every_fixture_parses_and_names_no_connector` (planned) (L2): proves each fixture parses and names no connector.

## Acceptance and journey

- `MEDULLA-CQ-RESEARCH-R007`: `tests/research_competency/test_competency_served.py::test_status_report_cites_quote_and_span` (planned) (L3): proves the exit-gate report carries quote, span, status and next test per row.
- `MEDULLA-CQ-RESEARCH-R007`: `tests/research_competency/test_competency_client.py::test_exit_gate_question_over_client` (planned) (L4): proves the client path returns the same report.
- `MEDULLA-CQ-RESEARCH-R008`: `tests/research_competency/test_competency_served.py::test_machine_checked_projection_matches_proven_claims` (planned) (L3): proves the projection equals the served `ProvenClaims` answer.
- `MEDULLA-CQ-RESEARCH-R009`: `tests/research_competency/test_competency_served.py::research_journey` (planned) (L3): proves the ingest → claims → receipts → five questions journey, the malformed-receipt refusal, the admission refusal and tenant isolation.
- `MEDULLA-CQ-RESEARCH-R009`: `tests/research_competency/test_competency_client.py::test_journey_over_client` (planned) (L4): proves the journey over the client.
- `MEDULLA-CQ-RESEARCH-R011`: `tests/research_competency/test_competency_served.py::test_status_gates_entry_and_promotion` (planned) (L3): proves the `R007` recorded corpus ingests one claim per status, the report groups rows by status, a frontier row reads proposed and never accepted, and promotion follows the receipt leg.

## Door

- `MEDULLA-CQ-RESEARCH-R010`: `crates/medulla-h-sparql/tests/research_method_surface.rs::the_method_body_returns_a_report_matching_the_typed_model` (planned) (L1): proves the method body matches the typed model.

## Quality gates

- The public-spec gate (`scripts/check_public_specs.py`) passes with no error for this directory: required files present, substantive content, no placeholder, no forbidden host or path reference, and the `specs/README.md` link registered.
- The repository pre-commit gate passes on the spec change; no `status.json` is written by hand.
- Release proof: none. This change is spec-only; implementation lands with the rows above.
