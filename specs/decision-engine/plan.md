# MEDULLA-DECISION-ENGINE — Implementation plan

Governing spec: [spec.md](spec.md). Rows: [requirements.md](requirements.md).

## Summary

The decision engine answers typed questions through one pipeline. Every served operation enters at the dispatch boundary of `crates/medulla-server-router`. The handler crate `crates/medulla-handler-decide` runs the stages. `crates/medulla-compute` and `crates/medulla-decision-policy` hold the exact solver. `crates/medulla-decision-stats` holds the fitted heads. The sealed record lives in `crates/medulla-decision-types`. Each requirement plugs into one stage, one question family or one cross-cutting concern. A requirement that plugs into none is not deliverable.

```text
arbora (admission, auth, principal) --> medulla dispatch
  Decide / AgentAssemble / DecideText / DecisionCommit / DecisionFit / DecisionEval / DecisionLog
    0 Admit > 1 Visibility > 2 Candidates > 3 Policy + hard constraints
      > 4 Entailment > 5 Exact solve > 6 Statistical rank > 7 Conclude or abstain
      > 8 Sealed record == DecisionCommit ==> 9 Commit > 10 Learn > 11 Replay
```

| Stage | Owning code | Contract |
|---|---|---|
| 0 Admit | `crates/medulla-handler-decide-ladder/src/decide/served_adapter.rs` | Typed request parse. Caps: 64 KiB, 64 candidates, 32 capabilities. Principal and tenant come from the verified context. |
| 1 Visibility | `crates/medulla-handler-decide-families/src/decide/candidates.rs` | Tenant and row visibility apply before any feature or count. |
| 2 Candidates | `crates/medulla-handler-decide-families/src/decide/candidates.rs` | Only published, tenant-visible component revisions enter. Pack facts enter as claims. |
| 3 Policy and constraints | `crates/medulla-handler-decide/src/decide/guardrail.rs`, `crates/medulla-decision-outcome-types/src/decision/limit_guard.rs` | Pins, denials, guardrails and limits remove options. Each removal is an eliminated-constraint premise. |
| 4 Entailment | `crates/medulla-decision-types/src/decision/record/` | Derivation records back entailed answers. |
| 5 Exact solve | `crates/medulla-decision-policy/src/solve`, `crates/medulla-compute/src/assemble` | Bounded 0-1 model, certificate and node budget. |
| 6 Statistical rank | `crates/medulla-decision-stats/src/decision`, `crates/medulla-handler-decide/src/decide/stat_decide.rs` | Fitted heads rank legal options or abstain. They never widen the legal set. |
| 7 Conclude | `crates/medulla-compute-assemble/src/assemble/conclude.rs`, `crates/medulla-handler-decide/src/decide/stat_decide.rs` | One `ResolutionKind`, one `EvidenceClass`, one typed abstention. |
| 8 Record | `crates/medulla-decision-types/src/decision/record.rs`, `crates/medulla-handler-decide-ladder/src/decide/stat_log.rs` | The sealed record pins inputs, premises, digests and result. |
| 9 Commit | `crates/medulla-handler-decide-commit/src/decide/commit.rs` | Re-derive, verify, catalog compare-and-set, idempotent retry. |
| 10 Learn | `crates/medulla-handler-decide/src/decide/stat_learning.rs`, `crates/medulla-handler-decide-learning/src/decide/stat_jobs.rs` | Outcomes, off-policy estimates, fit, evaluate, guarded publish. |
| 11 Replay | `crates/medulla-handler-decide-learning/src/decide/stat_replay.rs`, `crates/medulla-handler-decide-learning/src/decide/stat_walk_forward.rs` | Byte-identical replay and walk-forward evaluation. |

## Technical Context

- **Language/Version**: Rust 2021 edition on the pinned toolchain of `rust-toolchain.toml`; Python 3.14 (floor 3.12) for served tests.
- **Primary Dependencies**: The workspace crates named in the Project Structure section and the standard library. No generative model and no model server.
- **Storage**: The Agent Library component store holds `DecisionRecord` components. Graph-sourced summaries use RLS-routed graph writes. Decision-owned tables are in the durable kernel.
- **Testing**: Rust unit tests per crate, the served `Harness` (`crates/medulla-handler-decide/src/decide/stat_test_support.rs`) driven from the `decide/stat_tests/` modules of the medulla-handler-decide test crates, and served Python tests under `tests/decide/`.
- **Target Platform**: Linux x86_64 and aarch64 hosts without AVX2 assumptions; fixed-point arithmetic keeps replay bit-identical.
- **Project Type**: Library crates and a server handler crate.
- **Performance Goals**: `Decide` p50 20 ms and p99 150 ms at 64 candidates and 32 capabilities. `AgentAssemble` finishes within its declared node budget (`MEDULLA-DECISION-ENGINE-R178`).
- **Constraints**: Evaluate-only operations write nothing. Visibility filtering precedes features. Each refusal has one stable code. No arbitrary result cap. No version suffix in a name.
- **Scale/Scope**: The leaf rows of `requirements.md`, spread over 9 user stories and 16 `FR-` labels.

## Constitution Check

- **R-I. The engine is native Rust and the only fact store**: pass. Every row lands in a Rust crate and the engine store.
- **R-II. Every wait has a deadline**: pass. The solver has a node budget and each job has a deadline.
- **R-III. Every row sets budgets and names a benchmark**: pass. `MEDULLA-DECISION-ENGINE-R178` holds the budgets and the nightly suite.
- **R-IV. Crates are small, layered and cut over hard**: pass. Rows name the post-split crates, and no handler crate calls a sibling handler crate.
- **Organization standards**: pass. Rows follow the spec standard, ecosystem boundaries and the wording standard.

## Project Structure

```text
crates/medulla-decision-types/src/decision/        existing: record, request, policy, replay, task_plan types
crates/medulla-decision-outcome-types/src/decision/ existing: outcome and limit_guard types
crates/medulla-decision-policy/src/solve/          existing: 0-1 model, search, certificate, verifier
crates/medulla-decision-stats/src/decision/        existing: fitted heads, scorer, calibration
crates/medulla-compute/src/assemble/               existing: AgentAssemble model, conclude, seal
crates/medulla-handler-decide/src/decide/                existing: Decide, commit, jobs, log handlers
crates/medulla-handler-decide-stat-tests/src/decide/stat_tests/     existing: served Rust harness tests (with the other medulla-handler-decide test crates)
crates/medulla-handler-admin/src/admin/connector_pack/   existing: pack projection (project_head)
crates/medulla-server-router/src/dispatch/router/decision_plane.rs  existing: dispatch arms
tests/decide/                                      existing: served Python tests
```

New files that rows add are marked `new` in their own `Shape:` sentence.

## Phase 0: Research

The unknowns resolved while building are recorded in [research.md](research.md): who owns the embedding set in prepare, the improvement loops, semantic enrichment and where it runs, family answers and utterance binding, the primitive contract source, topology admission and the standalone topology question, run credit, the coordinator decision certificate and shared commit path, thought search wiring, drift quality and region selection, trajectory decisions, the disclosure kernel inputs, the shared benchmark types, family premises at conclude time, the single `refine` hook, and instruction disclosure versions.

## Phase 1: Design

The nine rules below bind every row.

1. **Question-family registry (`MEDULLA-DECISION-ENGINE-R001.101`).** One `DecisionFamily` trait holds the per-stage hooks. An exhaustive `match` maps each `QuestionKind` to its family, so the compiler rejects a kind without a family.
2. **One refusal taxonomy (`MEDULLA-DECISION-ENGINE-R010.100`).** `AbstainReason` covers outcomes and `DecisionError` covers request refusals. Each variant has one stable code, and a test proves every code is unique.
3. **Names and schema evolution.** No component name carries a version suffix. A record carries a `schema_version`. A decoder accepts every published version and refuses an unknown one.
4. **`Decide` is evaluate-only.** `Decide`, `AgentAssemble` and `DecideText` write nothing. Durable writes go through `DecisionCommit`, `DecisionLog` or a decision job, each the single write authority for its state kind (`MEDULLA-DECISION-ENGINE-R017`).
5. **Integration-first proof.** A behaviour row is VERIFIED only by a test that enters through the production dispatch with a tenant and principal context.
6. **Observability (`MEDULLA-DECISION-ENGINE-R072.100`).** Each stage emits one span `medulla.decide.<stage>` with family, tenant, outcome and duration. The sealed record is the audit artifact.
7. **Fitted-head governance.** A head moves through draft, evaluated, published, champion and retired. A challenger runs in shadow before promotion. Rollback is one compare-and-set on the champion pointer (`MEDULLA-DECISION-ENGINE-R805`).
8. **Evolution-tuned knobs (`MEDULLA-DECISION-ENGINE-R179`).** Each tunable value is a named knob with a default, bounds and a unit. Knobs of security, policy, write-back and irreversible questions are `Fixed`.
9. **Ownership.** A medulla row keeps the fact, decision and record side. Served, contract and connector parts live in the owner's spec and link by ID.

Design answers:

