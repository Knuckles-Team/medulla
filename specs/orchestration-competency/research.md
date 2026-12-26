# MEDULLA-CQ-ORCH — Research

## Process compilation as a pipeline of typed forms

- Unknown: whether one canonical workflow can be a checkable normal form for many source formats.
- Finding: a compile pipeline of four stages, each a function over one typed form, composes into one function. Equal results from two sources then follow from equal intermediate forms, and the check is a digest comparison.
- Finding: the diagram of source, canonical and export arrows commutes when each round trip and each cross-format path keeps the digest. Each equality is a finite test per fixture.
- Finding: an idempotent allocation stage is the normal-form test: allocating an already allocated process changes nothing, which is what admission checks.
- Decision: MEDULLA-CQ-ORCH-R701.11 names the stages and forms. MEDULLA-CQ-ORCH-R701.12 proves convergence over a fixture corpus. The existing rules of R701.2 stay as they are.
- Decision: the architecture import commits as one `BatchUpdate` through the commit gateway (the same path as the factor record), so it is durable, replayed and replicated like every other graph write. The export is a read over the caller's projected graph. The canonical model digest excludes the model identifier and name, so the same model exported from two tenants has one digest; the document digest is the SHA-256 of the exact bytes and is what each imported node keeps as `importedFrom`.
- Decision: the document size and depth limits are the registry knobs `process.document_max_bytes` and `process.document_max_depth` (MEDULLA-CQ-ORCH-R702.2); the scheduler-config fields of the same name are removed when MEDULLA-DURABLE-KERNEL-R076.2 moves scheduler settings to knobs.

## Grounding

- Question terms: `crates/medulla-core/ontology/orchestration-v1.ttl:16` declares `:TaskStep`; `:hasStep` is at `:1304` (MEDULLA-CQ-ORCH-R001.1).
- Schema registration: `crates/medulla-graph-schema-sources/src/lib.rs` registers the `orchestration` module, and `:1396` its shapes (MEDULLA-CQ-ORCH-R001.2).
- Competency harness: `crates/medulla-rdf/tests/orchestration_competency.rs:264` (`q1_ontology_terms_resolve`) is the first question test.
- Source authority: `crates/medulla-virtual-graph/src/source_selection.rs:665` (`select_sources`) picks the declared source (MEDULLA-CQ-ORCH-R001.3).
- Composed answer: `crates/medulla-handler-decide/src/decide/execution_answer.rs:106` (`handle_agent_execution_answer`) serves the envelope (MEDULLA-CQ-ORCH-R008.3).
- Envelope digest: `crates/medulla-decision-outcome-types/src/decision/execution_answer.rs:79` calls `digest_text` (MEDULLA-CQ-ORCH-R008.1).
- Architecture view: `crates/medulla-catalog-source-types/src/architecture_view.rs:13` holds `ArchitectureView` (MEDULLA-CQ-ORCH-R010.1).
- Process compile: `crates/medulla-core-exchange/src/process_compile.rs` (`process_revision`) and `:335` (`compile_source_graph`) (MEDULLA-CQ-ORCH-R700.2).
- Process import errors: `crates/medulla-types/src/process_import.rs:283` (`ImportError`) (MEDULLA-CQ-ORCH-R701.4).
- BPMN mutations: `crates/medulla-core-exchange/src/process_exchange/bpmn_graph.rs` (`bpmn_mutations`) (MEDULLA-CQ-ORCH-R702.3).
- Document export: `crates/medulla-handler-graph-gateway/src/graph_ops/process_document.rs:439` (MEDULLA-CQ-ORCH-R702.10).
- Process sync adapter: `crates/medulla-handler-graph-gateway/src/graph_ops/source_sync.rs:365` (`process_adapter`) (MEDULLA-CQ-ORCH-R703.2).
- Task plan: `crates/medulla-decision-task-plan-types/src/decision/task_plan.rs:433` (`plan_explicit_tasks`) (MEDULLA-CQ-ORCH-R704.4).
- Plan family: `crates/medulla-handler-decide-learning/src/decide/family/process_plan.rs:83` (`ProcessPlanFamily`) (MEDULLA-CQ-ORCH-R704.5).
- Broker machine: `crates/medulla-core/src/broker/message_machine.rs:214` (`MessageState::apply`) (MEDULLA-CQ-ORCH-R810.1).
- Job machine: `crates/medulla-jobs/src/model.rs:289` (`JobState`) and `crates/medulla-jobs/src/store.rs:853` (`claim_next`) (MEDULLA-CQ-ORCH-R811.1).
- Job upgrade: `crates/medulla-storage/src/owner/jobs_upgrade.rs:52` (`convert_job_rows`) (MEDULLA-CQ-ORCH-R811.4).
- Wire mirror: `medulla/generated/models.py:3313` (`ClaimedAnalyticsJob`) (MEDULLA-CQ-ORCH-R821.1).
- Served entry: `crates/medulla-server-router/src/dispatch/router.rs:371` (`dispatch_request_method_inner`) is the dispatch chokepoint for every served row.

