# MEDULLA-CQ-XSRC — Implementation plan

Governing spec: [spec.md](spec.md). Rows: [requirements.md](requirements.md).

## Summary

The engine answers one question over several connected sources by planning from the ontology's authority rows, reading each source at query time through its approved virtual mapping, and assembling one typed report. This plan adds no planner: it adds the seed authority rows, the linking relations, the report model, the two served methods and the acceptance tests on top of the existing source selection, federated query and unified data plane. Nothing in the query text names a connector.

```text
caller (arbora ask)
  -> Method::SupplyChainImpact / Method::CrossSourceQuestion   crates/medulla-protocol-types/src/protocol/method/method_10.rs
  -> try_handle                                                crates/medulla-handler-sparql/src/foreign_source_handlers.rs
  -> handle (new)                                              crates/medulla-handler-sparql/src/supply_chain_impact.rs, cross_source_question.rs
  -> select_sources_with                                       crates/medulla-virtual-graph/src/source_selection.rs
  -> report assembly                                           crates/medulla-ingest-job-types/src/supply_chain_report.rs
```

## Technical Context

- **Language/Version**: Rust 2021 edition on the pinned toolchain; Python 3.14 (floor 3.12) for served tests.
- **Primary Dependencies**: `crates/medulla-virtual-graph`, `crates/medulla-source-types`, `crates/medulla-handler-sparql`, `crates/medulla-federation`, `crates/medulla-identity-types` and `crates/medulla-core` (ontology modules). No new third-party dependency.
- **Storage**: None added. Source rows stay at the source; the methods write nothing.
- **Testing**: Rust tests under `crates/medulla-rdf/tests/` and `crates/medulla-core/tests/`, unit tests in the report and handler modules, served Python tests under `tests/federated/` and `tests/test_cq_xsrc_r009.py`; recorded fixtures, no live credential or network in the pull-request gate.
- **Target Platform**: Linux x86_64 and aarch64.
- **Project Type**: Handler, type and ontology additions to the existing engine crates.
- **Performance Goals**: A question over recorded fixtures finishes within the budget of `MEDULLA-FEDERATED-QUERY-R722`; the agent-claims latency is measured by `MEDULLA-DURABLE-KERNEL-R042.2`.
- **Constraints**: A wrong answer is a failure, not an abstention. An unavailable required source abstains by name. Each report item carries its source. No version suffix in a name.
- **Scale/Scope**: 46 leaf rows over 6 user stories, 9 `FR-` labels and 5 `SC-` labels.

## Constitution Check

- **R-I. The engine is native Rust and the only fact store**: pass. Questions run in the engine; external stores stay virtual-graph sources.
- **R-II. Every wait has a deadline**: pass. Each foreign read carries the deadline of the federated query contract.
- **R-III. Every row sets budgets and names a benchmark**: pass. `MEDULLA-DURABLE-KERNEL-R042.2` measures the agent-claims program.
- **R-IV. Crates are small, layered and cut over hard**: pass. Handlers sit in `medulla-handler-sparql`, types in `medulla-source-types`, selection in `medulla-virtual-graph`; no handler calls a sibling handler.
- **Organization standards**: pass. Rows follow the spec standard, the ecosystem boundaries and the wording standard.

## Project Structure

```text
crates/medulla-core/ontology/                      existing: supply_chain-v1.ttl, infrastructure-v1.ttl, commercial-v1.ttl and shapes
crates/medulla-virtual-graph/src/                  existing: source_selection.rs, supply_chain_impact.rs
crates/medulla-source-types/src/                   existing: supply_chain_report.rs; new: cross_source_report.rs
crates/medulla-identity-types/src/                 existing: authority_audit.rs (NotUsedReason, AuditSourceMode)
crates/medulla-handler-sparql/src/                       existing: foreign_source_handlers.rs; new: supply_chain_impact.rs, cross_source_question.rs
crates/medulla-federation/src/federation_opt/      existing: run.rs, trace.rs; new: same_as_join.rs
crates/medulla-protocol-types/src/protocol/method/ existing: method_10.rs gains two variants
crates/medulla-capabilities/src/domains/query.rs   existing: policy rows for the two methods
crates/medulla-rdf/tests/                          existing: xsrc_supply_chain_query.rs and acceptance; new seed fixtures
tests/federated/                                   new: served tests and recorded responses
```