- **Owner.** Medulla. The served stages live in `crates/medulla-handler-decide/src/decide/`; the record and refusal types in `medulla-decision-types` and `medulla-decision-outcome-types`; the kernels in `medulla-decision-stats`, `medulla-decision-rank`, `medulla-decision-memory`, `medulla-decision-plan` and `medulla-decision-policy`. Served, contract and connector parts belong to their owners (rule 9).
- **Cohesion.** Every question runs the same stages (prepare, evaluate, conclude, seal) through one `DecisionFamily` trait, so a family is one module under `decide/family/` and shares one record, one refusal taxonomy and one knob table.
- **Dependency direction.** `medulla-handler-decide` points down to the decision kernel crates and the shared engine crates; the kernel crates point down only to `medulla-decision-types` and the numeric crates. No kernel crate depends on the served layer.
- **Interface depth.** Few entry points: `Decide`, `AgentAssemble` and `DecideText` evaluate; `DecisionCommit`, `DecisionLog` and the decision jobs write (rule 4). Each family adds hooks to the one trait, not a new method.
- **Special cases.** None per caller. A new question is a new `QuestionKind` with its family; the exhaustive match rejects a kind without one (rule 1).
- **State.** Decisions are evaluate-only and keep no state between calls. Durable state is the sealed record, the fitted-head lifecycle (rule 7) and the decision jobs, each with one write authority.
- **Environment.** Tunable values are named knobs with defaults, bounds and units, read through the knob table (rule 8). The decision crates read no environment variable.

Data entities are in [data-model.md](data-model.md). The shortest served proof is in [quickstart.md](quickstart.md). Each seam to another repository has a document in `contracts/`.

### Process control steps and decisions (R134.111.14 to R134.111.18, R180)

A task plan gains four control step kinds beside prompt and tool steps: branch, join, decision and approval wait. `plan_explicit_tasks` stays the one canonicalizer. It checks arm targets, defaults, joins and approval timeouts. The plan digest covers every control field. Branch choice at run time is a `Decide` question, not harness logic. `BranchSelect` evaluates the arm conditions over bound step outputs. `DecisionTableEval` evaluates a stored DMN table (`MEDULLA-CQ-ORCH-R702.5`) under its hit policy. Expressions use the simple unary test subset; anything else refuses `DMN_EXPRESSION_UNSUPPORTED`. The meristem run loop applies the verdict; the consumer rows are in `../orchestration-competency/contracts/meristem-process-control-steps.md`. Call path: `Method::Decide` → `handle_decide` → `crates/medulla-handler-decide-learning/src/decide/family/process_decision.rs` → `evaluate_table` and `select_branch` in `medulla-decision-stats`.

### Decomposition and skill planning (R134.3, R134.4)

Two proposers feed `plan_explicit_tasks` and add no second canonicalizer or cycle check. `decompose_task` (decision-types) routes harness subtasks to specialists by score. `plan_over_skills` (decision-stats, beside the candidate-local BM25) chooses, merges and splits over the tenant's published skills. Both are reached through the typed `decomposition` and `skill_query` parameters of a `task_plan` question, and read their thresholds from decision-policy knobs (`knob_families/task_plan.rs`). Design calls are in research.md.

### Loops and enrichment behaviour (R653.2-R653.10, R614.2)

- Loop kernels are pure functions in `crates/medulla-statechart/src/loops.rs`; the handler
  `crates/medulla-handler-decide-commit/src/decide/loops.rs` is the single writer and holds each loop as a loop-chart
  instance plus a `loop_record` instance. Decisions: `research.md`, "Improvement loops".
- A loop verdict is a held-out gain (R653.10). The loop calls the rule of R817.6 and holds no bar of its own.
- Enrichment behaviours are pure functions in `crates/medulla-enrich/src/semantic.rs`.

### Topology admission (R046.750, R046.751)

`assemble::topology::admit::admit_topology(plan, depth, caps)` runs in `conclude::solved` on the sealed plan, adds
`topology_cap:<name>=<value>` and `plan_digest:<digest>` premises, and abstains with the refusal code on a breach.
Caps = topology policy caps, tightened by the pinned cap knobs, tightened by the request. Bench group
`decide/topology_admit` with a `group_budgets` entry (p50 0.2 ms, p99 0.8 ms).

### Run credit (R100.102)

`stat_learning::dispatch` routes `LearningWrite::RunOutcome` to `stat_run_credit::record_run`, which reads the
referenced decisions' stored retrieval outcomes, runs the pure kernel `medulla_decision_stats::decision::run_credit::credit_steps`
and commits the receipt (`run_credit/run/<run_id>`) with every new baseline revision
(`run_credit/baseline/<sha256 of capability>/<inverted revision>`) in one batch. Knobs `run_credit.max_steps` and
`run_credit.baseline_weight` come from the default decision policy.
- R036.106: `ProfileGrantMachine` and the `rbac_profile_use_grant` owner table; the predecessor layout is upgraded only through the offline upgrade registry; the commit admission lists the caller's active grants as `profile_grant:<id>` premises (research.md).
- R036.105.1 and R036.105.2: the coordinator-decision certificate lives in its own `xshard_decision_certificate` owner table with a graph-shard lineage predecessor and an offline-upgrade registry row, never under a reserved key of `XSHARD_PREPARE` or `XSHARD_DECISION`; `DecisionCommit` writes the pending marker and the terminal decision with the sealed certificate through `commit_cross_shard_recoverable`; the deadline is the knob `xshard.decision_deadline_ms` (research.md).
- R036.105.2 handler order: `Coordinator::begin` (pending marker plus certificate request) runs before the owners reserve; the stale-catalog vote precedes the decision; the record is written only after a durable COMMIT; both owners resolve from `Coordinator::recover`. No backend refuses `DECISION_COORDINATOR_UNAVAILABLE` (research.md).
- R113.2.5 and R113.3.1.1: the shared-owner commit path (record and evidence in one Agent Library transaction, lease as the graph participant, decided by the R036.105.2 coordinator decision) and the durable `decision_retry_allowance` table are the producers of R113.2.2 to R113.2.4 and R113.3.2. The denial's allowance is a participant of the same coordinator transaction: staged on the Agent Library reservation, applied by the ABORT's resolution (MEDULLA-DECISION-ENGINE-R113.3.2-ALLOWANCE-ATOMIC).

### Thought search (R750.750 to R750.754)

`Decide` with `QuestionKind::ThoughtSearch` runs `family/thought_search.rs`, which calls `stat_thought_search::conclude`: parse the typed `thought_search` and `task_class` params, read the strategy from `DecisionPolicy.reasoning`, validate the frontier, read the knobs through `ThoughtSearchKnobs::from_policy`, apply request lowerings, then run `choose_expansion`. The answer is sealed as `FamilyAnswer::ThoughtSearch` with `thought:*` and `knob:*` premises. Nothing is written.

- R140.100 to R140.103: the four pure trajectory decisions (`trajectory_budget`, `trajectory_projection`, `branch_breadth`, `pairwise`) and their `trajectory.*`, `breadth.*` and `pairwise.*` knob table sit in `medulla-decision-types`; their refusal tables join `codes::FAMILY_TABLES` under `TaskPlan`. The projection shuffle is ChaCha8 (`rand_chacha`). The served wiring and the `trajectory_decisions_journey` root slice test land with R140.104 and R140.105.
- R140.104: `stat_trajectory.rs` serves the four decisions from the `trajectory` parameter of a `task_plan` Decide (policy knobs, engine clock, `LogReader` outcome records) and `decide_blocking` binds the answer into `TaskPlan.trajectory`.

### R614.3 SemanticEnrich route

