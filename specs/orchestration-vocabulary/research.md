# orchestration-vocabulary — Research

## Decision: Per-turn usage rides the committed run completion

**Decision.** Per-turn timings ride `RunCompletionInput.timings` (`crates/medulla-work-types-orchestration/src/run_completion.rs`) on each committed run (`MEDULLA-ORCH-VOCAB-R814`). The session read assigns turn indexes by commit sequence (`MEDULLA-ORCH-VOCAB-R805`). There is no `DecisionLog` entry and no separate `SessionTimingRecord`. `SessionUsage` is computed from the committed runs and never stored, so it cannot drift from them. This replaces the earlier append-only record decision (C-1).

## Decision: Usage totals read the pinned price table as a graph node and page by a client-composed cursor

**Decision.** `run_trace_usage` (`MEDULLA-ORCH-VOCAB-R010.101`) takes the `PriceTable` revision as a request parameter and reads the `PriceTable` node with that `revision` from the same snapshot as the traces; it does not follow a champion pointer, so a replayed query prices identically. The counters are their own `UsageCategory` set on the trace rather than `SessionUsage`, because a trace is immutable and the session record is per turn. Totals are channels of `UqlResult::Rows`; values are exact up to 2^53 minor units, far above any real total. `UqlResult::Rows` carries no next-cursor field and adding one would change every construction site and the wire, so the cursor is composed by the client from `snapshot_revision` and the last row id, and a cursor from another snapshot refuses `USAGE_CURSOR_STALE`. The page ceiling is the registry knob `orchestration_limits.page_size_max`, shared with R004.6.3 and R009.101.2.

**Rationale.** Pinning by parameter keeps the query a pure function of its inputs; unknown stays null with a reason so a missing rate is never read as free.

## Review

- Author: the crate-split spec lane, which re-pointed paths and added row clauses
- Reviewer: independent-review-split-B
- R-1: R014.3 Budget named a `schema_compose` benchmark under `crates/medulla-server-api/benches/`; no such benchmark exists. Closed by: MEDULLA-ORCH-VOCAB-R014.3
- R-2: R014.3 marked `every_dmn_class_has_one_core_parent` planned, but the test exists. Closed by: MEDULLA-ORCH-VOCAB-R014.3
- R-3: R005.5 cited `facts.rs:335`; the `ModelProfile` facts variant starts at line 332. Closed by: MEDULLA-ORCH-VOCAB-R005.5
## Grounding

