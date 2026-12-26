# MEDULLA-DATAPLAT-VOCAB research

## Review

- Author: the medulla-split spec pass (the crate-split path and readiness edits)
- Reviewer: independent-review-split-A
- R-1: The plan claimed no code abstraction and closed shapes for every term. Only five shapes are closed. `dp:StoreMappingShape` and `REFUSED_VALUE_OPERATIONS` refuse value-reading mappings. Closed by: MEDULLA-DATAPLAT-VOCAB-R005.4
# MEDULLA-DATAPLAT-VOCAB — Research

## Grounding

- Entry point: `crates/medulla-graph-schema-sources/src/lib.rs` (`GraphSchemaSources::default`) builds the core sources at bootstrap.
- Registration: `crates/medulla-graph-schema-sources/src/lib.rs` is the `data-platform` `CoreSpec` with its ontology and shapes (MEDULLA-DATAPLAT-VOCAB-R001.4).
- Vocabulary: `crates/medulla-core/ontology/data_platform-v1.ttl:20` imports the virtual-graph module, and `crates/medulla-core/ontology/data_platform-v1.ttl:48` declares `dp:StoreMapping`.
- Shapes: `crates/medulla-core/ontology/data_platform-v1.shapes.ttl:17` (document field), `:53` (partition lag), `:76` to `:127` (closed secret shapes), `:149` (`dp:StoreMappingShape`).
- Source kinds: `crates/medulla-core/ontology/virtual_graph-v1.shapes.ttl:20` lists `document` in the `sh:in` list (MEDULLA-DATAPLAT-VOCAB-R001.3).
- Write-path enforcement: `crates/medulla-server-batch-compile/src/icv_guard.rs:273` (`CoreIcvGuard::check_graph`) checks a write against the composed shapes.
- Untyped rejection: `crates/medulla-server-batch-compile/src/icv_guard.rs:564` gives stable codes to three catalog shapes only, so a data-platform violation carries no code.
- Mirror: `crates/medulla-plan/src/virtual_graph_mapping.rs:72` (`REFUSED_VALUE_OPERATIONS`) and `:99` (`validate_via_operation`).
- Attach path: `crates/medulla-handler-admin-schema/src/graph_schema/approved.rs:43` (`handle_gateway`), with codes at `crates/medulla-catalog-schema-types/src/graph_schema.rs:573`.
- Read path: `crates/medulla-federation/src/federation_opt/run.rs:34` (`foreign_scan`) reads through the operation of `MEDULLA-FEDERATED-QUERY-R073`.
- Tests: `crates/medulla-core/tests/data_platform_vocab.rs:242` (`load_data_platform`), `:692` (`store_mapping_fixture`), `:841` (`validate_fixture`), `:1411` (`assert_alignment_resolves`).
- Machines: `crates/medulla-method-contract/src/transition_refused.rs` defines `TRANSITION_REFUSED`, and `crates/medulla-types/src/access_request_machine.rs:18` is the first machine of MEDULLA-DATAPLAT-VOCAB-R009.
- Durable-unit write: `crates/medulla-handler-graph-operations/src/harness_admission.rs` (`validate_durable_unit`) admits a client-written unit node (MEDULLA-DATAPLAT-VOCAB-R009.3).
- Served moves: `crates/medulla-server-router/src/dispatch/router/data_product.rs:455` (`decide`) and `crates/medulla-server-graph-served-methods/src/dispatch/stewardship.rs` (`move_request`).
- Glossary move: `crates/medulla-server-graph-served-methods/src/dispatch/glossary.rs` (`transition`) commits the subject and its move record.
- Quality-rule chain: `crates/medulla-server-router-arms/src/dispatch/router/quality.rs:8` to `crates/medulla-handler-jobs-workers/src/quality_rule.rs` (MEDULLA-DATAPLAT-VOCAB-R009.6).
- Same-repo rows: MEDULLA-UNIFIED-DATA-PLANE-R037, MEDULLA-UNIFIED-DATA-PLANE-R038.2, MEDULLA-TYPED-PACKS-R105.10.3, MEDULLA-ORCH-VOCAB-R811.4.
- Cross-repo rows: CONN-OBJECTSTORE-MCP-DATA-PLATFORM-OPERATIONS-R001, CONN-VECTOR-MCP-DATA-PLATFORM-OPERATIONS-R001, CONN-OPENBAO-MCP-DATA-PLATFORM-OPERATIONS-R001.
- Cross-repo rows: CONN-CLARITY-API-DATA-PLATFORM-OPERATIONS-R001 and CONN-DATA-SCIENCE-MCP-DATA-PLATFORM-OPERATIONS-R001, each with a seam contract in `contracts/`.