`Method::SemanticEnrich` (method_11) is served by `graph_pipeline/semantic_enrichment.rs`: schedule gate, then the pure behaviours of `medulla-enrich`, then the digest-keyed write-set of `medulla-handler-ingest::semantic_enrichment` committed through the ChangeEnvelope authority. Refusals map the typed `EnrichError` codes (registered in `ServerErrorCode` and the method's error routing) and write nothing.

Scoped adapter wiring (R174.7.3, R174.7.4): `stat_adapter.rs` fits graph-scope retrieval-outcome adapters on the original split and every other scope through `fit_scoped`; `ensure_room` enforces `adapter.max_per_tenant` before an activation; `monitor` is the only automatic rollback path.

Index-side adapters (R174.7.3.2): `FitAdapter` accepts `side = index`; `qualified_index` checks the receipt for a cycle's `index_adapter`, `stat_learning::prepare` decodes the kernel and gives the cycle a `NoEndpoint` embedder and a CPU lease, and `stat_generation_cycle::materialize_batch` applies the kernel to stored vectors batch by batch under the same checkpoint and state machine as a re-embed.
Usage guidance ordering (R177.2): `order_steps` is a Kahn walk over the `:precedes` edges; each round it takes the best of the ready steps, scanned in tool-id order so the result never depends on input order. A rate decides only between two ready steps whose tools both have `usage.min_trials` outcomes; the cycle error names the steps on the cycle so R177.4 can refuse with them.

Research frontier (R705.2): `expand_frontier` in `medulla-decision-stats` is a binary-heap walk over caller-supplied source nodes (Q32 expected value, id tie-break); the family `research_voi` (R705.3) supplies the nodes from the graph and reads `research.*` knobs through the registry.

Feature matching (R707.2): `crates/medulla-decision-stats-records/src/decision/feature_match.rs` holds `canonical_id`, `entropy_mbit`, `score_pair`, `dedup` and `advance_ledger`, all pure; the family `feature_match` (R707.3) supplies embedding cosines and the `match.*` knobs, and the ledger handler calls `advance_ledger` with the revision the caller read.
### Capability designation index (R172.2 to R172.6)

The resident index is `crates/medulla-decision-memory/src/memory/capability_index/`: `postings.rs` (sorted posting lists), `arena.rs` (SQ8 codes, f32 vectors, `HnswIndex` for large pools), `shard.rs` (snapshots, upsert, tombstone, compaction, embedding pin, re-index swap) and `capability_index.rs` (tenant shards plus the commons shard, `read`). The blend is `crates/medulla-decision-rank/src/rank/capability_rank.rs`. Eligibility, reward update and the `designation.*` knobs are in `crates/medulla-decision-policy-types/src/decision/capability_designation.rs`. The `Decide` family wiring, reward persistence and the decision-log op build on these.

Scoped adapter wiring (R174.7.3, R174.7.4): `stat_adapter.rs` fits graph-scope retrieval-outcome adapters on the original split and every other scope through `fit_scoped`; `ensure_room` enforces `adapter.max_per_tenant` before an activation; `monitor` is the only automatic rollback path.
- R172.5.1: the `capability_reward` table (storage registry, lineage predecessor `AGENT_LIBRARY_BEFORE_CAPABILITY_REWARD`, offline upgrade row) and `AgentLibraryStore::put_capability_reward` / `capability_reward` / `capability_rewards` in `agent_library/reward.rs`.
- R172.7 / R172.8: `family/capability_designation.rs` concludes from the resident index through `stat_designation.rs` (`DesignationRuntime`, `shared_capability_index`, `with_runtime`), `stat_decide::serve` reads the runtime, `seal` carries `FamilyAnswer::CapabilityDesignation` and its premises; tests in `stat_tests/capability_designation_tests.rs`.

### MEDULLA-DECISION-ENGINE-R172.12.6: commons generation space (current state)
`DecisionLog.generation_space { logical, model? }` (class Read) returns `GenerationSpaceRead { logical, active?, model_space_digest? }`. Resolution lives in `crates/medulla-handler-decide-policy/src/decide/stat_generation_space.rs`; the cycle declares the shadow space through `GraphVectors::ensure_space`. The L4 journey (`tests/decide/test_capability_designation_pack_served.py`) establishes the commons generation through the served cycle, reads the space digest through `generation_space`, imports a pack and asks the designation question with a vector in that space.

Usage guidance ordering (R177.2): `order_steps` is a Kahn walk over the `:precedes` edges; each round it takes the best of the ready steps, scanned in tool-id order so the result never depends on input order. A rate decides only between two ready steps whose tools both have `usage.min_trials` outcomes; the cycle error names the steps on the cycle so R177.4 can refuse with them.
Index-side adapters (R174.7.3.2): `FitAdapter` accepts `side = index`; `qualified_index` checks the receipt for a cycle's `index_adapter`, `stat_learning::prepare` decodes the kernel and gives the cycle a `NoEndpoint` embedder and a CPU lease, and `stat_generation_cycle::materialize_batch` applies the kernel to stored vectors batch by batch under the same checkpoint and state machine as a re-embed.
### MEDULLA-DECISION-ENGINE-R174.10: bootstrap edge (current state)
`stat_generation_cycle::run_cycle` takes `GenerationCycleEvent::Bootstrapped` when `before.target()` is empty and the active graph declares no space; `stat_generation::store_bootstrap` stores the receipt and `bootstrap_qualified` qualifies the pointer move from it. Ontology: edge `G05` and event `Bootstrapped` in `state-machines-v1.ttl`.
### Pure-kernel families (R751.751 to R753.755)

Pure kernels in `medulla-decision-stats` (`reward.rs`, `population.rs`, `trajectory_join.rs`, `step_verify.rs`) take the wire types of `medulla-decision-types` and the pinned knobs, and return typed answers. Six families in `medulla-handler-decide/src/decide/family/` (`reward_decomposition`, `population_drift`, `fanout_width`, `trajectory_join`, `step_verification`, `adversarial_admission`) share the shape checks of `family/kernel.rs`, decode their one typed body, call the kernel and return `Executed::from_family` with a `FamilyAnswer` and claim premises; `stat_decide.rs` seals the answer, the premises and the evidence class. The served proofs are `reward_decomposition_tests.rs`, `population_tests.rs`, `trajectory_join_tests.rs` and `step_verification_tests.rs`, sharing `kernel_family_support.rs`.

### Semantic program reuse (R135.16, R135.17)

Pre-untangled design, one line per answer.

- Owner. Medulla `crates/medulla-handler-decide` and `crates/medulla-decision-types`. The harness sends a task signature, the request text and the program graph. It holds no matcher, no threshold and no binder.
- Cohesion. Index build, slot binding and selection are pure functions in `program_store/semantic.rs`, beside the compiler they read. Replay rows and the demotion verdict sit in `program_store/replay.rs`.
- Dependency direction. `run_record.rs` and the `program_lookup` family call the pure functions. `program_embedding.rs` adapts the configured embedder to the bounded provider of MEDULLA-FEDERATED-QUERY-R040.5.4. No new crate edge.
- Interface depth. No new served method. `DecisionLog` `run_record` gains two optional commit fields and the `program_replay` kind. `Decide` `program_lookup` gains the parameters `request_text` and `program_graph`.
- Special cases. An exact signature answers first and makes no embedding call. A program compiled from a skill workflow (R156.2) has no index and matches by exact signature only.
- State. Program and phrasing vectors live in the semantic index of the program's graph, beside the R135.5 program node. The match index and the replay rows are decision artifacts. Nothing is held in memory beyond the provider cache.
- Environment. The configured embedder defines one space. A graph that declares another space refuses the commit and makes the lookup abstain.

Decisions. Answers are never reused across runs: the answer cache of MEDULLA-DURABLE-KERNEL-R800 already serves a result only while its dependency generations, volatility window and foreign watermarks are current (MEDULLA-FEDERATED-QUERY-R017, R018). The program is the unit of reuse, and the harness runs its steps on live data. A parameter binds only from the request text through a declared phrasing, or from a fixed value that every phrasing leaves out. A program with parameters and no phrasings never binds, so a stale literal is never replayed. Order: R135.16.1, .2, .3, .4, .5, .6, then R135.17.1, .2, .3.

**Rerank calibration (R822).** `DecisionLog` `learn` `FitCalibration` fits an isotonic curve per scorer version from judged outcomes, refuses a fit below `retrieval.calibration_min_pairs`, and stores the curve by digest. `MovePointer` on `RerankCalibration` makes it the champion; `champion_calibration` is the one read used by `MEDULLA-FEDERATED-QUERY-R652.3`.

### Safety bound stage (R001.100.1, R001.100.2)

`stat_decide::decide_blocking` calls `safety_stage::apply` after the family concludes and before `seal`. The stage reads the pinned policy's `safety_bounds` (empty is a no-op and keeps the policy digest), the typed param `safety.measurements` (`TypedValue::SafetyMeasurements`, absent reads as no measurements) and `knob safety.max_measurement_age`, and runs `evaluate_bounds` at the engine clock of the decision (`ctx.now_ms`, which is the record's `created_at_ms`). Decisions the row leaves open, decided from its intent:

- A withheld verdict replaces the whole concluded answer with the abstention: the family answer, route, calibration and explanation go with the outcome they described, so a withheld record carries no answer. The matrix and seed stay, so the record keeps its shape.
- The abstention is `AbstainReason::Family` for the question's own kind with the violated bound's code from the `safety` table (`SAFETY_BOUND_EXCEEDED`, `SAFETY_MEASUREMENT_MISSING`, `SAFETY_MEASUREMENT_STALE`, `SAFETY_UNIT_MISMATCH`), registered in `codes::module_tables`.
- Every bound leaves one premise `safety_bound:<bound_id>` (class `Claim`, provenance `Request { field: "safety.measurements" }`), whatever the verdict. Its fact reads `outcome=<label>;limit_q32=<n>;measured_q32=<n or none>`.
- A `safety.measurements` param of another type is refused `PARAMETER_INVALID`.
- Replay applies the same stage to the re-run outcome at the record's `created_at_ms`, so a withheld record replays to the same abstention.

### Series forecasts (`MEDULLA-DECISION-ENGINE-R910`)

1. **Owner.** The engine owns the record, the score, the track record, the choice and the abstention. The connector `data-science-mcp` owns the model runs. arbora needs no row, because the run-time method catalog serves every `eg.*` method (`ARBORA-FLEET-R012.1`).
2. **Cohesion.** The record, its score and its track record change together and live beside `track_record.rs` and `ForecastSample`. Model licences and weights fetch change for another reason and stay in the connector.
3. **Dependency direction.** The new family points down to `medulla-decision-stats`, `medulla-numeric` and `medulla-types`. The finance gate points to the class name only. No cycle.
4. **Interface depth.** One class, one question (`forecast_model`) and one read. New abstraction: the `ForecastModel` family, with two call sites, `crates/medulla-handler-decide/src/decide/family/registry.rs` and `crates/medulla-handler-decide-admission/src/decide/family/forecast_model.rs`. The scoring and calibration reuse existing kernels.
5. **Special cases.** A baseline is an ordinary model with `origin` and `licence_class` like any other, so no branch treats it apart except that it is always offered. A backtest record and a live record share one shape and differ in `origin`.
6. **State.** The record lifecycle `forecast-record` is an explicit machine in `data-model.md` with the states Issued, Resolved and Expired.
7. **Environment.** The thresholds are knobs: `forecast.min_support`, `forecast.target_coverage`, `forecast.coverage_tolerance`, `forecast.resolve_grace_steps` and `forecast.licence_use`. A deployment varies them as configuration of this feature.

