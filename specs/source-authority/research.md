# source-authority — Research

## Decision: Authority comes from the typed contract

**Decision.** `SourceAuthority` is detected from the typed `RecordContract` carried by `AttachApproved`. The Turtle path is removed (hard cutover). `medulla-handler-admin` gains the `medulla-virtual-graph` dependency, and the governed-ledger harness (`MEDULLA-SRC-AUTH-R003.6`) is built for the served test.

## Decision: where served SourceCoverage lives

**Decision.** The wire reply and its verdict type live in `medulla-identity-core-types` beside `AuthorityAudit`, which the reply embeds. `medulla-types` cannot see that crate. The handler lives in `medulla-handler-query-read`, and the `medulla-handler-query` dispatch calls it. Its context holds the request graph's core, the schema sources and the verified carrier. The foreign-source dispatch in `medulla-handler-sparql` has none of these. The verdict leaves as its own serializable struct with premises rendered to text; `CoverageResult` and `Premise` stay internal to selection. A source is connected only when the caller's own owner-scoped registry holds it. An approved mapping of the schema sources must also name it. The request graph is the selection partition, and the verified tenant is the selection scope. The two limits are the registry knobs `source_coverage.hop_budget` and `source_coverage.max_classes`.

## Decision: the native graph is the individual `vg:NativeGraph`

**Decision.** "Only the native graph may hold `system_of_record`" is checked by naming the native graph as one fixed `vg:SourceConnection` individual, `vg:NativeGraph`, declared in `virtual_graph-v1.ttl`. A `vg:SourceAuthority` row with `vg:recordRole "system_of_record"` must name it as its `vg:authoritativeSource`; a connected source cannot. The native graph's contract and mapping are ordinary data, so every other authority shape applies to its row unchanged. The role sets (`recordRole`, `syncDirection`, `conflictRule`) are closed by `sh:in`. One class has at most one `system_of_record` row per `vg:scopeTenant`.

## Decision: where the served sync proof runs, and how an approver finds the queue

**Decision.** The L3 proof of `SourceSync` runs in `medulla-handler-admin`'s served connector-pack harness, not in `medulla-handler-graph`: it needs the real signed dispatch, a pack import, source approval and the bounded foreign read, and that harness already hosts them with the full server. The test file sits at `crates/medulla-handler-admin-source-tests/src/connector_pack_served/source_sync.rs`. The router names the write-back queue in `SyncReport.queue_id` next to the queued proposal ids, because an approver must name the queue to approve and release it. A conflict is recorded as a `vg:SyncConflict` node (a `vg:SyncState` subclass carrying `vg:graphDigest`, `vg:sourceDigest` and `vg:conflictRuleApplied`) written inside the sync batch, so a failed batch leaves neither the state nor the conflict.

## Review

- Author: the crate-split spec lane, which re-pointed paths and added row clauses
- Reviewer: independent-review-split-B
- R-1: R012.9 named `Harness`, `pub(in crate::admin)` and `source_sync.rs:187`; the code has `SyncHarness`, `pub(crate)` and line 249. Closed by: MEDULLA-SRC-AUTH-R012.9
- R-2: R012.10 cited `reconcile` at `source_sync.rs:187` and named no Shape; `reconcile` is at line 249. Closed by: MEDULLA-SRC-AUTH-R012.10
**Decision.** The L3 proof of `SourceSync` runs in `medulla-handler-admin`'s served connector-pack harness, not in `medulla-handler-graph`: it needs the real signed dispatch, a pack import, source approval and the bounded foreign read, and that harness already hosts them with the full server. The test file sits at `crates/medulla-handler-admin-source-tests/src/connector_pack_served/source_sync.rs`. The router names the write-back queue in `SyncReport.queue_id` next to the queued proposal ids, because an approver must name the queue to approve and release it. A conflict is recorded as a `vg:SyncConflict` node (a `vg:SyncState` subclass carrying `vg:graphDigest`, `vg:sourceDigest` and `vg:conflictRuleApplied`) written inside the sync batch, so a failed batch leaves neither the state nor the conflict.

## Grounding

