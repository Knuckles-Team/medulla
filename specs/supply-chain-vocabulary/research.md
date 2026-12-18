# MEDULLA-SUPPLY-VOCAB — Research

Phase 0 of plan.md lists no open unknowns. This file records the grounding, assumptions and findings of the readiness pass.

## Grounding

- Entry point: `crates/medulla-graph-core/src/graph/schema_sources.rs:1764` registers the `supply_chain` core source with `shapes: None` at line 1767.
- Entry point: `crates/medulla-graph-core/src/graph/schema_sources.rs:1753` registers the `commercial` core source with its shapes companion.
- Entry point: `crates/medulla-graph-core/src/graph/schema_sources.rs:1340` registers the `infrastructure` core source with its shapes companion.
- Caller: `crates/medulla-server-api/src/schema_compose.rs:92` (`validate_entering_schema`) checks every composed schema and refuses with `SHAPES_INVALID` at line 161.
- Caller: `crates/medulla-virtual-graph/src/source_selection/live.rs:267` (`fixture_from_schema_sources`) reads the mapping fixtures of R005 and R006.
- Caller: `crates/medulla-h-mining/src/mining/gateway_derived.rs:281` dispatches `MineRiskPropagation` to `insight.rs:205` (`handle_risk_propagation`).
- Caller: `crates/medulla-h-mining/src/mining/impact.rs:273` (`handle_impact`) branches to `handle_ecosystem_impact` at line 334.
- Data store: none; the terms compile into the binary, and `crates/medulla-core/src/ecosystem.rs:69` reads the graph only.
- Refusal: `crates/medulla-h-mining/src/mining/impact.rs:357` maps `PackageRefusal::UnknownPackage` to `ECOSYSTEM_PACKAGE_UNKNOWN`.
- Refusal: `crates/medulla-h-mining/src/mining/impact.rs:310` declares `ECOSYSTEM_DEPTH_OUT_OF_RANGE`, and `insight.rs:226` refuses empty `nodes` with `INVALID_ARGUMENT`.
- Refusal: `crates/medulla-server-api/src/icv_guard.rs:580` gives typed codes to catalog and object-model shapes only.
- Report type: `crates/medulla-source-types/src/supply_chain_report.rs:48` declares `ContractCoverage`.
- Report handler: `crates/medulla-h-sparql/src/supply_chain_impact.rs:102` reads `analysis_snapshot` and filters by `node_visible`.
- Contract: `contracts/connector-class-resolution.md:1` and `contracts/commercial-mapping-acceptance.md:1`.
- Contract: `contracts/uptime-monitor-access.md:1` covers the R006 citation of the uptime monitor connector row.
- Existing rows: `MEDULLA-SUPPLY-VOCAB-R001.1.1` through `MEDULLA-SUPPLY-VOCAB-R009.6`.
- Cross-spec rows: `MEDULLA-CQ-XSRC-R011`, `MEDULLA-CQ-XSRC-R006.1`, `MEDULLA-CQ-XSRC-R008.3.1`, `MEDULLA-TYPED-PACKS-R802.1`, `MEDULLA-UNIFIED-DATA-PLANE-R030.1`, `MEDULLA-SRC-AUTH-R004.6.1`.
- Cross-repo rows: `CONN-ERPNEXT-AGENT-CONNECTOR-CONTENT-R002`, `CONN-SALESFORCE-AGENT-CONNECTOR-CONTENT-R002`, `CONN-CONTAINER-MANAGER-MCP-CONNECTOR-CONTENT-R003`, `CONN-UPTIME-KUMA-AGENT-CONNECTOR-CONTENT-R005`.

## Assumptions