Boundary with the verified network design spec: a small forecaster built for one device enters as one more model with a weights digest and goes through R910.4 and R910.5 unchanged. That spec owns the device limits and the proof of its network. This spec owns the score and the choice. Neither holds a second scorer or ranker.

Trade-offs: the choice reads the backtest track record, never a published benchmark. The classical engines (ARIMA, Holt-Winters, STL) already run in the engine through `MineForecast`, so the baselines need no new runtime. The engine never links a neural runtime (R910 scope).

## Phase 2: Task approach

`tasks.md` holds one task per leaf row in table order, producer first. A model row precedes the rows that wire it. A row lands in one slice with its caller, so no type lands without a production caller. Tasks of different question families run in parallel. Tasks that edit the shared `decision_plane.rs` dispatch file run in series.

## Complexity Tracking

none

## Build contract

- `cargo clippy --workspace --all-targets -- -D warnings` and `cargo fmt --check` pass for every touched crate.
- The architecture, complexity and duplication gates of `.config/pre-commit.yaml` pass with no baseline entry and no suppression.
- Every row names a budget and a benchmark where it sits on the hot path, per article R-III.
- A public item in a decision crate has a non-test caller under a handler or server crate. `MEDULLA-CONTRACT-R055` gates this.
- Spec rows pass `spec-standard`, `plan-conformance` and `spec-decomposition` with zero findings.
- Dispatch stays in `decision_plane.rs`; a handler crate never calls a sibling handler crate.
- The rows R700.8, R700.9 and R155.8 bind their numbers in `benches/memory_temporal.rs` and `tests/memory_temporal_served.rs`, publish the receipt `memory_temporal` (MEDULLA-DURABLE-KERNEL-R042.9), and no claim is published for a case that did not run.

## Production caller chain

- `Method::Decide` arm (`crates/medulla-server-router/src/dispatch/router/decision_plane.rs:112`) to `handle_decide` (`crates/medulla-handler-decide/src/decide/statistical.rs:11`) to `stat_decide::handle_decide` (`crates/medulla-handler-decide/src/decide/stat_decide.rs:60`) to the family hooks, the executor and the sealed record.
- `Method::AgentAssemble` arm (`decision_plane.rs:64`) to `handle_agent_assemble` (`crates/medulla-handler-decide-admission/src/decide/assemble.rs:25`) to `assemble_for` (`assemble.rs:46`) to `crates/medulla-compute/src/assemble/` and `crates/medulla-decision-policy/src/solve`.
- `Method::DecisionCommit` arm (`decision_plane.rs:100`) to `handle_decision_commit` (`crates/medulla-handler-decide-commit/src/decide/commit.rs:22`) to the Agent Library transaction.
- `Method::DecisionFit`, `Method::DecisionEval` and `Method::DecisionLog` arms (`decision_plane.rs:119`, `:126`, `:133`) to `crates/medulla-handler-decide/src/decide/jobs.rs` and `log.rs`.
- Program lookup by request text (R135.16): `stat_decide::serve` (`crates/medulla-handler-decide/src/decide/stat_decide.rs:77`) to `with_program_candidates` in `crates/medulla-handler-decide-learning/src/decide/family/program_store.rs`, then `decide_blocking` (`stat_decide.rs:319`) to `ProgramLookupFamily::conclude`. The commit side is `stat_log::handle_log` (`stat_log.rs:541`) to `run_record::stage` (`run_record.rs:169`).
- `Method::ConnectorPack` arm (`decision_plane.rs:161`) to `project_head` (`crates/medulla-handler-admin/src/admin/connector_pack/reproject.rs:74`), which leaves an outbox row for the capability feed of `MEDULLA-DECISION-ENGINE-R172.7.2`.
- Obsolete paths to delete: the per-kind `if` chains in `stat_decide.rs` and `candidates.rs` once the family registry lands.
- `Method::BeliefRevise` arm (`decision_plane.rs`) to `handle_belief_revise` (`crates/medulla-handler-decide/src/decide/belief_revise.rs`) to `candidates_for_edge` (R700.9) and, for a move to `resolved`, `close_resolved` (R700.8) in `crates/medulla-handler-decide/src/decide/belief_close.rs`, whose batch commits through `crates/medulla-server-mutation/src/mutation_batch/commit.rs`.
- `Method::MemoryRemember` to `memory_surface` (`crates/medulla-handler-graph-gateway/src/graph_ops/memory_surface.rs`) to `Episode::seal_source`, and `Method::SourceIngest` to `admit_facts` to `produced_edges` (R155.8), read by `explain_fact`.

Ranked skill tree (R134.9): `plan_of_request` in `stat_task_plan.rs` ranks each subtask's visible skills with `rank_skill_tree` (`task_plan/skill_tree.rs`) after `plan_over_skills` succeeds, reading prior outcomes from the decision log, and seals the result as `TaskPlan.skill_trees`.

### Capability ranking catalog (R829.1 to R829.3)

Pre-untangled design, one line per answer.

- Owner. Medulla `crates/medulla-handler-decide`. Consumers send candidates and a fallback; they hold no scorer.
- Cohesion. The feature computation sits beside the rank family; the four question ids share it.
- Dependency direction. The family reads the catalog table and the feature module; the SDK and arbora call the served method only.
- Interface depth. One served method, `Decide`, with four new question ids. Tools rank through `ToolRelevance` (R134.110), not this table.
- Special cases. None. A skill, an operation, a catalog item and an intent action differ by the question id and nothing else.
- State. None.
- Environment. The two weights are knobs of the feature.

Order: R829.1, R829.2, R829.3.

### Contradiction candidates, closing and episodes (R700.8, R700.9, R155.8)

Pre-untangled design, one line per answer.

- Owner. Medulla. The candidate kernel is `crates/medulla-epistemic/src/contradiction_candidates.rs`, the closing step is `crates/medulla-handler-decide/src/decide/belief_close.rs`, and the episode kinds are in `crates/medulla-work-types/src/memory.rs`. The caller's model and the SDK helper belong to scion-sdk (contract [scion-verifier-callback.md](contracts/scion-verifier-callback.md)).
- Cohesion. Detection, verdict and closing change together for one reason, a contradiction becoming a closed interval; the episode edge changes for another reason, provenance, and stays in R155.8.
- Dependency direction. The kernel crate `medulla-epistemic` reads two ports (`FactSource`, `NeighbourSource`) and points down only; the handler `belief_revise.rs` implements the ports over the resident graph core; the closing step reaches the winner rule through the existing `ConflictDecider` seam.
- Interface depth. No new served method: `BeliefRevise` gains fields, `Decide` gains the question `verify_contradiction`, `MemoryRemember` and `SourceIngest` gain optional fields.
- Special cases. None per caller: a record without a fact pair keeps today's path and a conversation episode keeps its digest.
- State. The ledger keeps records and the candidate mark; the edge windows keep the closure; the episode node is sealed once.
- Environment. Two knobs, `belief.candidate_k` and `belief.embedding_similarity_min`, with defaults, bounds and units.

Choices made and the other design rejected:

- The winner of a closure comes from the existing `ResolveConflict` family. Rejected: newest-wins, because a newer statement from a less reliable source would erase the better fact.
- The verifier is a caller-answered `Decide` question whose sealed record the next pass cites. Rejected: an engine call to a model, because the engine holds no model and a replay must give the same bytes.
- The closing batch uses `InvalidateEdge` and `SupersedeEdge`. Rejected: deleting the loser, because history and `AS OF TX` would be lost.
- A non-conversation episode reuses the `Episode` node with a `kind`. Rejected: a second episode type, because seal and immutability rules would be copied.

Order: R700.9, R700.8, R155.8.