New files that rows add are marked `new` in their own `Shape:` sentence.

## Phase 0: Research

No unknowns that block planning; no research.md. Which connected sources exist on the day of the live run is unknown from this repository; that run belongs to Arbora (`ARBORA-FLEET-R052.2`).

## Phase 1: Design

Design answers:

- **Owner.** Medulla. Source selection and the authority resolution live in `crates/medulla-virtual-graph` (`src/source_selection.rs`, `src/supply_chain_impact.rs`); report shapes in `crates/medulla-ingest-job-types` (`src/supply_chain_report.rs`); served dispatch in `crates/medulla-handler-query` (`crates/medulla-handler-query/src/query/dispatch.rs`). The `vg:SourceAuthority` vocabulary is owned by specs/source-authority.
- **Cohesion.** One class-only selection path: every competency question resolves through `select_sources_with`, and one answer family per question, so all reports share the same authority resolution and abstention.
- **Dependency direction.** `medulla-handler-query` and the report builders point down into `medulla-virtual-graph` and `medulla-ingest-job-types`; no kernel crate depends on a handler.
- **Interface depth.** Few entry points: `select_sources_with` for selection and the served competency answer. A new question family adds a case to the existing dispatch, not a new method.
- **Special cases.** An unconnected rank-1 source abstains as `Unconnected`; a fallback needs `vg:allowFallback`; a subclass declaration serves its subclasses through entailment; effective only while its mapping is approved.
- **State.** The graph holds all state: source connections, authority links and approved mappings. Selection and report building keep nothing between calls.
- **Environment.** Authority rank and fallback are graph data, not environment knobs; the plan reads no environment variable.

- **Owner**: medulla (native Rust). The cross-source rows own the ontology
  vocabulary, the served reads and the typed refusals; Arbora owns the served
  operations that call them; the connector repositories own their operation
  contracts.
- **Cohesion**: the vocabulary module, its shapes companion and the catalog
  import change together; the source-authority rows and the join queries
  change together for one answer; the served handler family changes for the
  wire contract and stays apart.
- **Dependency direction**: the link-keys vocabulary depends only on core
  classes; the engine's reasoner and the certification read its declarations;
  the served reads depend on source selection, never the reverse; medulla
  never imports the connector SDK, so the census test pins the SDK's contract
  property list with a citation instead of an import.
- **Interface depth**: none. The link-keys public surface
  is the property IRIs, the chain axioms and the shapes; the inverse
  materialization, the chain pass and the native-label projection are reached
  only through `RunDatalogReasoning`.
- **Special cases**: a property whose reference relationship doubles as the
  derived property is declared once with union domain and range, so no
  typing fires on either form; a ledger class with no core home is either
  dropped from the union or given a core home in the module, never invented
  silently; `requiresNutrient` keeps its own derivation and gets no link-key
  chain; blank-node chain elements never fire, so both inverses are named
  properties.
- **State**: the vocabulary and shapes are immutable data with no runtime
  state, shipped in the wheel through the existing ontology packaging; the
  derived edges carry the reasoner's inference stamps, no new stored type.
- **Environment**: no new runtime dependency for the landed rows (Turtle
  data, existing registration and packaging).

The rules below bind every row.

1. **Reuse, never a second planner.** Source selection is `select_sources_with`; the served consumer is the handler family of `MEDULLA-SRC-AUTH-R004.6.1`.
2. **Authority is data.** A `vg:SourceAuthority` links a `vg:SourceConnection` to an ontology class by `vg:authoritativeSource` and `vg:authorityFor`, with `vg:authorityRank` and an optional `vg:allowFallback`. Subclass entailment lets a superclass declaration serve its subclasses. It is effective only while its mapping is approved. The vocabulary is owned by `specs/source-authority`.
3. **Class-only queries.** A question names ontology classes; a test fails if the text contains a connector name.
4. **Typed abstention, never a silent gap.** An unconnected rank-1 source is `Unconnected`; a fallback needs `vg:allowFallback`.
5. **Planned means planned.** `Method::SourceCoverage` (`MEDULLA-SRC-AUTH-R004.6.1`) and the two new methods are cited as planned until their rows land.

Pre-untangled design, one line per answer.