- A-1: Every graph composes the core sources of `GraphSchemaSources::default()`. Status: resolved-by-fact `crates/medulla-graph-core/src/graph/schema_sources.rs:1764`. Decision: declaration rows trigger on core schema composition.
- A-2: Only the contract shape names a code in its violation message. Status: resolved-by-fact `crates/medulla-core/ontology/commercial-v1.shapes.ttl:19`. Decision: R003.5 names the two message codes, and the other shape rows state `Refuses: none.`
- A-3: The served methods reach handlers only after the dispatch chokepoint admits the caller. Status: decided D-8. Decision: authz cells cite the served row that tests the boundary.
- A-4: The connector file `container.ttl:83` cited by R002.4 lives in the connector repository. Status: decided D-9. Decision: the shared IRI is proven by the bound declaration test in this repository.

## Gap sweep

- crud: MEDULLA-SUPPLY-VOCAB-R005.9
- consumers: MEDULLA-SUPPLY-VOCAB-R008.1
- config: MEDULLA-SUPPLY-VOCAB-R009.3
- docs: n/a: each term carries its label and comment in the ontology file, and no guide covers core terms
- observability: n/a: declarations emit nothing, and the served rows reuse the existing dispatch trace events
- security-privacy: MEDULLA-SUPPLY-VOCAB-R005.9
- performance: MEDULLA-SUPPLY-VOCAB-R009.6
- deploy: n/a: the terms compile into the engine binary, and no service or store is added
- non-goals: n/a: spec.md lists source ingest, a new planning mechanism and model authoring as non-goals, with no row

## Contradictions

- same-repo: C-1, C-2, C-3, C-4, C-5, C-6, C-7, C-8, C-9
- cross-repo-index: C-10, C-13
- constitution: C-11
- ecosystem-boundaries: C-12
- C-1: Forty-eight rows cited old lines and names, for example `schema_sources.rs` lines 1162, 1155 and 893, `schema_compose.rs:84` and `live.rs:198`. Resolution: resolved MEDULLA-SUPPLY-VOCAB-R001.1.1; each row now cites the current line, shape name, fixture and namespace.
- C-2: R001.4 says production enforces the supply-chain shapes, but the `supply_chain` core source has `shapes: None` (`crates/medulla-graph-core/src/graph/schema_sources.rs:1767`). Resolution: decided D-1; see that decision below.
- C-3: R003.8 models order lines as `kg:suppliesItem` edges (`crates/medulla-core/ontology/commercial-v1.ttl:118`). That property has the domain `kg:Supplier` (`crates/medulla-core/ontology/supply_chain-v1.ttl:31`). Resolution: decided D-2; see that decision below.
- C-4: R003.4 declares `kg:supportsCapability` once, but `crates/medulla-core/ontology/commercial-v1.ttl` declares it at lines 87 and 110. Resolution: decided D-3; see that decision below.
- C-5: R003.13 and R003.15 ask for core imports, but `commercial-v1.ttl` has no `owl:imports`, unlike `supply_chain-v1.ttl:16`. Resolution: decided D-4; see that decision below.
- C-6: R003.9 depends on R003.8, but no property links an invoice to its order. Resolution: decided D-5; see that decision below.
- C-7: R005.2 maps orders to `kg:suppliesItem`, while its fixture maps them to `kg:PurchaseOrder` and derives the edge. Resolution: decided D-6; see that decision below.
- C-8: R009.3 named one refusal, but the handler also returns `ECOSYSTEM_DEPTH_OUT_OF_RANGE` and `INVALID_ARGUMENT`. Resolution: resolved MEDULLA-SUPPLY-VOCAB-R009.3; its Refuses clause names all three codes.
- C-9: R005.9 and R009.3 marked existing tests as planned, and test-spec.md listed them as absent. Resolution: resolved MEDULLA-SUPPLY-VOCAB-R005.9; the rows and test-spec.md now name the existing tests.
- C-10: R006 and R006.2 cited `CONN-UPTIME-KUMA-AGENT-CONNECTOR-CONTENT-R004`, which the cross-repository index does not hold. Resolution: resolved MEDULLA-SUPPLY-VOCAB-R006; the rows now cite the access-contract row `CONN-UPTIME-KUMA-AGENT-CONNECTOR-CONTENT-R005`.
- C-11: Article R-III asks every row for budgets and a benchmark, and only R009.6 states them. Resolution: decided D-7; see that decision below.
- C-12: Connectors own their mappings, but R005 and R006 keep mapping fixtures in this repository. Resolution: resolved MEDULLA-SUPPLY-VOCAB-R005; connector work moved to connector rows, and the fixtures here are test vectors.
- C-13: The connector row keys a monitor on `id` with a `hostname` column. The fixture `crates/medulla-core/tests/fixtures/vm_uptime.ttl:44` keys on `url`. Resolution: decided D-10; see that decision below.