### Amendments
### Rejected alternatives (3.3.7 hardening, decision engine)
- `MEDULLA-DECISION-ENGINE-R057`: `R057`: the candidate cap stays at the 64-option `MAX_DECLARED_OPTIONS` of the declared source and is not made a per-source knob, because one cap keeps the matrix size the scorer allocates fixed.
- `MEDULLA-DECISION-ENGINE-R058`: `R058`: a graph-sourced record stays principal-scoped and is not widened to tenant scope, because a graph plan may read rows that only its author can see.
- `MEDULLA-DECISION-ENGINE-R122`: `R122`: the flag stays the existing `synthetic` boolean and is not widened to an origin enum, because the exclusion needs only a yes or no.
- `MEDULLA-DECISION-ENGINE-R167.7`: `R167.7`: the builder takes the generated pydantic model and not a loose mapping, so a wrong shape fails in the client and not after a network trip.
- `MEDULLA-DECISION-ENGINE-R752.756`: `R752.756`: the builder validates `irreversibility` against the two Rust enum values in the client, and does not copy the server's enum into a Python `Enum`, so the generated model stays the one owner.
- `MEDULLA-DECISION-ENGINE-R826.1`: `R826.1`: the Python goal model is named `IngestGoal` and not `Goal`, because the lifecycle `Goal` already holds that name in `medulla/generated/models.py` and the parity gate compares by name.
- `MEDULLA-DECISION-ENGINE-R832`: `R832`: breaches are advisory `deny:<CODE>` answers and not request errors, because a caller must tell a denied use from a malformed question and a refusal would hide the reason.
- `MEDULLA-DECISION-ENGINE-R814.9`: `R814.9`: the triples are merged into the projection document before the one commit and are not written by a second commit, because two commits would show a window where the surface exists without its candidates.
- `MEDULLA-DECISION-ENGINE-R142.104`: `R142.104`: the new op is `certification_by_digest` and does not overload `certification`, because that op already reads by component and definition digest and its wire shape is released.
- `MEDULLA-DECISION-ENGINE-R805.16`: `R805.16`: evidence is stored in the existing `revision-keys:<id>` artifact and not in a new store, because the revision row and its measurement keys already share one owner write.
- `MEDULLA-DECISION-ENGINE-R903`: `R903`: the catalog entries are tenant decision artifacts read by key prefix and not graph nodes, because the family needs the newest revision by key order and the artifact store gives that without a graph query.
- `MEDULLA-DECISION-ENGINE-R904.1`: Per-estimator theorems stated over exact arithmetic in one model file were chosen over testing the properties on sampled floats, because a sample cannot prove unbiasedness or consistency.
- `MEDULLA-DECISION-ENGINE-R904.2`: A separate declared float bound per estimator was chosen over one global tolerance, because estimators differ in condition number and a global value hides a loose bound.
- `MEDULLA-DECISION-ENGINE-R817.2`: A scheduled propose-only pass with human apply was chosen over an auto-apply on a win, because meaning changes alter every later answer and need a distinct reviewer.
- `MEDULLA-DECISION-ENGINE-R817.3`: One proposal carrier with a work kind was chosen over a separate store per kind, because review and audit stay one path.
- `MEDULLA-DECISION-ENGINE-R905`: Reusing the lease queue of MEDULLA-PLACEMENT-R786 with an AgentSlot cell was chosen over a private admission queue, because expiry and audit already live in the lease machine.
- `MEDULLA-DECISION-ENGINE-R906`: A question registered beside the existing ones with a fallback order in the consumer was chosen over an in-consumer scorer, because ranking evidence belongs to the engine.
- `MEDULLA-DECISION-ENGINE-R907`: A single Embedding provenance variant was chosen over a new record type, because the publisher premise already names the classifier and only the embedding link was missing.
- `MEDULLA-DECISION-ENGINE-R908`: A pure ranker inside the engine was chosen over ranking in the arbora world port, because the boundary standard gives ranking facts to the engine.
- `MEDULLA-DECISION-ENGINE-R910.1`: One typed class with an explicit three-state machine was chosen over extending the untyped `:Forecast` node, because model identity and licence must be checkable at write time.
- `MEDULLA-DECISION-ENGINE-R910.2`: Seasonal naive as a deterministic engine algorithm was chosen over a connector-side baseline, because every model must be scored against a baseline the engine itself can reproduce.
- `MEDULLA-DECISION-ENGINE-R910.3`: Scoring in the existing calibration module with a single learn writer was chosen over a second scoring kernel, because proper-score conventions and write authority already exist there.
- `MEDULLA-DECISION-ENGINE-R910.4`: Grouping on model, weights digest, series kind and origin was chosen over a per-model average, because a backtest score must never stand for live skill.
- `MEDULLA-DECISION-ENGINE-R910.5`: A family modelled on the scale family was chosen over a connector-side picker, because licence and track record are engine facts.
- `MEDULLA-DECISION-ENGINE-R910.6`: Split-conformal calibration with a typed abstention was chosen over reporting raw model quantiles, because uncalibrated intervals overstate confidence.
- `MEDULLA-DECISION-ENGINE-R910.7`: Extending the existing class check was chosen over a second gate, because one probabilistic-input rule must have one place.
- `MEDULLA-DECISION-ENGINE-R910.8`: Wiring through the two existing ingest routes was chosen over a new store method, because arbora already serves every engine method.
- `MEDULLA-DECISION-ENGINE-R910.9`: One served test with four outcomes was chosen over four unit tests, because the hot path through `SourceIngest` and `Decide` is the claim.
- `MEDULLA-DECISION-ENGINE-R133.9.1`: R133.9.1 puts the stall knobs in `run_governance::KNOBS` beside the quota knobs; a second knob table in `question_kind.rs` was rejected because that file holds no knob table and `knob_families.rs` already reads `run_governance`.
- `MEDULLA-DECISION-ENGINE-R133.9.2`: R133.9.2 subtracts the suspend gap only above the `stall.suspend_gap_ms` knob; subtracting every gap was rejected because small clock jitter would hide real idle time.
- `MEDULLA-DECISION-ENGINE-R133.9.3`: R133.9.3 registers the family in `registry.rs` beside the other served families; a registration in `crates/medulla-handler-decide-ladder` was rejected because that crate holds the trait and helpers and no concrete family.
- `MEDULLA-DECISION-ENGINE-R133.9.4`: R133.9.4 refuses a regressed clock instead of clamping idle time to 0; clamping was rejected because a wrong clock would then report a stalled run as healthy.
- `MEDULLA-DECISION-ENGINE-R134.11.1`: R134.11.1 answers review due as a served `Decide` question; a counter inside the harness plugin was rejected because the engine owns the policy pin and the sealed record.
- `MEDULLA-DECISION-ENGINE-R121.101.1`: R121.101.1 keeps `repeat_limit` in the new file's own `KNOBS`; a shared `run_governance` knob was rejected because the completion verdict is a separate question kind with its own table.
- `MEDULLA-DECISION-ENGINE-R121.101.2`: R121.101.2 starts every criterion `Failed` and lets evidence flip it; a default of `Verified` with a veto was rejected because a missing evidence entry would then pass silently.
- `MEDULLA-DECISION-ENGINE-R121.101.3`: R121.101.3 reads `finding_history` from the tenant's decision log; trusting a request field was rejected because a caller could reset the repeat count and avoid the send-back refusal.
- `MEDULLA-DECISION-ENGINE-R121.101.4`: R121.101.4 reads the settled gap through the caller's loop store; a settled flag sent in the request was rejected because a caller could lift the refusal itself.
- `MEDULLA-DECISION-ENGINE-R121.101.5`: R121.101.5 stores digests only in premises; storing the command text was rejected because it can hold secrets (constitution Article XX).
- `MEDULLA-DECISION-ENGINE-R653.9`: R653.9 settles a missing-rule gap only with a linked rule id; a free-text note was rejected because the settle must name a record a reader can open.
- `MEDULLA-DECISION-ENGINE-R652.15`: R652.15 derives the facts from the evidence and never accepts them as input; a writer API for the facts was rejected because a caller could then forge a proof standing.
- `MEDULLA-DECISION-ENGINE-R652.16`: R652.16 reads graph facts only through one constraint component; an `sh:sparql` rule was rejected because it would call the checker path and make validation impure.
- `MEDULLA-DECISION-ENGINE-R652.17`: R652.17 keeps the receipt as a record of what the connector said and adds the check as a second optional item; replacing the receipt was rejected because a connector report would then be lost as evidence.
- `MEDULLA-DECISION-ENGINE-R652.18`: R652.18 runs the checker as a child process under resource limits; linking it into the engine was rejected because a hostile export could exhaust the engine's own memory.
- `MEDULLA-DECISION-ENGINE-R704.12`: The heal is proposed by the caller from a `HealProposal` in the `Decide` answer, because `Decide` is advisory and writes nothing; letting the family create the governed action itself was rejected.
- `MEDULLA-DECISION-ENGINE-R704.13`: Data-bearing is decided by the inventory record at declaration and again at heal time, never by the playbook author's class label, because a label alone could mark a database restart as low-risk.
- `MEDULLA-DECISION-ENGINE-R704.14`: The approver rule is data in the `playbook.heal` kind, the count for a destructive heal travels with its proposal, and no new approval code is added, because a second approval path would need its own separation-of-duties proof.
- `MEDULLA-DECISION-ENGINE-R704.15`: Resolution needs both a passing query and an absent alert after the full window, because a silenced alert or a missing series would otherwise look healed.
- `MEDULLA-DECISION-ENGINE-R704.16`: The revert needs its own live unspent approval read at the edge, because a stored flag or the heal approval could be stale or spent and would let a revert run that nobody approved.
- `MEDULLA-DECISION-ENGINE-R704.17`: Targets come from tenant inventory records, never from alert labels alone, because a label is written by whoever raises the alert and could name a database.
- `MEDULLA-DECISION-ENGINE-R704.18`: The auto-approve policy is a governed declaration read live by the guard, because a copy in arbora or in the playbook component could outlive its revocation.
- `MEDULLA-DECISION-ENGINE-R704.7`: Staleness is compared by revision number rather than by timestamp, because a clock comparison could disagree between hosts.
- `MEDULLA-DECISION-ENGINE-R704.8`: The caller passes the declared operation effects with the question, because the engine cannot read the operation registry of the door and a playbook author must not set the effect.
- `MEDULLA-DECISION-ENGINE-R704.9`: The recurrence is derived from the caller's earlier decision records, not from a counter held in the engine, because `Decide` writes nothing and a second counter store would need its own writer.
- `MEDULLA-DECISION-ENGINE-R704.10`: Only the disk fraction is mapped because it is the one pressure measure with a bounded 0 to 1 range in the machine shape; temperature and fan readings have no portable bound.
- `MEDULLA-DECISION-ENGINE-R704.11`: The journey is one served test file with no production code, because the rows it proves already carry their own unit and served tests.
- `MEDULLA-DECISION-ENGINE-R911.1`: The case state lives in a `medulla-statechart` instance behind a new single-writer method `AlertCase`, as `Loops` does; the earlier idea that `Decide` stores the new state is rejected because `Decide` is advisory and writes nothing.
- `MEDULLA-DECISION-ENGINE-R911.2`: The correlator derives the root cause key from a declared `root_cause_map` in the playbook, and a producer-supplied key or a free-text label match is rejected because it lets one producer split or merge faults.
- `MEDULLA-DECISION-ENGINE-R911.3`: Auto-approve covers the heal action by reference to the approved declaration (`R821.10`) instead of a second approval by an agent, because no agent identity may approve.
- `MEDULLA-DECISION-ENGINE-R911.4`: The outcome and eligibility live in the statechart store behind the `AlertCase` handler, so no graph write path can forge a success count; a plain graph node written by arbora was rejected because any writer could raise the counter.
- `MEDULLA-DECISION-ENGINE-R911.6`: A resolve is accepted only from the principal of the alert source and only with a read that shows the alert absent, because the receiver token is shared and a holder of it could otherwise close a live fault.
- `MEDULLA-DECISION-ENGINE-R911.7`: `age_out` is bounded by an absolute `case.max_age_secs` (7 days) as well as the relative interval, because a relative clock alone lets a case that cycles through `Resolved` and `Open` live for ever; adding `age_out` edges from every live state was rejected because it changes the 47 edges that the theorems and the table pin.
- `MEDULLA-DECISION-ENGINE-R911.8`: The lookup is an op of the single-writer method with a read scope, not a Decide family method, so the verifier port reads the same store the writer uses.
- `MEDULLA-DECISION-ENGINE-R911.5`: The Lean model takes the edge table as generated data rather than a hand-copied table, so a changed edge in the engine changes the proof input and cannot drift from the proof.