- **Owner.** Medulla: the authority rows, linking relations, report model and acceptance tests of this spec; the planner, virtual-graph execution and reasoning are owned by `specs/federated-query-and-reasoning` and `specs/unified-data-plane`; the served door is Arbora's.
- **Cohesion.** Each competency question is a fixture plus an acceptance test over existing served methods; a question changes with its fixture and nothing else.
- **Dependency direction.** Acceptance tests depend on the served methods; no production code depends on a fixture.
- **Interface depth.** None: no row adds a public surface beyond the served methods of the owning specs.
- **Special cases.** None: every question runs through the same served methods; a missing source is a typed abstention and a missing ontology an empty answer.
- **State.** None; fixtures and reports are values.
- **Environment.** Credentials of fixture sources come from `env://` locators set at run time; no fixture holds a secret.

### Existing system and reuse

Found in `crates/medulla-core/ontology/`: `vg:SourceConnection`, `vg:MetadataContract`, `vg:VirtualMapping` with `vg:mapsOntologyClass` and `vg:approved` (`virtual_graph-v1.ttl`, shapes in `virtual_graph-v1.shapes.ttl`); `:Service`, `:Host`, `:ContainerImage`, `:Incident`, `:runsOn`, `:affectsEntity` and the host reading terms (`infrastructure-v1.ttl`); `:Supplier`, `:SupplyChainItem`, `:SoftwareComponent`, `:ComponentVersion`, `:Vulnerability`, `:usesComponent`, `:suppliesService` (`supply_chain-v1.ttl`); `:CustomerContract` and `:coversService` (`commercial-v1.ttl`); `:BusinessCapability` and `kg:Change` (`archimate-v1.ttl`). Already built and cited, not rebuilt: ontology-driven source selection (`MEDULLA-FEDERATED-QUERY-R072`), operation-bound API and MCP sources (`MEDULLA-FEDERATED-QUERY-R073`), SQL pushdown (`R046`, `R069`), R2RML virtual graphs (`MEDULLA-UNIFIED-DATA-PLANE-R005`, `R006`), the approval-gated mapping vocabulary (`R037`), entity-resolution proposals (`R030`) and freshness (`R038.1`).

### Architecture

The authority declaration is data in the graph. `select_sources_with` reads it and ranks mappings; the federated planner executes only the chosen mappings; the report is assembled from the rows and the premises.

Concepts and sources (judgement where noted; seed rows, not engine behavior):

| Concept | Rank 1 | Rank 2 | Basis |
|---|---|---|---|
| Supplier, purchase item | erpnext-mcp | leanix-mcp | transactional procurement over catalogue (judgement) |
| Third-party risk | ciso-assistant-mcp | onetrust-mcp | judgement |
| Customer account, contract | salesforce-mcp | twenty-mcp | judgement |
| Container image | dockerhub-mcp | github-mcp | registry says what an image is (judgement) |
| Vulnerability | gitlab-mcp | github-mcp | judgement |
| Service health | uptime-mcp | lgtm-mcp | judgement |
| Service identity | servicenow-mcp (CMDB) | leanix-mcp | judgement |
| Deployed workload, placement | container-manager-mcp | portainer-mcp | judgement |
| Host hardware | systems-manager-mcp | caddy-mcp / technitium-dns-mcp (ingress and names only) | judgement |
| Business capability | leanix-mcp | archimate-mcp | judgement |
| Incident, change | servicenow-mcp | erpnext-mcp | judgement |

### Interfaces and data model

Types and ontology additions are in [data-model.md](data-model.md). Linking relations: `:suppliesItem` (supplier to procurement item), `:usesComponent` (service to component version), `:publishedBy`, and `:suppliesService` as the chain supplier to service. Entity resolution reuses `MEDULLA-UNIFIED-DATA-PLANE-R030`: proposals are inactive until approved, and a join never crosses an unapproved link. Fresh-data decision: no migration; new terms only.

Report: `SupplyChainImpactReport { service_impacts[{service, items[{supplier, component_version, vulnerability?, impact_kind, source}]}], sources_used[{source, class_served, authority_premise}], abstentions[...] }`.

### Live integration path

Question, then the Arbora intent tool (Arbora repository), then the Medulla handler reading authority rows through `select_sources_with`, then the federated planner over approved virtual mappings and operation-bound connectors, then report assembly. Capability coverage (`MEDULLA-DECISION-ENGINE-R126`) answers which components can serve a task; this spec answers which data source is authoritative for a concept.