- Vocabulary: `crates/medulla-core/ontology/virtual_graph-v1.ttl:103` declares `vg:authoritativeSource`; `:165` declares `vg:trustMark`; `:173` declares `vg:NativeGraph`.
- Shapes: `crates/medulla-core/ontology/virtual_graph-v1.shapes.ttl:132` declares `vg:SourceAuthorityShape`.
- Attach seam: `crates/medulla-graph-schema-sources/src/lib.rs` (`attach_dynamic`) refuses `APPROVAL_CLAIM_REFUSED` at `:675` and `SOURCE_ROLE_UNKNOWN` at `:698`.
- Approved attach entry: `crates/medulla-handler-admin-schema/src/graph_schema/approved.rs:43` (`handle_gateway`) calls `crates/medulla-catalog-schema-types/src/graph_schema/approval.rs:109` (`verify_schema_approval`).
- Governed kind: `crates/medulla-harness-records/src/governed_change.rs` (`SOURCE_AUTHORITY_KIND`).
- Selection: `crates/medulla-virtual-graph/src/source_selection.rs:280` (`row_is_effective`), `:287` (`AuthorityRow`), `:675` (`select_sources_with`) and `:1277` (`audit_from`).
- Live read: `crates/medulla-virtual-graph/src/source_selection/live.rs:267` (`fixture_from_schema_sources`) and `:293` (`connected_sources_from_turtle`).
- Served SourceCoverage: `crates/medulla-protocol-types/src/protocol/method/method_10.rs:732` (variant), `crates/medulla-handler-query/src/query/dispatch.rs:273` (dispatch arm), `crates/medulla-handler-query-sql/src/query/source_coverage.rs` (handler).
- Served route: `crates/medulla-server-graph/src/dispatch/graph_pipeline/pipeline.rs:264` calls `route_query_gateway`, which calls `medulla_handler_query::query::try_handle` at `crates/medulla-server-graph/src/dispatch/graph_pipeline/gateway.rs:125`. That reaches the arm at `crates/medulla-handler-query/src/query/dispatch.rs:273`.
- Served proof: `crates/medulla-server-served-tests/src/tests/foreign_tenancy.rs:558` sends `Method::SourceCoverage` through the full server.
- Owner-scoped registry: `crates/medulla-handler-query-sql/src/query/source_coverage.rs` calls `registry_for`.
- Knobs: `crates/medulla-server-request-context/src/knob_config.rs` (`source_coverage.hop_budget`) and `:405` (`source_coverage.max_classes`).
- Wire types: `crates/medulla-identity-relations/src/authority_audit.rs` (`AuthorityAudit`) and `crates/medulla-identity-relations/src/source_coverage.rs` (the reply).
- Trust mark: `crates/medulla-virtual-graph/src/source_selection/trust.rs:28` (`TrustMark`), `:85` (`mark_for_origin`), `:15` (`TRUST_MARK_DOWNGRADE_REFUSED`).
- Trust stamp caller: `crates/medulla-handler-graph-gateway/src/graph_ops/gateway.rs:127` calls `crates/medulla-handler-graph-operations/src/graph_ops/gateway_graph.rs` (`stamp_trust_mark_if_applicable`).
- Sync rule: `crates/medulla-virtual-graph/src/source_sync.rs:209` (`SyncAdapter`), `:249` (`reconcile`), `:293` (`sync_batch`).
- Sync entry: `crates/medulla-server-router/src/dispatch/router/decision_plane.rs:92` routes `Method::SourceSync` to `crates/medulla-handler-graph-gateway/src/graph_ops/source_sync.rs:100` (`handle_source_sync`).
- Sync reply and refusals: `crates/medulla-source-types/src/source_sync.rs:72` (`SyncReport`) and `crates/medulla-method-contract/src/contract/server_error_code.rs` (`SYNC_SOURCE_NOT_SECONDARY` and siblings).
- Policy source bind: `crates/medulla-protocol-types/src/protocol/method/method_11.rs:1122` (variant), `crates/medulla-handler-graph-operations/src/graph_ops/policy_source.rs` (`bind`) and `:215` (handler).
- Data locations: `crates/medulla-virtual-graph/src/source_selection/live.rs:204` (`absorb`) and `crates/medulla-virtual-graph/src/source_selection.rs:325` (`DATA_LOCATION_INCOMPLETE`).
- Store: the graph is the only store; sync state is graph facts (MEDULLA-SRC-AUTH-R012.4).
- Contracts: `contracts/arbora-sources-used-block.md:3`, `contracts/arbora-policy-source-bind.md:3`, `contracts/scion-data-locations.md:3`.
- Cross-repo rows: ARBORA-FLEET-R052.3 consumes MEDULLA-SRC-AUTH-R007.4, ARBORA-OPS-R050.2.1 consumes MEDULLA-SRC-AUTH-R801.
- Cross-repo rows: SCION-CONNECTOR-CONTROL-R916.3 and PIPE-GATES-R014.7 feed MEDULLA-SRC-AUTH-R013.
- Same-repo rows: MEDULLA-FEDERATED-QUERY-R013 (owner-scoped catalog), MEDULLA-IDENTITY-R004 (scope registry), MEDULLA-DECISION-ENGINE-R615.3 (write-back queue).
- Precedence: `crates/medulla-virtual-graph/src/source_selection.rs:996` (`select_declared`) orders candidates by rank and records `Premise::FallbackFrom` at `:1135`; no function names a write target.
- Pack rank: `crates/medulla-virtual-graph/src/source_selection/live.rs:213` (`absorb`) gives every imported location rank 1 (`MEDULLA-SRC-AUTH-R013`), so two systems that hold one concept tie.
- Reply type: `crates/medulla-identity-relations/src/source_coverage.rs:108` (`SourceCoverageReply`) holds verdicts and an audit only.

