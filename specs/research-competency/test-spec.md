# MEDULLA-CQ-RESEARCH test spec

Every row of `requirements.md` has bound tests at the tiers below. L1 unit, L2 RDF/fixture,
L3 served (python), L4 client-level. A test is bound with `mark.spec("ID")` or
`// spec: ID`. Expected proofs are listed per row. Files marked (planned) land with the
implementation of their row.

## Vocabulary and shapes

- `MEDULLA-CQ-RESEARCH-R001.1`: `crates/medulla-rdf/tests/research_declarations.rs::research_terms_are_declared_once` (planned) (L2): proves every new IRI is declared once in `research-v1.ttl` (planned) and that `:Document`, `:cites`, `:ResearchPaper` and `:formalizes` are not redeclared.
- `MEDULLA-CQ-RESEARCH-R001.1`: `crates/medulla-epistemic/src/evidence.rs::tests::status_individuals_match_the_verdict_variants` (planned) (L1): proves the five status individual names equal the first five `ResearchVerdict` variant names.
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
- `MEDULLA-CQ-RESEARCH-R013`: `tests/research/test_showcase_ucq6_served.py::test_ucq6_paper_reproduction_walk` (planned) (L3): the UC-Q6 walk over the fixture graph asserts the EXISTS/INFERABLE/MISSING join states, the typed abstention naming the missing class, the machine-checked claim projection of `MEDULLA-CQ-RESEARCH-R008` and the gated action list.

## Door

- `MEDULLA-CQ-RESEARCH-R010`: `crates/medulla-h-sparql/tests/research_method_surface.rs::the_method_body_returns_a_report_matching_the_typed_model` (planned) (L1): proves the method body matches the typed model.
- `MEDULLA-CQ-RESEARCH-R012`: `tests/research_competency/test_competency_served.py::test_a_general_request_runs_the_loop` and `tests/research_competency/test_competency_served.py::test_any_admitted_connector_is_a_source_and_its_result_keeps_provenance` (planned) — an admitted general request runs the search-fetch-store-cite loop through the admitted connectors.

## Failure modes