### Risks, alternatives, and decisions

- Judgement: the source rankings above are proposed, not discovered; the ontology makes them changeable without code.
- Risk: connector operation contracts for erpnext, uptime and container-manager may lag (cross-repo; `MEDULLA-CQ-XSRC-R002.7`, `R003.4`, `R003.5`).
- Alternative rejected: naming connectors in the query. It fails the exit gate (the served swap test `MEDULLA-SRC-AUTH-R009.4`).
- Entity resolution quality for vendor names is unproven; approval gating bounds the risk.

**D7. Approved links are graph edges; the join is a traversal (`MEDULLA-CQ-XSRC-R004.5`).** `ApproveEntityLink` is the only writer of an attached-record `owl:sameAs` edge, and a UQL `TRAVERSE -[:`owl:sameAs`]-` is the one cross-source join over it. `foreign_scan` keeps its id-equality join; node ids carry the application, so that join never pairs two applications. A host-driven multi-source foreign read joins through the same edges: the served foreign leg gives each row the canonical id of its approved `owl:sameAs` component (smallest node id of `<source>:<row id>`, read once at bind time by a walk over the rows' incident edges, for two or more executions only), so the `JOIN` intersect pairs exactly the approved links. No proposal store exists, so no answer lists unapproved candidates.

**D8. The authority premise is not copied into the fragment trace (`MEDULLA-CQ-XSRC-R005.6` retired).** Source selection is served by `Method::SourceCoverage` and `Method::CrossSourceQuestion`; a foreign fragment reads the named source and records mapping digest and pushed request fields only.

**D9. Per-row evidence is its own stage, `EVIDENCE EACH` (`MEDULLA-CQ-XSRC-R009.6`).** `EVIDENCE FOR <id>` keeps its seed-or-filter meaning; `EVIDENCE EACH` maps every input row to its supporting nodes (`Op::EvidenceForEach`). A keyword after `FOR` would collide with a bare claim id.

**D3. Canonical change vocabulary: reuse `kg:Change`, no commercial `kg:ChangeRequest`.** `kg:Change` in `archimate-v1.ttl` is the ServiceNow change request and is a subclass of `kg:BusinessProcess`. The `service_operations-v1.ttl` module keeps its distinct `kg:ChangeRequest` for IT4IT `:touches` semantics. `MEDULLA-SUPPLY-VOCAB-R003.6` records the cross-spec decision for `MEDULLA-CQ-XSRC-R008.3.1`.

**D5. Shared supplier and item relation: `:suppliesItem`, no `:suppliedBy` redeclaration.** `kg:suppliesItem` links `kg:Supplier` to `kg:SupplyChainItem`. Existing `kg:suppliedBy` declarations remain source-owned, including the ERPNext purchase-order relation (`MEDULLA-CQ-XSRC-R002.1`).

**D6. Service-to-capability relation: `kg:supportsCapability`.** `kg:supports` (`core-foundation-v1.ttl`) is the evidence-to-claim link, not a service-to-capability relation, and no archimate relation carries service to capability. The commercial shapes target `kg:supportsCapability` (Service to BusinessCapability), so `MEDULLA-CQ-XSRC-R008.2.3` uses it.

**D10. Link-key rows are filed here, not in the world-view family (`MEDULLA-CQ-XSRC-R013` to `R028`).** The gap ledger routes vocabulary rows to `specs/world-view-ontology`, but that family is the spatial world-view vocabulary (districts, buildings, rooms, streets) for the served city view; link-key vocabulary does not belong to it. This family already owns the cross-source linking relations (`MEDULLA-CQ-XSRC-R004.5` approved links) and the cross-connector joins, so the link-key foundation and the per-contract derived properties are filed here as `R013` to `R028`. The rows cite the scion-sdk link contract registry as the property-list authority in prose; the `SCION-SOURCE-INGEST-R926` rows are not filed in this repo yet, so no `contracts/` seam names them — the seam lands with the rows that file them.

**D11. Link-key derivation runs over named inverse helpers (`MEDULLA-CQ-XSRC-R013` to `R028`).** The chain pass projects chain elements through the native relationship label and skips blank-node elements, so a chain element written as `[ owl:inverseOf … ]` never fires (the supply-chain `suppliesServiceViaHost` chain is the dead precedent). The module therefore declares the two inverse helpers as named properties: `linkKeyRecord` (inverse of `hasLinkKey`) and `timelineRecord` (inverse of `timelineOf`). A chain cannot name the contract of the key it crosses, so each peer contract that derives a property has its own pair below the general one (`hasHostKey` and `hostKeyRecord` for `sameHost`); a chain over (`hasLinkKey`, `linkKeyRecord`) would derive every peer property from every shared key. Domain and range unions are blank-node `owl:unionOf` lists wherever a property has more than one class or doubles as its own reference relationship; the engine keeps only named-node domain and range for typing inference, so a union never mis-types a record, and the catalog generator still lists the property.

### Agent memory acceptance question

`MEDULLA-CQ-XSRC-R009` is the acceptance question for the agent-memory substrate. It composes `MEDULLA-FEDERATED-QUERY-R720` stages with `MEDULLA-DECISION-ENGINE-R700.7` contradiction records. Arbora serves the program through `ARBORA-OPS-R018`; `MEDULLA-DURABLE-KERNEL-R042.2` measures its latency.

### North star

One engine, medulla, holds all facts. There is no second database and no sync. External stores are virtual-graph sources reached through connectors. The exit gate is competency questions: the ontology answers how to execute a task and produces cross-source reports from connector virtual graphs.

### Delivery phase

Rows `MEDULLA-CQ-XSRC-R012.1` and `MEDULLA-CQ-XSRC-R012.2` serve P5. They supply the engine side of `ARBORA-ACCEPTANCE-R006.7`.

Rows `MEDULLA-CQ-XSRC-R051.1` to `MEDULLA-CQ-XSRC-R051.3` are the exit gate of the headline capability "reasoning over any data". The question is answered only by entailment across a bound virtual graph (`MEDULLA-UNIFIED-DATA-PLANE-R940`) and one connector's ingested records, under an attached ontology (`MEDULLA-FEDERATED-QUERY-R941`), and explained by reference (`MEDULLA-FEDERATED-QUERY-R943`, `MEDULLA-FEDERATED-QUERY-R944`). The journey calls production methods only; the planner endpoint is the one test seam. They supply the engine side of `ARBORA-ACCEPTANCE-R006.9`.

## Phase 2: Task approach

`tasks.md` holds one task per leaf row, producers first: vocabulary and seed rows, then linking, planning, the report model, the served methods and the acceptance rows. Rows that edit the same file run in sequence; rows of different crates run in parallel. The served-handler rows depend on `MEDULLA-SRC-AUTH-R004.6.1`.

## Complexity Tracking

none

## Build contract

- `cargo clippy --workspace --all-targets -- -D warnings` and `cargo fmt --check` pass for every touched crate.
- The architecture, complexity and duplication gates of `.config/pre-commit.yaml` pass with no baseline entry and no suppression.
- Every ontology module that a row changes still loads through `GraphSchemaSources::default()` and passes its shapes check.
- A public item added by a row has a non-test caller under a handler or server crate (`MEDULLA-CONTRACT-R055`).
- Served tests use recorded fixtures and need no live credential or network.
- Spec rows pass `spec-standard`, `plan-conformance` and `spec-decomposition` with zero findings.

## Production caller chain

- `Method::UnifiedQuery` to `route_query_gateway` (`crates/medulla-server-graph/src/dispatch/graph_pipeline/gateway.rs`) to `medulla_handler_query::query::try_handle` to `dispatch_sql_query` (`crates/medulla-handler-query/src/query/dispatch.rs:127`) to `handle_unified_query` (`crates/medulla-handler-query-sql/src/query/sql_read.rs:309`) to `foreign_scan` (`crates/medulla-federation/src/federation_opt/run.rs:26`), which reads the approved virtual mappings.
- `Method::Uql` to `dispatch_sql_query` to `handle_uql` (`crates/medulla-handler-query/src/query/uql_statement.rs:17`), the entry of the agent-claims program.
- `Method::SourceCoverage` (planned, `MEDULLA-SRC-AUTH-R004.6.1`) to `crates/medulla-server-graph/src/dispatch/graph_pipeline/pipeline.rs` to `medulla_handler_sparql::foreign_source_handlers::try_handle` to `source_coverage.rs::handle` (planned) to `select_sources_with` (`crates/medulla-virtual-graph/src/source_selection.rs:596`), the first production caller of source selection.
- `Method::SupplyChainImpact` and `Method::CrossSourceQuestion` (new) to the same `try_handle` to `supply_chain_impact.rs::handle` and `cross_source_question.rs::handle` (new) to `select_sources_with` and the report assemblers of `crates/medulla-source-types/src/`.
- `GraphSchema.AttachApproved` (`crates/medulla-handler-admin-schema/src/graph_schema/approved.rs`) attaches the seed rows under `Operator` origin.
- Obsolete paths to delete: none; every row adds to an existing path.

### Hardening decisions (3.3.7)

- **D9. Join grounding lives in the lower crate and drops the bench (`MEDULLA-CQ-XSRC-R004.6`).** `check_joins` is in `medulla-ingest-job-types` because both report assemblers call it; the nightly bench is rejected because the crate has no bench harness and a unit test over 10,000 candidates proves the linear bound.
- **D10. The showcase walks ride the existing method (`MEDULLA-CQ-XSRC-R040` to `R047`).** Each walk is one more closed question name of `CrossSourceQuestion`; a new served method per question is rejected because it would add 8 methods for one report shape. A MISSING hop is a `Disconnected` abstention inside a report, and the report withholds every check and action item while a hop is MISSING; refusing the whole call is rejected because the competency question asks which joins are missing.
- **D11. The hop tables are public engine data (`MEDULLA-CQ-XSRC-R040`).** `data/showcase_walks.json` is the one source for Rust and Python; copying a private catalogue is rejected, and statistical and prover checks report `deferred` instead of running inside the walk.
- **D12. `requiresNutrient` stays chain-free (`MEDULLA-CQ-XSRC-R050`).** The nutrient join reads the shared key node, following `MEDULLA-CQ-XSRC-R027`; adding a peer chain is rejected because it contradicts the declared domain and range.
- **D13. The join questions read committed edges only (`MEDULLA-CQ-XSRC-R029.1`).** An approved edge or a key node edge is read from the graph; a similarity or label match is rejected, so an unlinked pair is `NotConnected`.
- **D14. `shopping-item-link` is engine-local until the scion-sdk registry names it (`MEDULLA-CQ-XSRC-R031`).** The census of `MEDULLA-CQ-XSRC-R028` is bumped to 17 contracts with `listsItem` (decided 2026-12-18); the scion-sdk contract row for `shopping-item-link` is an external row, recorded for its owner, and until it lands the census list in the test is the authority for the 17th name.


## Cross-repo seams

- Served supply-chain impact method: `MEDULLA-CQ-XSRC-R011` provides, `ARBORA-FLEET-R052.1` consumes. Contract: [supply-chain-impact-method.md](contracts/supply-chain-impact-method.md).
- Connected-source list for the live run: `ARBORA-FLEET-R052.2` provides, `MEDULLA-CQ-XSRC-R007.2` consumes. Contract: [connected-source-list.md](contracts/connected-source-list.md).
- Connector operation contracts for the mapping fixtures: `CONN-UPTIME-KUMA-AGENT-CONNECTOR-CONTENT-R003`, `CONN-ERPNEXT-AGENT-CONNECTOR-CONTENT-R002` and `CONN-CONTAINER-MANAGER-MCP-CONNECTOR-CONTENT-R003` provide, `MEDULLA-CQ-XSRC-R003.4` consumes. Contract: [connector-operation-contracts.md](contracts/connector-operation-contracts.md).
- UQL operation behind the agent-claims acceptance: `ARBORA-OPS-R018` provides, `MEDULLA-CQ-XSRC-R009` consumes. Contract: [arbora-uql-operation.md](contracts/arbora-uql-operation.md).
- The reasoning-over-any-data scenario: `MEDULLA-CQ-XSRC-R051` provides the fixture and the engine side, `ARBORA-ACCEPTANCE-R006.9` consumes it through arbora `ask` and `why`. Contract: [reasoning-over-any-data-scenario.md](contracts/reasoning-over-any-data-scenario.md).
- Competency run record: `MEDULLA-CQ-XSRC-R060` provides, `PIPE-PAGES-R118` consumes. Contract: [competency-run-record.md](contracts/competency-run-record.md).

### Withdrawn verification evidence

- `MEDULLA-CQ-XSRC-R005.7`: The row was named by a commit that corrected the link key ontology it depends on; the join planner and its test are not written, so acceptance stays open until that planned test is written and bound.
