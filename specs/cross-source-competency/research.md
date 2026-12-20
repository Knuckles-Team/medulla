# cross-source-competency — Research

## Grounding

- Ontology load: `crates/medulla-graph-schema-sources/src/lib.rs` loads `supply_chain-v1.ttl` for `MEDULLA-CQ-XSRC-R002.1` to `MEDULLA-CQ-XSRC-R004.1`.
- Ontology load: `crates/medulla-graph-schema-sources/src/lib.rs` loads `infrastructure-v1.ttl` for `MEDULLA-CQ-XSRC-R008.2.1`.
- Ontology load: `crates/medulla-graph-schema-sources/src/lib.rs` loads `commercial-v1.ttl` for `MEDULLA-CQ-XSRC-R008.3.1`.
- Host terms: `crates/medulla-core/ontology/infrastructure-v1.ttl:486` declares the four host reading and limit terms on `kg:Machine`.
- Image class: `crates/medulla-core/ontology/infrastructure-v1.ttl:42` makes `:ContainerImage` a subclass of `kg:SoftwareComponent`.
- Source selection: `crates/medulla-virtual-graph/src/source_selection.rs:675` (`select_sources_with`) ranks the authority rows.
- Served coverage: `crates/medulla-h-query/src/query/dispatch.rs:273` dispatches `Method::SourceCoverage` to `crates/medulla-h-query-read-explain-handlers/src/query/source_coverage.rs`.
- Join grounding: the approved-edge join of `MEDULLA-CQ-XSRC-R004.5` reads the edge `relationship` property via `blob_relation_type` (`crates/medulla-graph-core/src/graph/core_helpers.rs`); `MEDULLA-CQ-XSRC-R004.6` generalises that grounding check to every served answer that pairs two sources (`MEDULLA-CQ-XSRC-R008.4`, `MEDULLA-CQ-XSRC-R011`).
- Served coverage: `crates/medulla-h-query/src/query/dispatch.rs:273` dispatches `Method::SourceCoverage` to `crates/medulla-h-query-read/src/query/source_coverage.rs:137`.
- Method variants: `crates/medulla-protocol-types/src/protocol/method/method_10.rs:404` (`CrossSourceQuestion`) and `:417` (`SupplyChainImpact`).
- Policy rows: `crates/medulla-capabilities/src/domains/query.rs:36` and `:37` classify both methods as reads with scope `federation:read`.
- Graph-scoped dispatch: `crates/medulla-h-sparql/src/rdf/dispatch.rs:29` and `:56` route both methods with the caller's read authority.
- Impact handler: `crates/medulla-h-sparql/src/supply_chain_impact.rs:254` (`handle`), with the item cap at `:33`.
- Impact body: `crates/medulla-virtual-graph/src/supply_chain_impact.rs:31` (`supply_chain_impact`) and `:108` (`abstentions_from`).
- Question handler: `crates/medulla-h-sparql/src/cross_source_question.rs:182` (`handle`), with the item cap at `:58`.
- Report types: `crates/medulla-source-types-machine/src/supply_chain_report.rs`, `:186` (`SourceUsed`), `:265` (`ReportAbstention`) and `:353` (assembly).
- Question types: `crates/medulla-source-types/src/cross_source_report.rs:81` (`parse`) and `:158` (assembly).
- Entity links: `crates/medulla-catalog-source-types/src/entity_link_proposal.rs:156` (`assert_same_as`) and `crates/medulla-h-query-read-explain-handlers/src/query/entity_link.rs` (`handle_approve`).
- Link approval arm: `crates/medulla-h-query/src/query/dispatch.rs:412`; refusal codes at `crates/medulla-types-contract/src/contract/server_error_code.rs`.
- Link approval policy: `crates/medulla-capabilities/src/domains/query.rs:21` marks `ApproveEntityLink` idempotent.
- Edge write: `crates/medulla-graph-core/src/graph/txn_edges.rs:7` (`add_edge`) appends a parallel edge on each call.
- Approval claim seam: `crates/medulla-graph-schema-sources/src/lib.rs` refuses `APPROVAL_CLAIM_REFUSED` for a `Pack` or `Ingestion` origin.
- Match knobs: `crates/medulla-server-api-knob-config/src/knob_config.rs` declares `entity_link.match_min`.
- UQL entry: `crates/medulla-h-query/src/query/uql_statement.rs:28` (`handle_uql`); per-row evidence at `crates/medulla-exec/src/exec.rs:2933`.
- Foreign reads: `crates/medulla-h-query-read-explain-handlers/src/query/sql_read.rs:483` (`handle_unified_query`) and `crates/medulla-federation/src/federation_opt/run.rs:34` (`foreign_scan`).
- Seed attach: `crates/medulla-h-admin-schema/src/graph_schema/approved.rs:1` attaches the authority seeds under `Operator` origin.
- Existing rows: `MEDULLA-SRC-AUTH-R004.6.1`, `MEDULLA-SRC-AUTH-R006.1`, `MEDULLA-SUPPLY-VOCAB-R004.1`, `MEDULLA-UNIFIED-DATA-PLANE-R030.3`, `MEDULLA-FEDERATED-QUERY-R720.2`.
- Cross-repo rows: `ARBORA-FLEET-R052.1`, `ARBORA-FLEET-R052.2` and `ARBORA-OPS-R018`, with seams in `contracts/`; connector rows are in `contracts/connector-operation-contracts.md:3`.