## Assumptions

- A-1: Arbora supplies a verified principal and tenant on every served request. Status: resolved-by-fact `crates/medulla-handler-query-sql/src/query/source_coverage.rs:155` (the handler takes the carrier from the read authority and derives the tenant at `:161`). Decision: the handler scopes the registry by the verified carrier.
- A-2: The owner-scoped foreign catalog is the only registry of connected sources. Status: resolved-by-fact MEDULLA-FEDERATED-QUERY-R013. Decision: MEDULLA-SRC-AUTH-R004.6 builds the connected view from it only.
- A-3: The identity registry generates the approver scope. Status: resolved-by-fact `crates/medulla-identity-core-types/src/identity.rs:178`. Decision: MEDULLA-SRC-AUTH-R003.1 names the generated scope.
- A-4: A connector never makes an authority row effective. Status: resolved-by-fact `crates/medulla-graph-schema-sources/src/lib.rs:718` (a truthy `vg:approved` triple is refused at the attach seam, MEDULLA-SRC-AUTH-R003.2). Decision: pack and ingestion origins stay proposals.
- A-5: The served hot-path tests need a governed-ledger harness. Status: decided D-1. Decision: MEDULLA-SRC-AUTH-R003.6 builds it as test code only.
- A-6: Sync keeps no second store. Status: resolved-by-fact `crates/medulla-virtual-graph/src/source_sync.rs:293`. Decision: the sync batch carries state and changes as one graph write.
- A-7: An operator approves a precedence once per deployment. Status: decided D-10. Decision: the profile proposes and the governed change of `MEDULLA-SRC-AUTH-R003.3` approves.
- A-8: A caller can tell an outage from a missing system. Status: resolved-by-fact MEDULLA-FEDERATED-QUERY-R013. Decision: configured means an approved attachment in the owner-scoped catalog, and reachability is never part of it.

## Gap sweep

- crud: MEDULLA-SRC-AUTH-R003.3
- consumers: MEDULLA-SRC-AUTH-R007.4
- config: MEDULLA-SRC-AUTH-R004.6.1
- docs: n/a: the served methods carry their own wire documentation; this spec adds no user guide
- observability: MEDULLA-SRC-AUTH-R007.2
- security-privacy: MEDULLA-SRC-AUTH-R011.4
- performance: MEDULLA-SRC-AUTH-R012.10
- deploy: n/a: the change ships inside the engine image with no new service or migration step
- non-goals: n/a: the federated planner, pushdown and acceleration stay with their owning specs, as spec.md states

## Contradictions