- Schema entry point: `core_specs` (`crates/medulla-graph-schema-sources/src/lib.rs`) embeds the core sources. They include `orchestration` (`:1385`), `orchestration-shapes` (`:1396`), `capability` (`:1123`), `dmn` (`:1143`), `state_machines` (`:1407`), `sdd` (`:1505`), `swarm-topology` (`:1615`) and `swarm-topology-shapes` (`:1624`).
- Schema composition: `validate_and_compose` (`crates/medulla-server-api/src/schema_compose.rs:61`) and `compose_validated_sources` (`crates/medulla-server-api/src/schema_compose.rs:100`).
- Ontology files: `crates/medulla-core/ontology/orchestration-v1.ttl:16` (`:TaskStep`) and `crates/medulla-core/ontology/orchestration-v1.shapes.ttl:49` (`:TaskStepShape`).
- Node write: `try_handle_gateway` (`crates/medulla-h-graph-gateway/src/graph_ops/gateway.rs:57`) calls `direct_add_node_checked` (`crates/medulla-h-graph-ops/src/harness_admission.rs`).
- Run-trace admission: `harness_add_node_admission` (`crates/medulla-h-graph-ops/src/harness_admission.rs`) and `validate_run_trace_node` (`crates/medulla-h-graph-ops/src/harness_admission.rs`).
- Step records: `step_digest` (`crates/medulla-result-types/src/outcome_bundle.rs:177`) and `validate_step_records` (`crates/medulla-result-types/src/outcome_bundle.rs:219`).
- Envelope write: `dispatch_change_envelopes` (`crates/medulla-server-graph/src/dispatch/change_envelope.rs:18`) and `harness_boundary_envelope` (`crates/medulla-server-graph/src/dispatch/change_envelope.rs:583`).
- Read: `Method::Uql` (`crates/medulla-h-query/src/query/dispatch.rs:402`) reaches `handle_uql` (`crates/medulla-h-query/src/query/uql_statement.rs:28`).
- Statement table: `HARNESS_QUERIES` (`crates/medulla-mutation-types-harness-metrics/src/harness_metrics.rs`).
- Assembly: `handle_agent_assemble` (`crates/medulla-h-decide-runlog/src/decide/assemble.rs:25`) and `assemble_for` (`crates/medulla-h-decide-runlog/src/decide/assemble.rs:73`).
- Commit: `handle_decision_commit` (`crates/medulla-h-decide-commit/src/decide/commit.rs`).
- Spec folders: `route_repository_index` (`crates/medulla-server-graph/src/dispatch/graph_pipeline/repository_index.rs:439`).
- Agent Library projection: `src/main.rs:614` starts `spawn` (`crates/medulla-h-admin-content/src/agent_library_projection.rs`).
- Run completion: `RunCompletionInput` (`crates/medulla-work-types-orchestration/src/run_completion.rs`).
- State machines: `TransitionRefused` (`crates/medulla-types-contract/src/transition_refused.rs`) and `WorkItemStatus::apply` (`crates/medulla-work-types-orchestration/src/work_item_machine.rs`).
- Refusal taxonomy: `ServerErrorCode` (`crates/medulla-types-contract/src/contract/server_error_code.rs`) and `HarnessVocabularyErrorCode` (`crates/medulla-work-types-orchestration/src/orchestration/errors.rs`).
- Knob: `orchestration_limits.page_size_max` (`crates/medulla-server-api-knob-config/src/knob_config.rs`).
- Existing rows: MEDULLA-DECISION-ENGINE-R036 (`AgentAssemble`), MEDULLA-DECISION-ENGINE-R127.2.1 (`GuardrailRule`), MEDULLA-DECISION-ENGINE-R805.3 (champion pointer), MEDULLA-TYPED-PACKS-R048.2 (`MeasuredFact`), MEDULLA-CQ-ORCH-R008 (committed assembly).
- Cross-repo rows: ARBORA-OPS-R021.4.4, ARBORA-OPS-R059, ARBORA-OPS-R050.2, ARBORA-OPS-R885, MERISTEM-HARNESS-CYCLE-R064, MERISTEM-HARNESS-CYCLE-R071, MERISTEM-HARNESS-CYCLE-R072, MERISTEM-HARNESS-CYCLE-R074, MERISTEM-RUN-R001.8, SCION-SOURCE-INGEST-R013, SCION-CONNECTOR-CONTROL-R052.1.

## Assumptions

- A-1: The orchestration terms load through the existing core source list, with no new loader. Status: resolved-by-fact `crates/medulla-graph-schema-sources/src/lib.rs:1161` (`core_specs`). Decision: every ontology row reuses `core_specs` and `compose_validated_sources`.
- A-2: A run trace has one write path. Status: resolved-by-fact `crates/medulla-h-graph-ops/src/harness_admission.rs:1122` (`harness_add_node_admission`). Decision: run-trace, step, window, unit and gap checks extend `harness_add_node_admission`, and no second trace store exists.
- A-3: Per-turn usage needs its own record. Status: decided D-1. Decision: timings ride `RunCompletionInput.timings` and the session read derives turns.
- A-4: Harness vocabulary refusals use upper-snake wire codes. Status: decided D-3. Decision: the codes stay as the code emits them, and the affected rows name them in Outcome.
- A-5: A cited `file:line` stays current. Status: decided D-4. Decision: cites follow the code at this revision, and the row text was corrected where it drifted.
- A-6: Rows whose cited code is not built describe the specified behaviour. Status: decided D-5. Decision: their clauses state the row text, and status stays computed.

## Gap sweep