### Decisions recorded with the cross-repo seams

- Case lookup for the verifier port: `MEDULLA-DECISION-ENGINE-R911.8` provides, `SCION-CONNECTOR-CONTROL-R951` consumes. Contract: [contracts/case-lookup-verifier.md](contracts/case-lookup-verifier.md).
- Credential reuse answer: `MEDULLA-DECISION-ENGINE-R832.1` provides, `ARBORA-IDENTITY-R023.3` consumes. Contract: [contracts/credential-reuse-answer.md](contracts/credential-reuse-answer.md).
- Served web page selection: `MEDULLA-DECISION-ENGINE-R802.3` provides, `ARBORA-OPS-R067` consumes. Contract: [arbora-served-operations.md](contracts/arbora-served-operations.md).
- A2A routing and fleet calls: `MEDULLA-DECISION-ENGINE-R044.2` provides, `ARBORA-A2A-R023` consumes. Contract: [arbora-a2a-routing.md](contracts/arbora-a2a-routing.md).
- Harness consumption of decisions: `MEDULLA-DECISION-ENGINE-R134.111` provides, `MERISTEM-HARNESS-CYCLE-R001` consumes. Contract: [harness-decision-consumption.md](contracts/harness-decision-consumption.md).
- Connector path outcomes: `MEDULLA-DECISION-ENGINE-R159.3` provides, `SCION-CONNECTOR-CONTROL-R904` consumes. Contract: [connector-control-feedback.md](contracts/connector-control-feedback.md).
- Program reuse in the run loop: `MEDULLA-DECISION-ENGINE-R135.16` and `MEDULLA-DECISION-ENGINE-R135.17` provide, `MERISTEM-HARNESS-CYCLE-R022` (children `.4` to `.8`) consumes. Contract: [harness-program-reuse.md](contracts/harness-program-reuse.md).
- Governed heal actions: `MEDULLA-DECISION-ENGINE-R704.12` provides, `ARBORA-OPS-R945` consumes. Contract: [arbora-governed-actions.md](contracts/arbora-governed-actions.md).
- Governed write-back proposals: `MEDULLA-DECISION-ENGINE-R615` provides, `SCION-GOVERNED-WRITEBACK-R006` consumes. Contract: [governed-writeback-proposals.md](contracts/governed-writeback-proposals.md).

### Amendments

### 2026-11-20: build-lane gaps in R160 and R830

- `MEDULLA-DECISION-ENGINE-R830.1`, `.2`, `.4` and `.7` are now naming rows. On main no code moves `Certificate.status`, `ComparativeStageBudget.stage`, `EditFact.status` or `PlanItem.status` after construction. Each field is renamed with its serde key unchanged, and no machine is added.
- `MEDULLA-DECISION-ENGINE-R830.3` is a naming and cleanup row. A decision job is written once, in its terminal outcome. `DecisionJobState` becomes `DecisionJobOutcome` with two variants. The never-written `Queued`, `Running` and `Cancelled` variants are deleted.
- `MEDULLA-DECISION-ENGINE-R830.6` reuses the existing durable loop statechart as the one machine. It adds the typed `LoopState`, builds the chart's state list from it, makes `view_of` the one writer, and routes unfired events to `TRANSITION_REFUSED`. A second `apply` machine would be a parallel route.
- `MEDULLA-DECISION-ENGINE-R830` now names its root test in the landed `gap_machine.rs`, because the planned `solve_machine.rs` no longer exists.
- `MEDULLA-DECISION-ENGINE-R160.2` returns `RenderedPackageValidation`, not the receipt, so the pure rule reads no clock. The handler mints the receipt.
- `MEDULLA-DECISION-ENGINE-R160.4` names the one refusal enum, `PublicationRefusal`, with four codes. The R160.2 codes `PACKAGE_RUN_SET_INCOMPLETE` and `PACKAGE_POLICY_MISMATCH` are removed, because a run entry carries no tenant or policy revision. R160.2 now depends on R160.4.

### 2026-11-20: build-lane gaps in R828, R160, R814.3, R650.3, R132.3 and R173.8

- `MEDULLA-DECISION-ENGINE-R828` owns the decision side only: the `ResolveConflict` family and the `ConflictDecider` seam, both on main. The call from `merge_conflicts` belongs to `MEDULLA-BRANCH-MERGE-R005`, which consumes the seam.
- `MEDULLA-DECISION-ENGINE-R160.3` takes its run history from `DecisionLog` `learn` writes of the new `LearningWrite::PackageRun`, stored once under `package_run/<digest>/<run_id>`. `RunOutcome` is not the source: it records retrieval runs and holds no package digest. Receipts live under `package_publication/<digest>`, and the catalog serves a package only when one exists. R160.5 and R160.6 read and seed through those keys.
- `MEDULLA-DECISION-ENGINE-R814.3` adds no second selector. The exact solve already fills the one system-prompt slot, and the choice surfaces at `AssemblyResult.agents[i].system_prompt`. A system-role pack prompt becomes a `SystemPrompt` component, and `select_system_prompt` narrows that slot's candidates before the solve.
- `MEDULLA-DECISION-ENGINE-R650.3` attaches descriptors to designations only. They are read from the pack projection graph through one codec, which moves to `medulla-persistence-records`. Assembly keeps the side-effect facts the pack import already derives, so `CandidateFacts` and assembly record bytes do not change.
- `MEDULLA-DECISION-ENGINE-R132.3` maps an admitted entry to premise `<fact_key>=<value>` with the new `RetrievedEntry` provenance. A refused entry becomes no premise.
- `MEDULLA-DECISION-ENGINE-R173.8` places the `editStatus` guard in the mutation compiler, beside the typed metadata admission. It refuses every caller write of the field, `proposed` included, so no graph read is needed. `HarnessEdit` gains a `Create` op that writes the initial `proposed`, and generic-write creation moves there. `HarnessEdit` is told apart by an explicit `StatusWriter` on the compile context, because main passes the compiler nothing else that distinguishes it. No other production writer of `editStatus` exists on main.

### 2026-11-20: spec-gap pass 3b (R701.3, R156.2, R801.7, R814.2, R162.5, R171.5, R831.5, R831.8, R831.11, R121.100)