## Assumptions

- A-1: The seven question rows read static ontology and fixture files. Status: resolved-by-fact `crates/medulla-rdf/tests/orchestration_competency.rs:264`. Decision: their failure modes have no concurrency, retry or migration case.
- A-2: Authorization of every served method happens at the dispatch chokepoint. Status: resolved-by-fact `crates/medulla-server-router/src/dispatch/router.rs:371`. Decision: the rows of this spec add no second authorization check.
- A-3: Rows whose code is not built keep their specified behaviour. Status: decided D-1. Decision: the clauses state the row text and the computed status shows the gap.
- A-4: The question fixture queries bind a fixed fixture task. Status: decided D-3. Decision: binding a caller task belongs to the composed answer of MEDULLA-CQ-ORCH-R008.3.

## Gap sweep

- crud: MEDULLA-CQ-ORCH-R700.3
- consumers: MEDULLA-CQ-ORCH-R012.1
- config: MEDULLA-CQ-ORCH-R702.2
- docs: n/a: the rows add no user documentation; ontology terms carry their own labels and comments
- observability: MEDULLA-CQ-ORCH-R704.7
- security-privacy: MEDULLA-CQ-ORCH-R703.4
- performance: MEDULLA-CQ-ORCH-R700.6
- deploy: MEDULLA-CQ-ORCH-R811.4
- non-goals: n/a: spec.md "Scope and interfaces" lists them, a new planner, solver changes and the arbora tool implementation

## Contradictions

- same-repo: C-1, C-2, C-3, C-4, C-5, C-6, C-7, C-8
- cross-repo-index: C-9
- constitution: C-10
- ecosystem-boundaries: none found. The engine rows stay in medulla. MEDULLA-CQ-ORCH-R009.6 cites its Arbora rows for the fleet preview. The EPC mapping cites `CONN-ARIS-MCP`.
- C-1: MEDULLA-CQ-ORCH-R701.4 asks for every unmapped element type, but `UnmappedElement` holds one and `lower` stops at the first. Its two named tests do not exist. Resolution: decided D-1, the row keeps the specified behaviour.
- C-2: MEDULLA-CQ-ORCH-R701.4 and R701.10 name `ImportError::UnknownSource`, but `admit_import` (`crates/medulla-handler-graph-operations/src/graph_ops/process_compile.rs`) never reads the source authority row. Resolution: decided D-1, the row keeps the specified behaviour.
- C-3: MEDULLA-CQ-ORCH-R700.5 reports `stale` on read and reuses `digest_text`, but nothing computes `stale` and `process_revision` hashes with `Digest256::sha256`. Resolution: decided D-1, the row keeps the specified behaviour.
- C-4: MEDULLA-CQ-ORCH-R702.8 lists every dropped annex entry as a loss, but `workflow_to_bpmn` drops non-BPMN annex entries silently. Resolution: decided D-1, the row keeps the specified behaviour.
- C-5: MEDULLA-CQ-ORCH-R705.7 sends one exchange document per sync, but the outbound adapter sends one payload per element record. MEDULLA-CQ-ORCH-R705.9 names `digest_text`, but the code uses `sha256_hex`. Resolution: decided D-1, the row keeps the specified behaviour.
- C-6: MEDULLA-CQ-ORCH-R703.4 passed `SOURCE_HELD` through, but no code emits it and `take_sync_rows` refuses `FOREIGN_READ_NOT_COMPLETE`. Resolution: resolved MEDULLA-CQ-ORCH-R703.4 now names the emitted code
- C-7: the shape rows said SHACL Core only, but five shapes use SHACL-SPARQL constraints. Resolution: resolved MEDULLA-CQ-ORCH-R001.2 and its siblings now name the SPARQL constraint
- C-8: MEDULLA-CQ-ORCH-R810.3 and R810.4 describe the broker before its machine, for example `broker_ack_delivery_tag` as the ack route. The tag ack now resolves through `broker_resolve_ack_tag`. Resolution: decided D-2, line citations now name the current sites.
- C-9: MEDULLA-CQ-ORCH-R821 cited `CONTRACT-R062.5`, which the cross-repository index does not hold. Resolution: resolved MEDULLA-CQ-ORCH-R821 now cites MEDULLA-CONTRACT-R062.5
- C-10: Article R-III asks every row for budgets and a benchmark. Only seven hot-path rows state budgets: MEDULLA-CQ-ORCH-R010.6, R700.6, R701.6, R702.14, R703.7, R704.8 and R705.10. Two groups exist: `decide/process_plan` (`benches/decide_budgets.rs:3865`) and `architecture_exchange` (`benches/architecture_exchange.rs`). The other five groups are not built. Resolution: decided D-4, budgets stay on the hot-path rows.