## Decisions

- D-1: R001.4 and R002.7 keep the specified production enforcement. Wiring the companion is the remaining work of R001.4, and its status stays computed.
- D-2: R003.8 keeps its text. A line model that avoids typing the order as a supplier needs a new row.
- D-3: The two `kg:supportsCapability` declarations agree on domain and range, so composition accepts them. Removing one is a cleanup for R003.4.
- D-4: R003.13 and R003.15 keep the import requirement. The missing `owl:imports` is open work of R003.13.
- D-5: The R003.9 dependency orders the commercial declarations. No invoice-to-order property is specified, so none is added.
- D-6: The derived `kg:suppliesItem` edge meets the R005.2 mapping, so the row keeps its text.
- D-7: Declaration rows add no runtime path, so they state no budget. R009.6 carries the budget and the benchmark for the served path.
- D-8: The dispatch chokepoint owns authz. The served rows R005.9 and R009.3 test the tenant boundary.
- D-9: The connector repository owns `container.ttl`. This spec proves only that both files use the same IRI.
- D-10: The fixture keeps the `url` key, because the URL host is the service key. The connector change should expose `url` beside `hostname`.

## Alternatives

- Add the supply-chain shapes to production in this pass. Rejected: this pass edits spec text only, and the wiring belongs to the R001.4 change.
- Rewrite R003.8 to use the existing order-line class. Rejected: it changes the row meaning beyond what the code shows.
- Add budgets to every declaration row. Rejected: a declaration has no runtime path to measure.

## Review

- Author: spec-readiness author agent SCV
- Reviewer: spec-readiness reviewer agent SCV-R
- R-1: R001.4 and R002.7 state `Refuses: none.`, and `schema_sources.rs:1767` confirms `shapes: None`. Both rows keep the wiring as open work. Closed by: MEDULLA-SUPPLY-VOCAB-R001.4
- R-2: R006 and R006.2 newly cited a connector row without a seam contract. `contracts/uptime-monitor-access.md` now names both rows. Closed by: MEDULLA-SUPPLY-VOCAB-R006
- R-3: R001.1.1 said a product module owns `kg:suppliedBy`. The `trm` module declares it at `trm-v1.ttl:247`. Closed by: MEDULLA-SUPPLY-VOCAB-R001.1.1
- R-4: Twelve touched rows named third-party products in prose. Capability wording now replaces each name. Closed by: MEDULLA-SUPPLY-VOCAB-R005
- R-5: R003.17 joined its last two Depends IDs with "and". The clause is now a comma list. Closed by: MEDULLA-SUPPLY-VOCAB-R003.17
- R-6: C-3 cited `commercial-v1.ttl:118` for the `kg:suppliesItem` domain. The domain sits at `supply_chain-v1.ttl:31`. Closed by: decided D-2
- R-7: A-2 said no commercial shape carries a code. `commercial-v1.shapes.ttl:19` and `:23` emit the R003.5 codes. Closed by: MEDULLA-SUPPLY-VOCAB-R003.5
- R-8: The connector row and the R006.4 fixture use different monitor key fields. Closed by: decided D-10
- R-9: The Consumer line of `contracts/connector-class-resolution.md` did not parse. It now holds one line per connector row. Closed by: MEDULLA-SUPPLY-VOCAB-R005
- R-10: Sampled D-1, D-3, D-4 and D-6 against the code, and each holds. Closed by: MEDULLA-SUPPLY-VOCAB-R003.13
- R-11: R005.9 and R009.3 match their handlers, refusal codes and bound tests. Closed by: MEDULLA-SUPPLY-VOCAB-R009.3