## Assumptions

- A-1: Seed authority rows are effective once attached. Status: resolved-by-fact `crates/medulla-h-admin-schema/src/graph_schema/approved.rs:1`. Decision: seeds attach under `Operator` origin.
- A-2: Source rankings are judgements, not facts. Status: decided D-1. Decision: rankings are data rows, so a change needs no code.
- A-3: The match threshold is a knob. Status: resolved-by-fact `crates/medulla-server-api-knob-config/src/knob_config.rs:932`. Decision: no row hard-codes a threshold.
- A-4: Link proposals are not stored. Status: resolved-by-fact `crates/medulla-h-query-read-explain-handlers/src/query/entity_link.rs:148`. Decision: approval rebuilds the proposal on each call.
- A-4: Link proposals are not stored. Status: resolved-by-fact `crates/medulla-h-query-read-explain-handlers/src/query/entity_link.rs:70`. Decision: approval rebuilds the proposal on each call.
- A-5: Abstentions never turn a report into an error. Status: resolved-by-fact `crates/medulla-virtual-graph/src/supply_chain_impact.rs:108`. Decision: each reason maps to one report variant.

## Gap sweep

- crud: MEDULLA-CQ-XSRC-R004.4
- consumers: MEDULLA-CQ-XSRC-R006.5
- config: MEDULLA-CQ-XSRC-R004.4
- docs: n/a: the operator steps live in this spec's quickstart, and no row adds a public guide
- observability: MEDULLA-CQ-XSRC-R006.2
- security-privacy: MEDULLA-CQ-XSRC-R012.2
- performance: MEDULLA-CQ-XSRC-R011
- deploy: n/a: the methods and ontology modules ship in the engine binary, with no new service
- non-goals: n/a: the retired rows of this spec record what it does not build

## Contradictions