- crud: MEDULLA-ORCH-VOCAB-R004.6.2
- consumers: MEDULLA-ORCH-VOCAB-R010.1
- config: MEDULLA-ORCH-VOCAB-R010.101
- docs: n/a: the spec adds no user guide. The seam documents in `contracts/` belong to the rows they cite
- observability: MEDULLA-ORCH-VOCAB-R009.100
- security-privacy: MEDULLA-ORCH-VOCAB-R808
- performance: MEDULLA-ORCH-VOCAB-R800.6
- deploy: MEDULLA-ORCH-VOCAB-R003.6.1
- non-goals: n/a: `spec.md` Scope states them; the engine never generates text, executes an agent or applies an adjustment

## Contradictions

- same-repo: C-1, C-2, C-4, C-5, C-6, C-7, C-8, C-9, C-10
- cross-repo-index: C-3
- constitution: C-11
- ecosystem-boundaries: none found. Medulla owns the terms, shapes, records and reads. Arbora and meristem consume them through the seams in `contracts/`
- C-1: the earlier research decision stored per-turn usage as an append-only `SessionTimingRecord`. R814 and the plan amendment carry timings on the run completion instead. Resolution: resolved `crates/medulla-work-types-orchestration/src/run_completion.rs`; the decision above now follows the code.
- C-2: `Depends:` lines outside the table disagreed with the in-cell clauses of R012.7.1, R012.8, R013.7.2 and R811.5. Resolution: decided D-2.
- C-3: R009.700 named `MERISTEM-BOUNDARY-R043.8`, which no repository defines. Resolution: resolved MERISTEM-RUN-R001.8, the host checkpoint port row, now named in R009.700.
- C-4: R801.3, R801.4 and R802.2 to R802.5 refuse with `HarnessVocabularyErrorCode` wire codes such as `HarnessVersionWithoutEvidence` (`crates/medulla-work-types-orchestration/src/orchestration/errors.rs`), outside the upper-snake taxonomy. Resolution: decided D-3.
- C-5: R802.1 and R802.4 still describe adoption supersession by edge, which R801.7 deletes in favour of the champion pointer. Resolution: decided D-6.
- C-6: more than 100 `file:line` cites and several paths had drifted. Examples are `core_specs` at `schema_sources.rs:711` and `src/main.rs:488`. Resolution: decided D-4.
- C-7: R817.2 and R817.3 named `:observedIn`, `:resolvedBy`, `:proposes` and `:fixedBy`, while the ontology declares `:knowledgeObservedIn`, `:knowledgeResolvedBy`, `:curationProposes` and `:knowledgeFixedBy`. Resolution: resolved `crates/medulla-core/ontology/orchestration-v1.ttl:75`; the rows now use the declared names.
- C-8: R805 says the session read has no refusal, R806 names fewer codes than it raises, and R810 omits `TENANT_SCOPE_REQUIRED`. Resolution: resolved by the code; the Refuses clauses list `ACCESS_DENIED`, `POLICY_REVIEW_STALE`, `PROMOTION_CAS_CONFLICT`, `POLICY_CONTRADICTS_INVARIANT` and `TENANT_SCOPE_REQUIRED`.
- C-9: R006.5, R010.100, R800.5, R802.2, R802.3 and R813 specify behaviour the code does not have yet. Examples are the `ProjectedStream` worker and the `sources` list of R010.100. Resolution: decided D-5.
- C-10: R800.3 says an oversize body is refused at write with `PARAMETER_INVALID`, while the code refuses it at read with `ASSEMBLY_INPUTS_INVALID`. Resolution: decided D-5; the Refuses clause names the code's refusal.
- C-11: constitution article R-III asks every row for budgets and a benchmark. The ontology-only rows have no run-time path. Resolution: decided D-7.

## Decisions