| Row | Invalid input | Missing dependency | Concurrency or race | Partial failure | Retry and idempotency | Timeout or limit | Authz boundary | Upgrade, migration, rollback |
|---|---|---|---|---|---|---|---|---|
| `MEDULLA-CQ-RESEARCH-R001.1` | n/a: packaged data, no runtime input | n/a: the core classes it extends ship in the same catalog | n/a: loaded once at bootstrap | n/a: the ontology load is all or nothing | n/a: a reload yields the same terms | n/a: the module size is fixed | n/a: vocabulary is readable by every tenant | n/a: a term change ships as a new module version |
| `MEDULLA-CQ-RESEARCH-R001.2` | MEDULLA-CQ-RESEARCH-R001.2 | n/a: the shapes target only terms of MEDULLA-CQ-RESEARCH-R001.1 | n/a: validation runs inside each commit | n/a: a refused fact writes nothing | n/a: re-validating the same fact gives the same verdict | n/a: the existing commit budget bounds validation | n/a: validation runs under the writer's own commit | n/a: a shape change ships as a new module version |
| `MEDULLA-CQ-RESEARCH-R001.3` | n/a: the entry is static | n/a: the files ship in the same package | n/a: loaded once at bootstrap | n/a: the source-list load is all or nothing | n/a: a reload yields the same terms | n/a: two files are loaded | n/a: bootstrap runs as the engine | n/a: the entry is additive |
| `MEDULLA-CQ-RESEARCH-R002.1` | MEDULLA-CQ-RESEARCH-R002.1 | n/a: the types depend only on the reused report types | n/a: a report is a value | n/a: the builder refuses the whole row | n/a: building is pure | n/a: the row count follows the query result | n/a: the types carry no authority | n/a: a new wire type, no existing format changes |
| `MEDULLA-CQ-RESEARCH-R002.2` | n/a: inputs are already-validated rows | n/a: an absent input becomes an abstention of MEDULLA-CQ-RESEARCH-R004 | n/a: assembly is pure | n/a: assembly is pure | n/a: the same inputs give the same bytes | n/a: the row count follows the query result | n/a: assembly reads only rows the caller may read | n/a: no stored format changes |
| `MEDULLA-CQ-RESEARCH-R003` | MEDULLA-CQ-RESEARCH-R003 | MEDULLA-CQ-RESEARCH-R004 | n/a: reads hold no lock beyond the query snapshot | n/a: a partial answer is a report with abstentions | n/a: a read has no side effect | n/a: the existing query budget applies | MEDULLA-CQ-RESEARCH-R003 (the method registers a read scope and a read classification) | n/a: a new method variant, no existing format changes |
| `MEDULLA-CQ-RESEARCH-R004` | MEDULLA-CQ-RESEARCH-R004 | MEDULLA-CQ-RESEARCH-R004 | n/a: abstentions are computed per request | n/a: each missing thing is one abstention | n/a: a read has no side effect | n/a: the abstention count is bounded by the question | n/a: a source the caller cannot read abstains as unconnected | n/a: a new enum, no existing format changes |
| `MEDULLA-CQ-RESEARCH-R005` | n/a: seed rows pass the registered shapes | n/a: an unconnected source abstains through MEDULLA-CQ-RESEARCH-R004 | n/a: seed attachment is one operator commit | n/a: the operator attach is all or nothing | n/a: re-attaching the same seed writes nothing new | n/a: the seed is a bounded fixture | n/a: rows are effective only after operator approval | n/a: seed rows are data |
| `MEDULLA-CQ-RESEARCH-R006` | MEDULLA-CQ-RESEARCH-R006 | n/a: fixtures name only classes of MEDULLA-CQ-RESEARCH-R001.1 | n/a: fixtures are static files | n/a: each fixture is checked on its own | n/a: planning is pure | n/a: five fixtures | n/a: fixtures carry no authority | n/a: fixtures are test data |
| `MEDULLA-CQ-RESEARCH-R007` | n/a: the corpus is a recorded fixture | n/a: the corpus ingests before the questions run | n/a: the acceptance run is sequential | n/a: each question is asserted on its own | n/a: the harness starts a fresh engine | n/a: a bounded fixture | n/a: one tenant | n/a: no stored format changes |
| `MEDULLA-CQ-RESEARCH-R008` | n/a: the question takes no free input | MEDULLA-CQ-RESEARCH-R004 | n/a: reads hold no lock beyond the query snapshot | n/a: an unjoined row abstains | n/a: a read has no side effect | n/a: the existing query budget applies | n/a: the served claims read applies the caller's scopes | n/a: no stored format changes |
| `MEDULLA-CQ-RESEARCH-R009` | MEDULLA-CQ-RESEARCH-R009 | MEDULLA-CQ-RESEARCH-R009 | n/a: the journey is sequential | n/a: each step is asserted on its own | n/a: the harness starts a fresh engine | n/a: a bounded fixture | MEDULLA-CQ-RESEARCH-R009 | n/a: no stored format changes |
| `MEDULLA-CQ-RESEARCH-R010` | n/a: the door passes the typed question through | n/a: the engine method is MEDULLA-CQ-RESEARCH-R003 | n/a: the door holds no state | n/a: the door returns the engine report as is | n/a: a read has no side effect | n/a: the door applies its own request limits | n/a: the door admits the caller before the engine call | n/a: no stored format changes |
| `MEDULLA-CQ-RESEARCH-R011` | MEDULLA-CQ-RESEARCH-R001.2 | n/a: promotion needs the claims path of the decision engine | n/a: the claims handler is the single writer of claim state | n/a: a refused fact writes nothing | n/a: re-admitting the same fact writes nothing new | n/a: the existing commit budget applies | n/a: promotion authority stays with the claims path | n/a: statuses are a closed set |
| `MEDULLA-CQ-RESEARCH-R012` | n/a: a request outside the admitted set refuses at intake. | MEDULLA-CQ-RESEARCH-R010 (the served door) and MEDULLA-CQ-RESEARCH-R011 (the status gates). | n/a: one request runs one loop at a time. | MEDULLA-CQ-RESEARCH-R004 (typed abstentions carry every missing thing). | n/a: a re-run re-derives the report from ingested facts. | n/a: the run stays within the capacity budget of the fleet. | MEDULLA-CQ-RESEARCH-R010 (the door is the tenant's served tool). | n/a: a request-kind rename ships with the intake. |
| `MEDULLA-CQ-RESEARCH-R013` | `MEDULLA-CQ-RESEARCH-R013` (a blank or unknown question refuses before the walk starts). | MEDULLA-CQ-RESEARCH-R004 (typed abstentions carry every missing thing); a hop the catalogue marks MISSING refuses with the abstention naming the class. | n/a: the read holds no lock beyond the served read. | `MEDULLA-CQ-RESEARCH-R013` (the abstention fails the whole program, so no partial rows return). | n/a: the read writes nothing, so a rerun gives the same report. | n/a: the served read budget bounds the walk. | n/a: the tenant scope of the served method applies. | n/a: the read reads the current ontology and mappings only. |

## Quality gates

- The public-spec gate (`scripts/check_public_specs.py`) passes with no error for this directory: required files present, substantive content, no placeholder, no forbidden host or path reference, and the `specs/README.md` link registered.
- The repository pre-commit gate passes on the spec change; no `status.json` is written by hand.
- Release proof: none. This change is spec-only; implementation lands with the rows above.