- same-repo: C-1, C-2, C-4 to C-13
- cross-repo-index: none found; every cited cross-repository row is active in the index and named by a contract
- constitution: C-3
- ecosystem-boundaries: none found; the engine owns authority facts and decisions, and arbora only renders the block
- C-1: `plan.md` places the SourceCoverage handler in `medulla-handler-sparql` and cites stale lines. The code and this file place it in `medulla-handler-query-read`. Resolution: decided D-2.
- C-2: `data-model.md` named `crates/medulla-types/src/source_coverage.rs` for the reply. The reply lives in `crates/medulla-identity-relations/src/source_coverage.rs`. Resolution: resolved `data-model.md` now names the real file.
- C-3: Constitution R-III asks each row for latency and memory budgets. Most rows here are vocabulary, shapes or pure functions. Resolution: decided D-3.
- C-4: `vg:allowFallback` is declared twice in `crates/medulla-core/ontology/virtual_graph-v1.ttl:115` and `:145`. Resolution: decided D-4.
- C-5: MEDULLA-SRC-AUTH-R003.4 says effectiveness comes from origin, not the flag. `crates/medulla-virtual-graph/src/source_selection.rs:280` also requires `approved`. Resolution: decided D-5.
- C-6: MEDULLA-SRC-AUTH-R006.5 names typed reasons. `select_implicit` at `crates/medulla-virtual-graph/src/source_selection.rs:1187` always abstains `Unconnected` for one failing mapping. Resolution: decided D-6.
- C-7: MEDULLA-SRC-AUTH-R010.3 ranks an unroled connection after the three roles. `crates/medulla-virtual-graph/src/source_selection.rs:639` defaults it to `LiveTruth`. Resolution: decided D-6.
- C-8: MEDULLA-SRC-AUTH-R007.4 carries mode and reason into `sources_used`. `crates/medulla-ingest-job-types/src/supply_chain_report.rs` passes no watermark and drops the reason. Resolution: decided D-6.
- C-9: MEDULLA-SRC-AUTH-R011.3 stamps `BatchUpdate` ops. `crates/medulla-handler-graph-operations/src/graph_ops/gateway_graph.rs` has no `BatchUpdate` branch. Resolution: decided D-6.
- C-10: MEDULLA-SRC-AUTH-R012.8 says the report premises equal the authority premises. `crates/medulla-source-types/src/source_sync.rs:72` has no premises field. Resolution: decided D-6.
- C-11: MEDULLA-SRC-AUTH-R012.10 states time budgets. The bench asserts only the memory budget and reports the times. Resolution: decided D-7.
- C-12: The rows named stale lines, a removed function and wrong handler paths for SourceCoverage, SourceSync, queue_outbound and PolicySourceBind. Resolution: resolved the rows now cite the code, for example `crates/medulla-handler-graph-gateway/src/graph_ops/gateway.rs:215`.
- C-13: MEDULLA-SRC-AUTH-R002.1 named the attach seam as the shape check. `crates/medulla-handler-admin-schema/src/graph_schema.rs:857` runs it on `Attach` only. Resolution: resolved the R002 rows now name that path and `ONTOLOGY_INVALID`.

## Alternatives

- Detect authority from Turtle text in the attach path. Rejected: the typed contract is the one source, and the Turtle path is removed under hard cutover.
- Let a connector pack assert `vg:approved true`. Rejected: a connector may propose only; an operator approves.
- Choose between equal-rank sources by name order. Rejected: a name swap must change nothing, so the verdict abstains `Ambiguous`.
- Keep sync state in a side table. Rejected: the graph is the only fact store, and a failed batch must leave no state.
- Decide trust inside the run harness. Rejected: the engine stores the mark as a fact; the harness carries it and decides nothing.
- Precedence in agent prompts. Rejected: two agents could then write two lists.
- Precedence in connector code. Rejected: a connector never knows which other connectors exist.
- A new method for the write target. Rejected: the coverage read already orders the same candidates.
- Fallback of a write on a timeout. Rejected: the first system may have accepted the write, so the record would split.

## Decisions