- D-1: Per-turn timings ride the committed run completion (R814, R805); no `DecisionLog` entry and no separate record exist.
- D-2: Each `Depends:` clause now lives in its Requirement cell and holds the union of both spellings. The one exception is R811.5, which keeps `R811.3, R811.4`. Adding R811.9 closed a cycle through R815.6 and R811.8.
- D-3: A row whose refusals are `HarnessVocabularyErrorCode` wire codes carries `Refuses: none.` and names the codes in its Outcome. Renaming them to upper-snake is a wire change for the code owner, not a spec edit.
- D-4: Cites follow the code at this revision. Stale lines, moved files and renamed functions were corrected in the row text without changing any row's meaning.
- D-5: A row whose behaviour is not built keeps its text as the specification. Its clauses state that behaviour or the code's current refusal, and its status stays computed.
- D-6: R801.7 governs currency of components and adoptions through the champion pointer. The supersession wording of R802.1 and R802.4 is read under R801.7 until those rows are reworded with their delivery.
- D-7: An ontology-only row adds no run-time code path. Its budget is the `schema_compose` benchmark of its composition step.
- D-8: The wire carries each `HarnessVocabularyErrorCode` verbatim (`crates/medulla-work-types-orchestration/src/orchestration/errors.rs`), so the caller sees `HarnessVersionWithoutEvidence`. The `Refuses:` grammar admits only upper-snake codes. The affected rows therefore keep `Refuses: none.` and name the real wire codes in Outcome. R802.2 and R802.4 now name theirs too.
- D-9: R811.5 keeps R811.9 out of `Depends:`. R811.8 already depends on R811.5, and R811.9 reaches R811.8 through R815.6, so adding it closes a cycle. The two rows share one bound served test, so neither verifies without the other.

## Alternatives

- A second run-trace store beside the tenant graph. Rejected: repository article R-I allows one fact store, and admission already validates traces.
- A planner or router inside the vocabulary. Rejected: the spec non-goals keep planning out; `AgentAssemble` reads the terms.
- A dedicated method per run-trace metric. Rejected: `Method::Uql` already serves `HARNESS_QUERIES`, so R803 was withdrawn.
- Write-time supersession of harness components. Rejected: the champion pointer of R801.7 is the one notion of current.
- A separate measured-model-fact graph node. Rejected: the `MeasuredFact` on the `ModelProfile` component has the only reader, so R011.1 to R011.9 were withdrawn.

## Review

- Author: spec-readiness author agent OV
- Reviewer: spec-readiness reviewer agent OV-R
- R-1: R010.2 Outcome summed cost over solved traces only, but `answer_group` sums all traces and divides by solved (`crates/medulla-mutation-types-harness-metrics/src/harness_metrics.rs`). Closed by: MEDULLA-ORCH-VOCAB-R010.2
- R-2: R011.10 omitted `UNKNOWN_MEASURED_FACT` and `STALE_AGENT_LIBRARY_REVISION`, which the helper raises or returns on its path. Closed by: MEDULLA-ORCH-VOCAB-R011.10
- R-3: R003.6.1 omitted `AGENT_LIBRARY_NO_ORIGINATOR`, which `originator_context` emits for a row without a performing actor. Closed by: MEDULLA-ORCH-VOCAB-R003.6.1
- R-4: R012.7.1 said `Refuses: none.`, but `parse_policy_document` refuses `POLICY_DOCUMENT_NOT_UTF8`. Closed by: MEDULLA-ORCH-VOCAB-R012.7.1
- R-5: R802.2 and R802.4 kept `Refuses: none.` without naming their wire codes, against D-3. Closed by: decided D-8
- R-6: C-4 left open which string reaches the caller. The wire carries the CamelCase code verbatim, which the `Refuses:` grammar cannot hold. Closed by: decided D-8
- R-7: The merged `Depends:` clauses were compared with the main branch row by row. No dependency was lost, and only R811.5 drops R811.9. Closed by: decided D-9
- R-8: R616.2.1 and R809 had two cells, not three. Closed by: MEDULLA-ORCH-VOCAB-R809
- R-9: The evolution seam said every parameter carries a digest, but the proposal carries only a revision. Closed by: MEDULLA-ORCH-VOCAB-R010.100
- R-10: Two grounding cites pointed inside a block, not at the declaration. Closed by: MEDULLA-ORCH-VOCAB-R817.2
- R-11: R009.700 now names MERISTEM-RUN-R001.8, which the cross-repository index and the meristem run spec define as the host checkpoint port. Closed by: MEDULLA-ORCH-VOCAB-R009.700