- `MEDULLA-DECISION-ENGINE-R701.3` reads and writes one caller graph: every `FailureOp` variant carries `graph`. Failed `RunTrace` nodes are read through the filtered view; `HealthAnomaly` nodes are not, because they carry no run trace and belong to the incident path. The handler returns a `PlannedWrite` and the router commits it as one `BatchUpdate` through `dispatch_graph_op`, the pattern `incident.rs` already uses. Gap nodes are `gap:<sha256 of signature>` of the new class `:FailureGap`, which is not a `:CapabilityGap`.
- `MEDULLA-DECISION-ENGINE-R156.2` owns only the pure `compile_skill_workflow`. The served compile-then-lookup proof belongs to R156.3.
- `MEDULLA-DECISION-ENGINE-R801.7` is one more `UsageOp` (`Read`) with a closed `UsageReadView` kind and a per-op scope and mutation flag. `DayRollup` moves to the wire types crate. Records page 1000 at a time behind a hex cursor that `USAGE_BAD_CURSOR` confines to the caller's tenant. The consumer is the arbora `usage.read` operation.
- `MEDULLA-DECISION-ENGINE-R814.2` is the selector kernel only. Its one caller is the R814.3 narrowing step, which builds candidates from the Agent Library scope. No external producer feeds it.
- `MEDULLA-DECISION-ENGINE-R162.5` keeps the `shielding:*` premise spelling on main. The depth is bound by the policy digest, not by a premise.
- `MEDULLA-DECISION-ENGINE-R171.5` keeps the main `admission:view` spelling and adds the attach and gap claim premises in the same space-separated `key=value` form.
- `MEDULLA-DECISION-ENGINE-R831.5` and `R831.8` rename the Rust names and keep the wire keys with `serde(rename)`, the R830.3/R830.11 pattern. Wire bytes, program digests and stored layouts do not change, so there is no upgrade row. The kernel `MonitorVerdict` is the one verdict type, and the wire enum becomes `AdapterVerdict`.
- `MEDULLA-DECISION-ENGINE-R831.11` renames the Python `TrainingRunStatus*` mirrors to `TrainingRunOutcome*`. No `Queued` or `Running` word exists to mirror.
- `MEDULLA-DECISION-ENGINE-R121.100` extends the one served `step_verification` family and its one `StepVerification` type. No second type, file or question kind is created. `StepVerdict.passed` becomes the `StepOutcome` kind (`verified`, `failed`, `uncertain`), checks may carry an interval bounded by `verify.max_interval_width`, and later steps are listed as `withheld`. The trace order is the dependency chain, so no cycle or unknown-dependency code exists.

### 2026-11-20: pass-3b gaps in R163, R139.100, R869, R829.1, R128.9, R093.2.1, R614.6, R134.110.7, R174.9.7, R019.100.2 and R148.4

- `MEDULLA-DECISION-ENGINE-R163.3` opens its view with `intake_view` from one `QuestionKind::GraphIntake` arm of the `graph_view` chain, reads `TypedValue::IntakeSources` from param `intake_sources`, and answers one `resolved_set` option. `R163.4` refuses by abstention with three registered `GRAPH_INTAKE_*` codes, the form `command_config` and `field_shielding` use.
- `MEDULLA-DECISION-ENGINE-R139.100` is retired. Graph reference resolution has one route, the `GraphIntake` family; `ComparativeAnalysisPlan` keeps its unified-query pins.
- `MEDULLA-DECISION-ENGINE-R869.1` to `R869.3`: a fact use is reified as `:FactUse` with the node id as a string, the graph version the action read and the sha256 of the msgpack blob at that version (`GraphCore::node_properties_at`). Ingest is a typed `ActionRecords` source batch extension, validated like transcripts. The why chain is one stored UQL query, `why_action`.
- `MEDULLA-DECISION-ENGINE-R829.1` keeps four entries. Tool ranking is `ToolRelevance` (R134.110). Candidates are a `RankCatalog` of up to 2,000 options (typed refusal `CANDIDATE_SET_TOO_LARGE` above that; the 64-option bound of `Declared` is unchanged for other questions), with text keys `rank.name`, `rank.description` and `rank.kind`. The answer carries the best 64 scores and `ranked_total` (the number ranked); the 64 bounds of `Advisory.scores` and the sealed feature matrix are unchanged.
- `MEDULLA-DECISION-ENGINE-R128.9` drops `HARNESS_TOOL_SUBSET_ABSTAINED`. An abstained part is named by its `missing_fact` entries.
- `MEDULLA-DECISION-ENGINE-R093.2.1` is retired. The gold items are cost-budgeted assemblies, which a token-budgeted `tool_subset` answer cannot label.
- `MEDULLA-DECISION-ENGINE-R614.6` names the served handler in `medulla-server-graph`, a 1,000-node project test, the bench function and the two baseline entries.
- `MEDULLA-DECISION-ENGINE-R134.110.7` proves the connector-pack `Withdrawn` case in the served tests crate, where the pack import fixture lives.
- `MEDULLA-DECISION-ENGINE-R174.9.7` is retired. Drift refresh is `FreshnessRefresh` and Document supersession is `MEDULLA-UNIFIED-DATA-PLANE-R651.7.2`.
- `MEDULLA-DECISION-ENGINE-R019.100.2` puts the receipt, the pure check and the knob in a new `approval.rs`. The check runs first in both commit functions.
- `MEDULLA-DECISION-ENGINE-R148.4` states the wire form main uses: an abstained record carrying the code.


Agents raise flags with `Method::KnowledgeFlag` (R708). The harness exposes the call as an always-on tool (R715, MERISTEM-HARNESS-CYCLE-R093). A human correction in the same session enters through `Method::CorrectionRecord` (R702) and links to the flag.

A scheduled curator worker claims the curation loop (R653), reads `CurationOp::Inputs` (R709) and sends `Propose`. The engine checks contradictions, records an evaluated revision and leaves adoption to the revision lifecycle (R805). The engine calls no model. Skill content publishes through R160. Domain and data-access entries use subject kind `KnowledgeEntry`.

Friction reports (R710) feed `FailureIngest` (R701) and walk one explicit state machine. Skill evaluation (R711), ablation and canary (R712), telemetry and measures (R713) and tiers (R714) share the revision lifecycle and the usage ledger. The vocabulary classes are in `MEDULLA-ORCH-VOCAB-R817`. The served operations are in `ARBORA-OPS-R950` to `ARBORA-OPS-R958`. The skill content is in `US-CONTENT-R009` to `US-CONTENT-R015`.

### Foreach task steps and fitted topics (R134.111.19 to R134.111.22, R614.2.5 to R614.2.7)

- Foreach: `Method::Decide` → `handle_decide` → `task_plan` (`crates/medulla-handler-decide-policy/src/decide/stat_task_plan.rs:503`) → `plan_explicit_tasks` (`crates/medulla-decision-task-plan-types/src/decision/task_plan.rs:411`). The engine validates the bounds and the bindings. The engine never runs a step. Arbora runs the expansion (`ARBORA-RELEASE-R003.4.14`).
- Fitted topics: `Method::SemanticEnrich` op `FitTopics` → `crates/medulla-server-graph/src/dispatch/graph_pipeline/semantic_enrichment.rs` → `fit_topics` in `crates/medulla-enrich/src/semantic.rs`, beside `classify` (`:353`).

Decisions. A foreach step has a fixed maximum, because the engine must prove a bound before any run. A data-dependent loop has no static bound, so it is not adopted. The hold-out floor replaces a fixed confidence cut of R614.2.3 only when a fit exists.
- Verifier verdicts for contradictions and entity matches: `MEDULLA-DECISION-ENGINE-R700.9` and `MEDULLA-UNIFIED-DATA-PLANE-R030.13` provide the questions `verify_contradiction` and `verify_entity_match`, `SCION-SOURCE-INGEST-R932` consumes them. Contract: [scion-verifier-callback.md](contracts/scion-verifier-callback.md).

### 2026-12-13: R651.4's tenant gate compares one canonical identity

Decision, no refusal outcome changes. R651.4 refuses a `MemoryRemember` whose
`record.tenant` differs from the verified tenant, answering byte for byte like a
record that does not exist. The verified tenant is the carrier's opaque
`carrier-tenant:<digest>` scope (MEDULLA-FEDERATED-QUERY-R078.3: the canonical
tenant identity, under which the raw tenant id and the opaque form of one
tenant compare equal), while a record carries the caller's raw spelling of it.
The gate and the stored-record decode therefore compared a raw spelling against
the opaque scope with plain string equality and refused every served remember
with `memory record <id> does not exist`. Both comparisons now read through
`medulla_types::tenant_identity::same_tenant`, so "differs from the verified
tenant" means a different canonical identity and nothing else. The foreign-tenant
refusal is unchanged; the L3 regression is
`memory_surface_tests.rs::raw_and_opaque_spellings_name_one_tenant`.

### 2026-12-14: participant lookups compare canonical tenant identities