## Assumptions

- A-1: The vocabulary loads once per process from compiled-in text. Status: resolved-by-fact `crates/medulla-graph-schema-sources/src/lib.rs:489`. Decision: no migration path; a new binary replaces the whole core set.
- A-2: The data-platform shapes run on the enforcing write path. Status: resolved-by-fact `crates/medulla-server-batch-compile/src/icv_guard.rs:273`. Decision: shape rows state the guard rejection as their outcome.
- A-3: A shape violation of this module has no stable refusal code. Status: decided D-1. Decision: shape rows write `Refuses: none.` and the outcome names the guard rejection.
- A-4: Fixtures reach production only through the approved-mapping attach path. Status: decided D-2. Decision: fixture rows name the attach refusal codes, and the gap is C-3.
- A-5: The state-machine files of MEDULLA-DATAPLAT-VOCAB-R009 exist. Status: resolved-by-fact `crates/medulla-types/src/access_request_machine.rs:18`. Decision: their clauses state the built code.

## Gap sweep

- crud: MEDULLA-DATAPLAT-VOCAB-R006.1
- consumers: MEDULLA-DATAPLAT-VOCAB-R008.1
- config: n/a: the module is compiled in and adds no setting or environment switch
- docs: n/a: the spec files and the Turtle comments are the documentation, and no public guide changes
- observability: n/a: the vocabulary emits no trace event or metric; the guard reports each violation with its shape
- security-privacy: MEDULLA-DATAPLAT-VOCAB-R005.3
- performance: n/a: two small included files load once at bootstrap, and no hot path changes
- deploy: n/a: the module ships inside the engine binary with no separate artifact
- non-goals: MEDULLA-DATAPLAT-VOCAB-R007.3

## Contradictions

- same-repo: C-1 to C-9, C-12 to C-15
- cross-repo-index: none found; the five connector rows exist and each has a seam contract naming both rows
- constitution: C-10, C-11
- ecosystem-boundaries: none found; the engine owns the vocabulary and the connectors own their operations
- C-1: Shape rows say a violation refuses the write, but the guard gives no stable code for this module. Resolution: decided D-1.
- C-2: MEDULLA-DATAPLAT-VOCAB-R001.1 and MEDULLA-DATAPLAT-VOCAB-R005.1 say every term has a domain, but four properties have none. Resolution: decided D-3.
- C-3: The R006 rows name the attach path as caller, but no production code attaches the fixtures today. Resolution: decided D-2.
- C-4: MEDULLA-DATAPLAT-VOCAB-R005.5 requires exactly one policy and path per grant, but the shape checks only the capability list. Resolution: decided D-3.
- C-5: MEDULLA-DATAPLAT-VOCAB-R005.2 allows three shared links, but the rotation-state shape allows only `dp:asOf`. Resolution: decided D-3.
- C-6: MEDULLA-DATAPLAT-VOCAB-R005.3 asks the test to validate value triples, but the test checks the closed list only. Resolution: decided D-3.
- C-7: MEDULLA-DATAPLAT-VOCAB-R009.5 routes every writer through `apply`, but the proposal writers assign the state directly. Resolution: decided D-3.
- C-8: MEDULLA-DATAPLAT-VOCAB-R009.1, MEDULLA-DATAPLAT-VOCAB-R009.2 and MEDULLA-DATAPLAT-VOCAB-R009.4 say no writer assigns after construction. Served writers do. Resolution: decided D-4.
- C-9: Fixture rows list fewer operations than the fixtures map, and alignment tables hold core-to-core rows. Resolution: decided D-5.
- C-10: Repository article R-III asks each row for budgets and a benchmark, and these rows name none. Resolution: decided D-6.
- C-11: The plan cites MEDULLA-CONTRACT-R055 for every public item, but that gate covers three decision crates only. Resolution: decided D-7.
- C-12: The plan says this spec has no research file, and its caller chain cites old schema-source lines. Resolution: decided D-8.
- C-14: MEDULLA-DATAPLAT-VOCAB-R009.3 routes every writer through `apply`, but the gateway admits any client-written status. Resolution: decided D-3.
- C-15: MEDULLA-DATAPLAT-VOCAB-R009.2 names `TRANSITION_REFUSED`, but the served move reports an illegal move as `INVALID_ARGUMENT`. Resolution: decided D-3.
- C-13: The world-view research cites MEDULLA-DATAPLAT-VOCAB-R001 for agent memory, but that row holds store terms. Resolution: decided D-9.