- same-repo: C-1, C-2, C-3, C-4, C-5, C-6, C-7, C-8, C-10, C-11, C-12
- cross-repo-index: none found; every cited `ARBORA-` and `CONN-` row resolves in the index
- constitution: C-9
- ecosystem-boundaries: none found; the engine supplies the methods and arbora serves the intent tool
- C-1: `MEDULLA-CQ-XSRC-R008.2.1` named three terms on `:Host`; the code declares four on `kg:Machine` (`infrastructure-v1.ttl:485`). Resolution: resolved MEDULLA-CQ-XSRC-R008.2.1.
- C-2: `MEDULLA-CQ-XSRC-R011` named roots only and the coverage codes. The code adds `contracts` and refuses a source-less item. Resolution: resolved MEDULLA-CQ-XSRC-R011.
- C-3: `MEDULLA-CQ-XSRC-R012.2` names a caller role. The code excludes a source the planner abstains on as `RoleInsufficient`. Resolution: decided D-2.
- C-4: The served cases of `MEDULLA-CQ-XSRC-R008.1.2`, `R008.2.4` and `R008.3.4` cover only the unconnected case. Resolution: decided D-3.
- C-5: The host question root is `Host` (`cross_source_report.rs:95`), but the seed rows name `kg:Machine`. Resolution: decided D-4.
- C-6: `MEDULLA-CQ-XSRC-R007.1` names ingest, but its test loads recorded triples (`xsrc_supply_chain_acceptance.rs:88`). Resolution: decided D-5.
- C-7: Several rows call built code planned, for example the coverage handler at `dispatch.rs:273`. Resolution: decided D-6.
- C-8: Stale facts in `R002.2`, `R002.7`, `R003.2`, `R003.4`, `R004.5`, `R008.1.1`, `R008.2.3`, `R009.2` and `R012.1`. Resolution: decided D-8.
- C-10: The policy row marks `ApproveEntityLink` idempotent (`query.rs:21`). A repeat approval adds a second `owl:sameAs` edge (`entity_link.rs:136`). Resolution: decided D-10.
- C-11: Rollups `R008`, `R008.1`, `R008.2`, `R008.3`, `R009` and `R012` listed prerequisites, not children. Resolution: resolved MEDULLA-CQ-XSRC-R008.
- C-12: Stale facts in `R007.3`, `R008.1`, `R008.2`, `R009.6` and `R011` (lines, classes and the selection query). Resolution: decided D-11.
- C-9: Constitution R-III asks each row for budgets and a benchmark, and these rows state none. Resolution: decided D-7.

## Decisions

- D-1: Source rankings stay data rows. A swap is proved by the served test of `MEDULLA-SRC-AUTH-R009.4`.
- D-2: `MEDULLA-CQ-XSRC-R012.2` keeps its caller-role intent. Its clauses state the built source-role trigger. Caller access per source stays with `MEDULLA-SRC-AUTH-R006.1`.
- D-3: The three question rows keep their specified positive answers as unbuilt behaviour. Their clauses state the built unconnected case.
- D-4: The `Host` root against the `kg:Machine` seed is a code defect for the delivery lane. The row text stays. No authority row names a `Host` class, so the root plans `Uncovered`. The bound served case still expects an unconnected `Host` class.
- D-5: The L2 test of `MEDULLA-CQ-XSRC-R007.1` loads recorded triples. The ingest path is the served test `test_report_from_ingested_connector_rows`.
- D-6: Status words and planned markers are computed, so the author leaves them unchanged.
- D-7: These rows inherit the read caps of the served methods: 1000 items and a three-hop budget. A benchmark row belongs to the delivery lane.
- D-9: No row of this spec reaches `APPROVAL_CLAIM_REFUSED`. The seeds attach under an operator origin and carry no `vg:approved`. The pack import of `MEDULLA-CQ-XSRC-R012.1` is a precondition owned by `MEDULLA-SRC-AUTH-R003.2`.
- D-10: This spec adds no row for a repeated approval. `MEDULLA-UNIFIED-DATA-PLANE-R030.3` owns the method and its idempotency. The delivery lane must make a repeat approval write no second edge.
- D-11: C-12 fixes each row from the code, and each rollup now lists its children.
- D-8: C-8 fixes each row from the code: file, line, fixture fields, class names and the unapproved-link result.

### The authority premise is served by source coverage, not the fragment trace