Decision, no refusal outcome changes for a same-tenant caller. The participant
surface stores every `Participant` node under the canonical carrier scope
(`tenant_scope_of`, the opaque form the gateway's `MutationCtx.tenant_scope`
carries), while the cross-surface readers — the `Claims` perspective check
(R652.9), the ask handler (R655.4) and the card kernel (R655.3) — consulted it
with the request's raw `verified.tenant()` spelling. `read_stored` compares the
stored `tenant_scope` with plain string equality, so every perspective claim
refused `PARTICIPANT_NOT_VISIBLE` for a participant the same request had just
stored, and the served response boundary masked the code because the `Claims`
method contract did not declare it. The surface's one participant reader
(`stored_participants`, through its one row reader) now compares the stored
scope with the caller's scope through `medulla_types::tenant_identity::
same_tenant` — the same one-tenant-one-identity rule the 2026-12-13 R651.4
amendment applied to the memory gate — so a lookup never depends on which
spelling its caller holds: the gateway's canonical scope, a served request's
raw claim and an engine test's raw seed all equate when they name one tenant.
Resolving the argument through `tenant_scope_of` before a plain-equality read
was rejected: it is idempotent only for canonical callers and would have
broken the engine's own L3 perspective tests, which seed the raw
`tenant-shared` scope. A participant of another canonical identity still reads
as absent; the cross-tenant negative is unchanged.
### 2026-12-14: R128.15's served second-tenant case is the auth-boundary refusal

One tenant per engine is the deployment architecture (MEDULLA-IDENTITY-R727:
`validate_deployment_binding` admits exactly the pinned
`RequestContextPolicy.expected_tenant` and refuses every other context with
`AUTH_TENANT_MISMATCH` before dispatch; the same amendment shape the
cross-source-competency rows recorded on 2026-12-13). R128.15's third case
therefore asserts the refusal a foreign-tenant Decide actually receives —
`AUTH_TENANT_MISMATCH` at the door, the request never reaching the
`harness_config` family — and no longer expects `HARNESS_PROFILE_UNKNOWN` from
the served journey. The family's tenant-scoped refusal itself is unchanged and
stays proven below the door by the R128.8 L3 case
(`other_tenant_profile_is_refused`): a profile outside the tenant refuses
alike with `HARNESS_PROFILE_UNKNOWN`. The profile stays invisible to the
second tenant because its request is never answered at all.

### 2026-12-14: R656.4's served foreign-tenant case is the auth-boundary refusal

R656.4's hot-path proof closes with a second tenant asking for the first
tenant's saved profile and expected the family's `PROFILE_NOT_VISIBLE`. Under
the one-tenant deployment (MEDULLA-IDENTITY-R727.1, the reading R128.15's
third case took above) the foreign-tenant context is refused at the door with
`AUTH_TENANT_MISMATCH` before dispatch, so the served journey asserts that
refusal; the profile stays invisible because its request is never answered.
`PROFILE_NOT_VISIBLE` is the store and family-layer non-disclosing envelope —
an unknown profile (R656.5), another tenant's scope, one the caller may not
read — and stays proven below the door by the handler case
`profile_ref_without_access_is_refused`
(`crates/medulla-server-served-handler-tests/src/split_tests/medulla_handler_decide_harness_config_tests.rs`),
which test-spec.md already names as this row's proof. The engine is
spec-correct and unchanged.

### 2026-12-14: R176.3's load-set agent read tolerates plain property-graph nodes

R714.6's served journey asks its `load_set` question of the tier graph, and
that graph legitimately carries bare-id nodes: the L3 proof seeds `principal:`
and `platform` nodes verbatim (`skill_tier_tests.rs::member`), and team
membership is read from `memberOf` edges between them. The agent read
(`read_agents` in `crates/medulla-handler-decide-ladder/src/decide/stat_load_set.rs`,
the R176.3 graph read) projected the graph core through the strict RDF export,
which refuses any node or edge endpoint whose id is not an RDF term
(`<iri>` / `_:bnode`) — one bare id refused the whole `Decide` with an
uncoded INTERNAL. The read now projects the RLS-filtered view through
`export_view_triples`, the projection query-time shape validation already
uses: an endpoint that is not a term is a plain property-graph element
with no RDF identity, so it contributes no agent instead of failing the read,
and the agent set is read behind the ordinary read ACL this function's
contract already names. A connector-pack graph (R176.6) is term-id throughout
and its projection is unchanged; the strict core export stays for the
reproject surfaces that require an RDF-modeled graph. Refusal codes and the
answer shape are unchanged. Exposed by the R714.6 hot-path proof: its
load-set step was the first served exercise of this read over a plain graph.
### 2026-12-14: participant lookups resolve the caller's tenant spelling

Decision, no refusal outcome changes for a same-tenant caller. The participant
surface stores every `Participant` node under the canonical carrier scope
(`tenant_scope_of`, the opaque `carrier-tenant:<digest>` form the gateway's
`MutationCtx.tenant_scope` carries), while the cross-surface readers — the
`Claims` perspective check (R652.9), the ask handler (R655.4) and the card
kernel (R655.3) — consulted it with the request's raw `verified.tenant()`
spelling. `read_stored` compares the stored `tenant_scope` with plain string
equality, so every perspective claim refused `PARTICIPANT_NOT_VISIBLE` for a
participant the same request had just stored, and the served response boundary
masked the code because the `Claims` method contract did not declare it. The
surface's one participant reader (`stored_participants`) now resolves its
argument through `tenant_scope_of` before the stored-row comparison — idempotent
for the surface's own canonical callers, so the Participant method, the
membership writes and `ParticipantRead` change nothing — implementing the same
one-tenant-one-identity rule R651.4's amendment applied to the memory gate. A
participant of another canonical identity still reads as absent; the
cross-tenant negative is unchanged.
- Series forecasts: connector tool `forecast` to `Method::Decide` question `forecast_model` (`crates/medulla-handler-decide/src/decide/stat_decide.rs:132`), then `Method::SourceIngest` to `prepare` (`crates/medulla-handler-ingest/src/source_ingestion.rs:70`); baseline runs through `Method::MineForecast` to `materialize_forecast` (`crates/medulla-handler-mining/src/mining/classic.rs:285`).

### Withdrawn verification evidence

- `MEDULLA-DECISION-ENGINE-R814`: The row was named by a commit that filed or progressed it without landing the proof its tests name; acceptance stays open until those planned tests are written and bound.

### Comparison records (R707.7)

`Method::ComparisonRecord` is a sibling of `Method::FeatureLedger`. The two differ in lifetime: a ledger entry is one gap we may close, and a comparison is one dated study of several subjects. The seal is one pure pass: level states, matrix, absorption verdicts and changes, in that order. The review reuses the ledger and the proposal writer, so a gap has one tracked record and one reviewed path into a spec. Reads are graph queries. Collecting the findings stays with the host's harness, because it needs web and repository reads.

### Measured evolution (R817.4 to R817.13)

One scheduled pass reads signals, ranks causes, drafts proposals and writes the weekly report. It extends the interpretation pass of R817.1 and the revision stages of R805. Every kind of proposal passes one check, `check_measured_gain`, before it is published. The check compares with the baseline measured now, so an old best score never blocks a change. The pass runs no candidate and edits nothing. Owners change skills, code, connectors and packs after a person approves.

## Cross-repo seams

- Served web page selection: `MEDULLA-DECISION-ENGINE-R802.3` provides, `ARBORA-OPS-R067` consumes. Contract: [arbora-served-operations.md](contracts/arbora-served-operations.md).
- A2A routing and fleet calls: `MEDULLA-DECISION-ENGINE-R044.2` provides, `ARBORA-A2A-R023` consumes. Contract: [arbora-a2a-routing.md](contracts/arbora-a2a-routing.md).
- Harness consumption of decisions: `MEDULLA-DECISION-ENGINE-R134.111` provides, `MERISTEM-HARNESS-CYCLE-R001` consumes. Contract: [harness-decision-consumption.md](contracts/harness-decision-consumption.md).
- Connector path outcomes: `MEDULLA-DECISION-ENGINE-R159.3` provides, `SCION-CONNECTOR-CONTROL-R904` consumes. Contract: [connector-control-feedback.md](contracts/connector-control-feedback.md).
- Program reuse in the run loop: `MEDULLA-DECISION-ENGINE-R135.16` and `MEDULLA-DECISION-ENGINE-R135.17` provide, `MERISTEM-HARNESS-CYCLE-R022` (children `.4` to `.8`) consumes. Contract: [harness-program-reuse.md](contracts/harness-program-reuse.md).
- Governed write-back proposals: `MEDULLA-DECISION-ENGINE-R615` provides, `SCION-GOVERNED-WRITEBACK-R006` consumes. Contract: [governed-writeback-proposals.md](contracts/governed-writeback-proposals.md).

Decisions. An alert case is one explicit machine (`MEDULLA-DECISION-ENGINE-R911`), and heal execution is a governed action (`R704.12`). The engine decides each edge. Arbora and the triage agent only carry events and run approved steps. Auto-approve stays limited to declared low-risk playbooks on targets that are not data-bearing, under a governed declaration, after three verified successes per target. Every live state has a deadline, so no case waits for ever.
- Forecast model choice: `MEDULLA-DECISION-ENGINE-R910.5` provides, `CONN-DATA-SCIENCE-MCP-R013` consumes. Contract: [forecast-model-choice.md](contracts/forecast-model-choice.md).
- Forecast record ingest: `MEDULLA-DECISION-ENGINE-R910.8` provides, `CONN-DATA-SCIENCE-MCP-R014` consumes. Contract: [forecast-record-ingest.md](contracts/forecast-record-ingest.md).
- Proof export: MEDULLA-DECISION-ENGINE-R652.18 consumes CONN-LEAN-MCP-R010 (contracts/proof-export.md).
- Span read digest: `MEDULLA-DECISION-ENGINE-R153.7` provides, `ARBORA-OPS-R868.1` consumes. Contract: [read-span-digest.md](contracts/read-span-digest.md).