## Decisions

- D-1: A data-platform shape violation stays an untyped guard rejection in this spec. The clauses state that rejection and name no code.
- D-2: Fixture rows keep the attach path as their target caller. The clauses name the attach codes, and the missing production attach stays a known gap.
- D-3: Each row keeps its specified target. The clauses state the current code, and closing the gap is the row's open work.
- D-4: A served writer that assigns the state through the machine meets Article XXXI. The rows keep their target, and the clauses state the served refusal codes.
- D-5: Extra materialised operations and core-to-core alignment rows are additions the rows allow. The self-subclass alignment row is a fixture defect for the row's open work.
- D-6: The rows add vocabulary, fixtures and constant-time machines on no hot path. The plan's constitution check records this pass.
- D-7: The value-operation mirror keeps its recorded exception until a mapping-approval path reads the operation (MEDULLA-DATAPLAT-VOCAB-R005.4).
- D-8: The plan still says no research file exists and cites old line numbers. The rows carry the current lines, and the plan changes on its next design edit.
- D-9: This spec declares no agent-memory term. The world-view spec owns its citation, and the fix is reported to its owner.

## Alternatives

- A stable code for each data-platform shape now. Rejected: it changes the guard's wire codes, which the typed-packs spec owns.
- A per-spec failure-mode file. Rejected: the matrix belongs in `test-spec.md` under the spec standard.
- Weakening rows to match the code. Rejected: rows keep their target, and gaps stay visible as contradictions.

## Review

- Author: spec-readiness author agent DPV
- Reviewer: spec-readiness reviewer agent DPV-R
- R-1: MEDULLA-DATAPLAT-VOCAB-R009.1 omitted the tenant, steward-role and missing-record refusals that `decide` emits. Closed by: MEDULLA-DATAPLAT-VOCAB-R009.1
- R-2: MEDULLA-DATAPLAT-VOCAB-R009.2 omitted the steward-role, self-approval and stale-target refusals of `authorize`. Closed by: MEDULLA-DATAPLAT-VOCAB-R009.2
- R-3: MEDULLA-DATAPLAT-VOCAB-R009.4 omitted the tenant, unreviewed and label-taken refusals of the glossary move. Closed by: MEDULLA-DATAPLAT-VOCAB-R009.4
- R-4: MEDULLA-DATAPLAT-VOCAB-R009.3 omitted the run-missing and run-conflict refusals of the durable-unit admission. Closed by: MEDULLA-DATAPLAT-VOCAB-R009.3
- R-5: The R009.3 matrix said no production writer or served method reaches the unit, but the gateway admits it. Closed by: MEDULLA-DATAPLAT-VOCAB-R009.3
- R-6: The R009.3 writer gap was not a recorded contradiction, so C-14 now records it. Closed by: decided D-3
- R-7: The R009.2 served move hides `TRANSITION_REFUSED` behind `INVALID_ARGUMENT`, so C-15 now records it. Closed by: decided D-3
- R-8: C-8 omitted MEDULLA-DATAPLAT-VOCAB-R009.1, whose `decide` assigns the state after `apply`. Closed by: decided D-4
- R-9: The R009.1 partial-failure reason said no write precedes the state, but shares commit one by one. Closed by: MEDULLA-DATAPLAT-VOCAB-R009.1
- R-10: Shape, fixture, registration and alignment clauses match the shapes, fixtures and registration code, and every cited line is real. Closed by: MEDULLA-DATAPLAT-VOCAB-R001.4