- D-1: The governed-ledger harness of MEDULLA-SRC-AUTH-R003.6 is test code only. It uses served methods that exist.
- D-2: The rows, this file and the code govern the handler crate. The plan prose is stale and changes at its next edit.
- D-3: Bounded rows meet R-III through the two `source_coverage` knobs. The sync path names the nightly bench of MEDULLA-SRC-AUTH-R012.10.
- D-4: The duplicate `vg:allowFallback` declaration is a defect. The change that next touches MEDULLA-SRC-AUTH-R001.4 removes one copy.
- D-5: An effective row needs the approved flag and an origin other than Pack or Ingestion. The flag alone never suffices.
- D-6: The row text states the required behaviour. The code gap is delivery work of the named row, not a spec change.
- D-7: The nightly bench reports both times against the budget. It never gates a pull request, as the row states.
- D-8: MEDULLA-SRC-AUTH-R004.6 is a rollup parent by ID, so it lists MEDULLA-SRC-AUTH-R004.6.1. The child no longer lists its parent, which avoids a cycle.
- D-9: Trigger and Outcome clauses state what the code does today. The row body keeps the target, and D-6 tracks each gap.
- D-10: The core ships one precedence profile by system role. A deployment approves the rows it derives and may approve other ranks.
- D-11: An outage of the head authority refuses the write at the call. A fallback on an outage would leave two lists that no rule can merge.
- D-12: The `vg:recordRole` value of `MEDULLA-SRC-AUTH-R012` stays with the native graph. The profile uses rank, because an external system of record is an authority and not a second store.
- D-13: Gap sweep of this extension: crud: `MEDULLA-SRC-AUTH-R014.3`; consumers: `MEDULLA-SRC-AUTH-R014.4`; config: `MEDULLA-SRC-AUTH-R014.2`; docs: n/a: the ontology comments document the terms; observability: `MEDULLA-SRC-AUTH-R014.5`; security-privacy: `MEDULLA-SRC-AUTH-R014.3`; performance: `MEDULLA-SRC-AUTH-R014.4`; deploy: n/a: the module ships in the engine image; non-goals: n/a: the engine writes to no external system.

## Review

- Author: spec-readiness author agent SA
- Reviewer: spec-readiness reviewer agent SA-R
- R-1: 24 caller chains said the SourceCoverage handler was new and had no production caller. The handler is wired at the dispatch arm and proven served. Closed by: MEDULLA-SRC-AUTH-R004.6.1
- R-2: Rollups MEDULLA-SRC-AUTH-R003, R010, R011, R012 and R004.6 did not list their children. Closed by: MEDULLA-SRC-AUTH-R004.6
- R-3: MEDULLA-SRC-AUTH-R003 and R003.1 depended on prose, and R004.6.1 used a range. Closed by: MEDULLA-SRC-AUTH-R003
- R-4: The gate ignored bare relative Depends IDs, and R003.4 hid its ID in a code span. Closed by: MEDULLA-SRC-AUTH-R003.4
- R-5: MEDULLA-SRC-AUTH-R011.3 said the stamp runs in every build. The code compiles it only with the security feature. Closed by: MEDULLA-SRC-AUTH-R011.3
- R-6: MEDULLA-SRC-AUTH-R011.3 pinned the mark on a lowering only. The code pins it on every CAS that sets trust_mark. Closed by: MEDULLA-SRC-AUTH-R011.3
- R-7: MEDULLA-SRC-AUTH-R010.3 refused SOURCE_ROLE_UNKNOWN, but its trigger never reached the attach seam. Closed by: MEDULLA-SRC-AUTH-R010.3
- R-8: The R010.3 matrix cited unroled live truth as cover, against the row's target rule. Closed by: MEDULLA-SRC-AUTH-R010.3
- R-9: Clauses of MEDULLA-SRC-AUTH-R009.1, R009.2 and R009.4 named vendor products. Closed by: MEDULLA-SRC-AUTH-R009.1
- R-10: Three Outcome sentences exceeded 20 words. Closed by: MEDULLA-SRC-AUTH-R012.8
- R-11: The D-6 gaps C-6 to C-10 hold in the code, and each clause states current code. Closed by: decided D-9
- R-12: C-4 and C-5 hold: the duplicate term is identical, and effectiveness needs origin and flag. D-5 misnamed the origins. Closed by: decided D-5
- R-13: The research decision placed the handler in the dispatch crate, and Grounding cited a comment line. Closed by: MEDULLA-SRC-AUTH-R004.6.1
