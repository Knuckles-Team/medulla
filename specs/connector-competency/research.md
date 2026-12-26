# Research: connector competency

## Served vocabulary coverage reads source records through Uql, not SPARQL (MEDULLA-CQ-CONN-R089)

Question: how does the served vocabulary test read back a record it ingested?

Finding: `SourceIngest` writes each record as a property-graph node whose id is
`source:<digest>`. The SPARQL projection (`export_view_triples`) emits only nodes whose id is an
RDF term (`<iri>` or a blank node), so an ingested source record does not appear in served SPARQL.

Decision: the test reads the record through served `Uql` (`MATCH () WHERE type = '<pack class>'`)
and the node properties (`core#sourceRecordId`, `source_stream`, `core#sourceUpdatedAt`,
`source_provenance`, and the value under the term IRI). The term's declaration is proved by the
served `ConnectorPack.Import`: a pack class that extends a core class the catalog lacks is refused
`ONTOLOGY_ORPHAN`. Projecting source records into the RDF view is a separate engine feature and
is not needed for the vocabulary proof.

## Virtual-graph provenance (MEDULLA-CQ-CONN-R067.5)

Question: where does a `SparqlVirtual` row get its mapping IRI and fetch time?

Decision: the mapping IRI is declared by the mapping itself as an `rr:constant` object map, so the
engine returns it on every row; the host stamps the fetch time around the call, as the other
contract-kind journeys do.

## MEDULLA-CQ-CONN-R090: one served statement over several sources

Question: which served surface carries a federated read over two virtual graphs and engine facts, with
a row-level source citation and a coverage block?

Decision: `Method::Uql`, the one query-text surface. `UnifiedQuery` returns a bare `[id, score]` list
with no place for provenance or coverage; `Uql` already carries each source row's provenance map
(R722.5). `Method::Uql` takes `foreign_executions` (a bounded list, as `UnifiedQuery` does) in place of
the single `foreign_execution` (DECISIONS FQ-UQL-MULTI, hard cutover; the Python `uql` takes
`foreign_executions`). The row's entry chain names `Uql` instead of `UnifiedQuery`; the plan legs and
the foreign binding are the same.

Question: what happens to a source the caller cannot read?

Decision: when a statement carries foreign executions, every source it names that the caller's
registry cannot resolve is bound as an empty source (so the plan keeps its shape and adds no rows) and
is listed in `UqlResult::Rows.source_coverage` as `used: false` with the reason `unconnected`, the
source-authority `NotUsedReason` for a source absent from the caller's owner-scoped catalog. A source
another owner holds and a source that does not exist are the same case, so the entry never confirms
that a source exists (DECISIONS NO-EXISTENCE-LEAK). Readable sources answer and are listed as used.
A statement with no executions keeps today's typed not-found.

Question: a write stage?

Decision: UQL has no write stage in its grammar, so a statement with one fails to parse before the
text digest check and before any execution is bound; no source is called.
Question: what makes a foreign source keep a cache (MEDULLA-CQ-CONN-R067.6)?

Decision: the fragment cache was keyed only on a fresh connector checkpoint, so any checkpointed source
was cached whether or not anyone declared it. It now serves a named source only when an effective
`vg:SourceAuthority` row with `vg:materialisation "accelerated"`, a reason and a freshness bound sits on a
connection that declares the `copy` capability (`CoverageFixture::declared_caches`; a pack or ingestion
row is not effective, SRC-AUTH-R003.4). The declared `vg:freshnessMaxAgeSeconds` caps how long an entry
serves. An undeclared source is virtual and disables fragment caching for that query. The served test
observes the cache by changing a row at the source between two reads, so no new read of the cache exists.
## R090: earlier unified-query notes (superseded by the Uql decision, see C-11)

- **Result shape.** The served `UnifiedQuery` answers `UnifiedQueryAnswer`: rows (id, score, and the
  named provenance channels a source attached) plus a coverage block (`used`, `not_used`). A row
  of the engine's own graph carries no provenance. This is the same projection `Method::Uql` uses,
  so there is one way a row cites its source.
- **Union of sources.** A fused plan (`FuseRrf`) keeps the text channels of every branch that
  returned a row. Execution pins are matched against every source the plan names, including
  sources inside a fused branch.
- **Per-source access.** The caller's owner-scoped registry is the one place that decides what is
  readable. A named source it does not hold is left out and reported in `coverage.not_used` with
  reason `unconnected`: another owner's source and a missing source look the same (no existence
  leak). Its reads become empty reads, so it is never called and adds no rows; a joined read
  narrows to nothing. The query is not refused.
- **Write stage.** The plan algebra has no write operator. A source statement is the only place a
  write can enter, so an inline SQL source whose statement is not exactly one read refuses with
  `UNIFIED_QUERY_WRITE_STAGE`, before any leg binds and before any source is called.