## Decisions

- D-1: A row whose code lags its text keeps the specified behaviour. The computed status shows the gap, and the delivery change closes it.
- D-2: The broker rows keep their machine rules. Their line citations now name the current sites. The narrative of the old writers stays as history of the change.
- D-3: The question fixtures bind the fixture task as a constant; the composed answer binds the caller task.
- D-4: Budgets live in the seven hot-path rows; the static ontology rows have no runtime path to budget. Each hot-path row owns the delivery of its own bench group. MEDULLA-DECISION-ENGINE-R178.1 owns only the decide bench harness, which holds `decide/process_plan` of MEDULLA-CQ-ORCH-R704.8.
- D-5: The readiness pass changes no delivery mapping line, so `spec.md` keeps its `Part:` line.

## Alternatives

- Rewrite the not-built rows to the current code. Rejected: that changes the row meaning, and the owner decides the behaviour, not the code.
- One failure-mode row per question instead of per leaf row. Rejected: the gate reads one matrix line per leaf row.
- Budgets on every ontology row. Rejected: a static Turtle file has no latency to measure.

## Review

- Author: spec-readiness author agent OC
- Reviewer: spec-readiness reviewer agent OC-R
- R-1: MEDULLA-CQ-ORCH-R700.3 cited `gateway_graph_routes.rs` under `medulla-handler-graph`, but the file lives in `medulla-handler-graph-gateway`. Closed by: MEDULLA-CQ-ORCH-R700.3
- R-2: MEDULLA-CQ-ORCH-R703.8 refused `ARIS_NOT_CONFIGURED`, which only the test host helper supplies (`tests/connector_competency/host_read.py:261`). The engine refuses the sync over the open read with `FOREIGN_READ_NOT_COMPLETE`. Its Trigger also named a vendor product. Closed by: MEDULLA-CQ-ORCH-R703.8
- R-3: MEDULLA-CQ-ORCH-R703.4 refused `FOREIGN_READ_NOT_COMPLETE`, but its Trigger covered only a connection that is no federated secondary. The code reaches it through `source_sync.rs:195` and `take_sync_rows` (`foreign_read.rs:464`). Closed by: MEDULLA-CQ-ORCH-R703.4
- R-4: C-10 counted three budget rows and no built group. Seven rows state budgets, and `decide/process_plan` and `architecture_exchange` exist. `plan.md` R-III named three rows. Closed by: decided D-4
- R-5: D-4 said MEDULLA-DECISION-ENGINE-R178.1 owns the delivery of every bench group. That row owns only the decide harness with one `decide/<family>` group per family. Closed by: decided D-4
- R-6: The R705.6 matrix cell for a missing dependency cited MEDULLA-CQ-ORCH-R705.8 for `METHOD_NOT_YET_SERVED`, which that row does not cover. Closed by: MEDULLA-CQ-ORCH-R705.6
- R-7: MEDULLA-CQ-ORCH-R811.4 said `upgrade_jobs` calls `convert_job_rows`. The call runs in the shared commit step (`agent_library_upgrade/commit.rs:85`). Closed by: MEDULLA-CQ-ORCH-R811.4
- R-8: The author deleted the `Part:` line of `spec.md` with no readiness reason. Closed by: decided D-5
- R-9: Four sentences exceeded 20 words: the R006.2 Outcome, the ecosystem-boundaries line, D-1 and D-2. Closed by: MEDULLA-CQ-ORCH-R006.2
- R-10: The five rows with escaped pipes each hold three cells and no clause in a code span. Their prose equals main apart from the escapes and line or path fixes. Closed by: MEDULLA-CQ-ORCH-R008.1
- R-11: C-1 to C-9 hold against the code: `lower` stops at the first node and `UnknownSource` is never built. `workflow_to_bpmn` keeps only preserved-XML annex entries. Five shapes use SPARQL constraints. Closed by: MEDULLA-CQ-ORCH-R701.4