A foreign fragment reads the source its statement names and makes no authority choice. So `FragmentTrace` carries no authority row or rank. The authority row, rank and alternates are served once, by `Method::SourceCoverage` (`MEDULLA-SRC-AUTH-R004.6.1`) and the `sources_used` of `Method::CrossSourceQuestion`. `MEDULLA-CQ-XSRC-R005.6` is retired. `FragmentTrace` keeps `mapping_digest` and the pushed request fields.

### R004.4: service resolution approval path

One served method, `ApproveEntityLink`, approves a link between two attached records. It sits in the query gateway beside the other staged-graph writes. The server rebuilds the proposal from the two record nodes with the declared field weights. The node id is `<application>:<entity id>`, with properties `name` and `host`. The caller never supplies a match class or score. The verified caller is the approver. The calibrated probability `1 / (1 + 2^-score)` is classified by the knobs `entity_link.match_min` and `entity_link.nonmatch_max`.

## Alternatives

- Name the connectors in the query text. Rejected: the plan would then be authored, not derived from the authority rows.
- Copy the authority premise into the fragment trace. Rejected: it adds a second route to the source-selection answer.
- Store link proposals. Rejected: approval rebuilds the proposal, so a store adds state with no reader.
- A second rank-swap test through the impact method. Rejected: it proves the same planner path twice.

## Review

- Author: spec-readiness author agent CSC
- Reviewer: spec-readiness reviewer agent CSC-R
- R-1: The rebuilt rows `R004.5`, `R009.1`, `R009.5` and `R009.6` match origin prose apart from escapes and code fixes. Each has three cells, and no clause sits in a code span. Closed by: MEDULLA-CQ-XSRC-R009.6
- R-2: The folded `Depends` IDs come from origin stray lines, and the four `R008.4` self-references match the handler row. Closed by: MEDULLA-CQ-XSRC-R008.4
- R-3: Rollups `R008`, `R008.1`, `R008.2` and `R008.3` listed prerequisites; the children now carry them. Closed by: MEDULLA-CQ-XSRC-R008
- R-4: Rollup `R009` listed prerequisites that its children already carry. Closed by: MEDULLA-CQ-XSRC-R009
- R-5: Rollup `R012` listed prerequisites; `R012.1` now carries `R006.4`. Closed by: MEDULLA-CQ-XSRC-R012
- R-6: `R008.1` named `:runsOn` and `:usesComponent`, but the fixture uses `:deployedAs`, `:usesImage` and `:containsComponent`. Closed by: MEDULLA-CQ-XSRC-R008.1
- R-7: `R008.2` named `:Host`, but the reading terms sit on `kg:Machine`. Closed by: MEDULLA-CQ-XSRC-R008.2
- R-8: `R011` said the default selection query, but the code asks for current state (`supply_chain_impact.rs:41`). Closed by: MEDULLA-CQ-XSRC-R011
- R-9: `R007.3` cited stale lines for `select_sources_with` and `RegisterForeignSource`. Closed by: MEDULLA-CQ-XSRC-R007.3
- R-10: `R009.6` cited line numbers that drifted after the stage landed. Closed by: MEDULLA-CQ-XSRC-R009.6
- R-11: Grounding cited a blank line for the host terms. Closed by: MEDULLA-CQ-XSRC-R008.2.1
- R-12: The `Host` root misses the `kg:Machine` seed, and the bound host case expects `Host`. Closed by: decided D-4
- R-13: `RoleInsufficient` comes from a source role under a current-state query, not a caller role. Closed by: decided D-2
- R-14: The bound served test covers only the three unconnected cases. Closed by: decided D-3
- R-15: `APPROVAL_CLAIM_REFUSED` is on no triggered path of this spec. Closed by: decided D-9
- R-16: A repeated `ApproveEntityLink` adds a parallel edge, against its idempotent policy row. Closed by: decided D-10
- R-17: Three research sentences ran past 20 words and named a third-party method. Closed by: MEDULLA-CQ-XSRC-R004.4