- **Plan pin.** The query digest of a unified execution is the plan digest `ExplainPlan` reports.
## R084.6: question 1 through Decide, in a fresh graph

Question: how does the closing served proof run question 1 through `Decide` kind `capability_designation` without disturbing the shared graph?

Decision: the same case imports the finance pack a second time under a derived connector name into a fresh graph, attaches it there, and asks the served designation for the target class `:Position` (the class the pack's risk tools operate on). It reuses the commons generation and schema helpers of the R172.12.6 served test, so there is one way to establish the commons embedding space. The answer must name exactly the two tools that operate on `:Position`, each with a `target_designation` premise that cites the pack, and never the tool that operates on `:FinancialInstrument`. The missing-pack abstention for question 1 is asserted in the same test before the pack is imported (`PACK_NOT_IMPORTED`, naming the connector), using the served `requires_packs` check of R084.7.

## Review

- Author: the medulla-split spec pass (the crate-split path and readiness edits)
- Reviewer: independent-review-split-A
- R-1: R066 now marks `tests/connector_competency/cases/wger.json` planned, and the file is indeed absent. Closed by: MEDULLA-CQ-CONN-R066
## Grounding

- Served entry: `crates/medulla-protocol-types/src/protocol/method/method_05.rs:154` declares `Method::Uql`, the entry of every question row.
- Query dispatch: `crates/medulla-handler-query/src/query/dispatch.rs:347` (`dispatch_sql_query`) routes `Uql` to `crates/medulla-handler-query/src/query/uql_statement.rs:28` (`handle_uql`).
- Coverage block: `crates/medulla-handler-query/src/query/uql_statement.rs:127` copies the foreign coverage into the answer.
- Foreign scan: `crates/medulla-exec/src/exec/dispatch.rs:468` runs `Op::ForeignScan` through `crates/medulla-federation/src/federation_opt/federated.rs:75`.
- Source rows: `crates/medulla-federation/src/federation_opt/run.rs:34` and `crates/medulla-federation/src/federation_opt/mod.rs:123` fetch the rows.
- Registry: `crates/medulla-federation-foreign-sources/src/federation.rs` declares `ForeignSourceRegistry`. Its `resolve` at `:2359` fails with an uncoded message.
- Served legs: `crates/medulla-handler-query-sql/src/query/foreign_leg.rs` (`served_foreign_leg`) and `:116` (`unreadable_reason`).
- Per-source access: `crates/medulla-server-ops/src/api/query_txn/foreign_catalog.rs:268` (`exclude_unreadable`) and `:574` (`SOURCE_APPROVAL_NOT_ADMITTED`).
- Foreign reads: `crates/medulla-server-ops/src/api/query_txn/foreign_read.rs:527` (`bind_many_for_query`) collects nested names at `:556`.
- Coverage type: `crates/medulla-query-types/src/wire_query_core.rs:1317` declares `UqlSourceCoverage`.
- Abstention reason: `crates/medulla-identity-relations/src/authority_audit.rs` declares `NotUsedReason::Unconnected`.
- Link ingest: `crates/medulla-protocol-types/src/protocol/method/method_10.rs:313` (`SourceIngest`) routes at `crates/medulla-server-graph/src/dispatch/graph_pipeline/native_routes.rs:525`.
- Ingest request: `crates/medulla-ingest-job-types/src/source_ingestion.rs` declares `SourceIngestionRequest`.
- Pack import: `crates/medulla-handler-admin/src/admin/connector_pack.rs:54` routes `Import` to `serve_import` at `:163`.
- Pack validation: `crates/medulla-handler-admin-schema/src/admin/connector_pack/import.rs:78` (`validate_and_commit`). The orphan check is `import/validation.rs:1000`.
- Missing pack: `crates/medulla-handler-sparql/src/rdf/dispatch.rs:427` (`missing_required_pack`) refuses `PACK_NOT_IMPORTED`.
- Core catalog: `crates/medulla-graph-schema-sources/src/lib.rs:490` (`default`) and `:1161` (`core_specs`) load every vocabulary module.
- Schema compose: `crates/medulla-server-api/src/schema_compose.rs:161` refuses `SHAPES_INVALID` and `:163` refuses `ONTOLOGY_INVALID`.
- Shape guard: `crates/medulla-shacl/src/policy.rs:161` rejects a shape violation with a message and no code.
- Harness: `tests/connector_competency/cases.py:193` (`load_cases`), with `CASE_INVALID` at `:20`.
- Fixture source: `tests/connector_competency/fixture_source.py:22` (`FixtureSource`).
- Served test: `tests/connector_competency/test_competency_served.py:332` (`test_case`) and `:446` (`test_case_abstains`). Held codes are at `:52`.
- Read caps: `crates/medulla-exec-incremental/src/budget.rs` reads `MEDULLA_FEDERATION_MAX_ROWS`.
- Existing rows: `MEDULLA-CQ-CONN-R067.9`, `MEDULLA-CQ-CONN-R067.10`, `MEDULLA-CQ-CONN-R084.7`, `MEDULLA-CQ-CONN-R090`.
- Cross-repo rows: `MEDULLA-FEDERATED-QUERY-R722.5`, `MEDULLA-SRC-AUTH-R004.6.1`, `MEDULLA-CQ-XSRC-R004.5`, `ARBORA-FLEET-R041.7`, `ARBORA-ACCEPTANCE-R006.7`.
- Contracts: `contracts/connector-access-contracts.md:3`, `contracts/arbora-fleet-onboarding.md:1` and `contracts/arbora-federated-read.md:1`.

## Assumptions

- A-1: Every question row reaches a source through one served chain. Status: resolved-by-fact `crates/medulla-handler-query/src/query/uql_statement.rs:28`. Decision: the clauses cite one chain.
- A-2: An unreadable source abstains and never fails the query. Status: resolved-by-fact `crates/medulla-server-ops/src/api/query_txn/foreign_catalog.rs:268`. Decision: the clauses name coverage with reason unconnected.
- A-3: A held mapping refuses at open, chunk or bind. Status: resolved-by-fact `crates/medulla-server-ops/src/api/query_txn/foreign_catalog.rs:574`. Decision: each question row names `SOURCE_APPROVAL_NOT_ADMITTED`.
- A-4: Vocabulary terms load with the core catalog at bootstrap. Status: resolved-by-fact `crates/medulla-graph-schema-sources/src/lib.rs:1161`. Decision: vocabulary rows need no served write.
- A-5: The rows keep their specified answers where the code falls short. Status: decided D-2. Decision: clauses state the built behaviour, and research records the gap.
- A-6: Status markers are computed. Status: decided D-4. Decision: the author leaves every planned marker on a row.

## Gap sweep

- crud: MEDULLA-CQ-CONN-R067.9
- consumers: MEDULLA-CQ-CONN-R090
- config: MEDULLA-CQ-CONN-R067.6
- docs: n/a: the operator steps live in this spec's quickstart, and no row adds a public guide
- observability: MEDULLA-CQ-CONN-R085.5
- security-privacy: MEDULLA-CQ-CONN-R067.10
- performance: n/a: the rows inherit the federation read caps of the served Uql path, see D-10
- deploy: n/a: the vocabulary ships in the engine binary and the harness in its test tree
- non-goals: n/a: the retired rows of this spec record what it does not build

## Contradictions

- same-repo: C-1, C-2, C-3, C-4, C-5, C-6, C-7, C-8, C-9, C-10, C-11, C-12, C-13, C-14, C-15, C-16
- cross-repo-index: none found; every cited `MEDULLA-`, `ARBORA-` and `CONN-` row resolves in the index
- constitution: C-17
- ecosystem-boundaries: none found; connector repositories own the access contracts, and the engine reads them
- C-1: Forty stray `Depends:` lines sat outside the table, below rows that already held a `Depends:` clause. Resolution: resolved MEDULLA-CQ-CONN-R001.1.
- C-2: The caller chains cited stale lines, for example `handle_uql` at `:17`. The code has it at `uql_statement.rs:28`. Resolution: resolved MEDULLA-CQ-CONN-R001.1.
- C-3: Seven rows cited recordings under the connector name. The files sit under the repository ID, for example `recordings/aris-mcp/`. Resolution: resolved MEDULLA-CQ-CONN-R004.1.
- C-4: Question rows name `SOURCE_HELD`. The engine refuses a held mapping with `SOURCE_APPROVAL_NOT_ADMITTED` (`foreign_catalog.rs:574`). Resolution: decided D-1.
- C-5: The cases run a bare foreign scan or join. No case applies the row's rule, and joins pair records by an equal key. Resolution: decided D-2.
- C-6: The `.1` rows ask for source, record id and as-of. The test checks connector, contract, mapping and fetch time. Resolution: decided D-3.
- C-7: Rows name `NotUsedReason` or `Method::SourceCoverage` for the abstention. The answer reports a coverage entry with reason unconnected. Resolution: decided D-3.
- C-8: Rows mark built files planned, for example `test_case` in `MEDULLA-CQ-CONN-R067.9` and the audit tests of `MEDULLA-CQ-CONN-R071`. Resolution: decided D-4.
- C-9: Some question rows have no case file, for example `MEDULLA-CQ-CONN-R041.1` and `MEDULLA-CQ-CONN-R053.1`. Resolution: decided D-5.
- C-10: `MEDULLA-CQ-CONN-R085.2` to `R085.6` name a call counter, a handshake and a removed orphan policy. The test does none of these. Resolution: decided D-6.
- C-11: `MEDULLA-CQ-CONN-R090` describes its code change as pending. The change is at `foreign_read.rs:556`. An older research section names `UnifiedQuery`. Resolution: decided D-7.
- C-12: Vocabulary rows differ from the ontology, for example the `kg:Machine` domain of `MEDULLA-CQ-CONN-R068.25`. Resolution: decided D-8.
- C-13: Rollups listed prerequisites, not children. Seven children listed their own rollup, which made cycles. Resolution: resolved MEDULLA-CQ-CONN-R039.
- C-14: Five rows held a bare `|` in a value list, which split the table cell. Resolution: resolved MEDULLA-CQ-CONN-R073.11.
- C-15: Shape violations and a dropped virtual table fail with a message and no code (`policy.rs:161`, `obda.rs:48`). Resolution: decided D-9.
- C-16: `tasks.md` held task `T280a`, a duplicate of `T288` that named another spec's row. Resolution: resolved MEDULLA-CQ-CONN-R084.7.
- C-17: Constitution R-III asks each row for budgets and a benchmark. The question rows state none. Resolution: decided D-10.

## Decisions

- D-1: `SOURCE_HELD` stays the specified held abstention in row text. No Refuses clause names it, because the engine never emits it. The delivery lane must emit one code.
- D-11: A Refuses clause names only codes the engine emits today. A held mapping refuses `SOURCE_APPROVAL_NOT_ADMITTED` (`foreign_catalog.rs:574`). Property rows refuse nothing with `ONTOLOGY_ORPHAN`, which checks classes only (`validation.rs:955`). Vocabulary rows trigger on catalog composition, because `ONTOLOGY_INVALID` comes from schema composition and not from a Uql read.
- D-2: The question rows keep their specified rules and answers. The clauses state what the served path does today. The delivery lane adds each rule to its case.
- D-3: The rows keep their specified provenance and abstention shapes. The clauses name the built coverage entry and provenance keys.
- D-4: The author leaves planned markers unchanged, because status is computed. A marker on a built file is a delivery-lane fix.
- D-5: A question row without a case file keeps its clauses from the row text, written with `must` or `should`.
- D-6: `MEDULLA-CQ-CONN-R085` keeps its specified evidence. The clauses state the built receipt and read-ledger checks.
- D-7: `MEDULLA-CQ-CONN-R090` now carries a Shape sentence that names the built helpers. The older notes stay as history under a superseded heading.
- D-8: Each vocabulary row keeps its text. Its clauses follow the ontology file, and the delivery lane reconciles the row.
- D-9: Rows whose path fails without a code say `Refuses: none.` or name the composing code. A coded refusal belongs to the delivery lane.
- D-10: The question rows inherit the federation read caps of the served Uql path. A benchmark row belongs to the delivery lane.

## Alternatives

- Rewrite each row to match the built code. Rejected: a row keeps its target, and a gap goes to Contradictions.
- One harness row per connector. Rejected: `MEDULLA-CQ-CONN-R067.9` holds one table-driven served test for every case.
- Keep the stray `Depends:` lines beside the table. Rejected: a line outside a row breaks the table, and the cell already holds the clause.

## Review

- Author: spec-readiness author agent CC
- Reviewer: spec-readiness reviewer agent RV-CC
- R-1: 53 Refuses clauses named `SOURCE_HELD`, which no engine path emits. Closed by: MEDULLA-CQ-CONN-R041.1 | decided D-11
- R-2: `ONTOLOGY_ORPHAN` was listed on property rows, but the orphan check covers classes only. Closed by: MEDULLA-CQ-CONN-R071.4 | decided D-11
- R-3: 38 vocabulary rows triggered on a served Uql read, while `ONTOLOGY_INVALID` comes from catalog composition. Closed by: MEDULLA-CQ-CONN-R069.2 | decided D-11
- R-4: The cache row listed `ONTOLOGY_INVALID` with no trigger that reaches it. The mapping attach refuses it, so the trigger now names the attach. Closed by: MEDULLA-CQ-CONN-R067.6
- R-5: Checked the question rows without a case file for invented behaviour. Columns, thresholds (730 days, z-score 3.0, seven days) and sources all come from row text. Closed by: MEDULLA-CQ-CONN-R053.1
- R-6: Checked the codes `ACCESS_DENIED`, `SOURCE_BINDING_MISMATCH`, `SOURCE_UNAVAILABLE`, `PLAN_SCOPE_UNVERIFIED` and `FOREIGN_READ_REPLAY` against the code. All are emitted on the cited paths. Closed by: MEDULLA-CQ-CONN-R090
