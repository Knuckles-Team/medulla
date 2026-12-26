# MEDULLA-PLACEMENT — Research

Phase 0 unknowns and their resolution status.

## Production deployment template (Arbora, typed packs)

Unknown: the production deployment template and fleet-tool components do not exist in any Agent Library yet, so the assembled step-graph proof cannot run against production templates. Status: BLOCKED on the owner. The engine proof runs over a fixture template held in the tenant Agent Library (one template per target with the `render-artifact`, `apply` and `verify` slots and three tool components). Arbora publishes the production templates and components as a typed pack; the consumer link is ARBORA-DEPLOY-R017.

## Capacity adjustment ownership (decision engine)

Unknown: who owns the typed capacity adjustment proposal and verdict. Status: DECIDED. The question, verdict and the nine refusal codes live in `MEDULLA-DECISION-ENGINE-R824` under `MEDULLA-DECISION-ENGINE-R112`; model concurrency, circuit breaking and GPU group budgets live in `MEDULLA-DECISION-ENGINE-R825`. Arbora generates the AIMD proposal and actuates. This spec keeps one rule: the evaluator reuses the placement headroom premise and adds no second controller.

## Decision: Leader lease is a tenant-graph record

**Decision.** The leader lease is a tenant-graph lease record updated by compare-and-set on its revision (`MEDULLA-PLACEMENT-R751.761`), modelled as an explicit state machine Free, Held, Expired. Schedules are tenant-graph records. The task-kind to job-spec mapping is a closed table beside the schedule kinds (`MEDULLA-PLACEMENT-R751.762`).

## Decision: Schedule run policy is one decision function over one run record

**Decision.** Each due window is decided by one pure function, `decide_window` (`MEDULLA-PLACEMENT-R751.755`, `R751.756`, `R751.757`, `R751.760`), in a fixed order: paused, missed, budget, overlap, group active, group spacing. A skip is a final recorded outcome with a reason; nothing is queued. The tick task keeps one `ScheduleRun` record per schedule in the tenant graph (cursor, last fired window, active work item, budget usage of the period) and writes it in one batch with the tick node. Pause is the explicit `ScheduleMachine` (Enabled, Paused, AwaitingOwner; Pause, Resume, OwnerLost, OwnerRecorded); the served methods answer a repeat idempotently before calling the machine, so the machine itself refuses the repeat. Resume records `resumed_ms` and every window before it is a paused window, so a window that passed while paused is never fired late. The budget is run seconds and tokens per budget period; a run reports usage through its completed result, and a run that reports none is charged its wall time in whole seconds, at least one. Group membership is the tenant's schedules that name the same group; the group check reads the other members' run records and work items, so no new store is needed. A scheduled task kind may require a worker capability (`association.remote`), which lets a run stay active until a worker takes it.

**Why.** One function with one input record keeps the rules testable without a server and keeps every skip reason in one place; the run record carries the only mutable schedule state outside the owner-written `Schedule` node, so the owner's updates and the tick never write the same node.
## Placement decide wiring (MEDULLA-PLACEMENT-R001.7)
Decision: the placement question is a typed `PlacementQuestion` parameter (graph, body, engine-filled `read`), the same shape as the standalone topology question, so the facts and headroom the decision used are recorded in its inputs and replay reads the same values. Policy caps are `placement.*` policy knobs (the policy digest is already in the record), not a policy node. Capacity headroom is per target and dimension (`placement:<target>:cpu`, `placement:<target>:memory`) in the existing capacity ledger, which gains the `memory` resource class; no second ledger and no capacity in the target facts. A target with no cell named in the request has zero headroom and is eliminated as `capacity:headroom<demand`.

## Move and shard placement machines (R783.7, R783.11)
Decision: `MovePhaseMachine` and `ShardPlacementMachine` live beside their enums in `cross_node_elasticity/`; each holder has one writer (`MoveCheckpoint::advance`, `ShardPlacement::transition`). The census writer lists named `drain.rs` (writes `DrainPhase`) and `Cluster.kill`/`restart` (writes the harness member state); those are other types and are not routed (SM-CENSUS-WRITERS). A move's entry state follows its kind (`MovePhase::entry_for`), so `MoveCheckpoint::new` takes no phase.

## Schedule machine location (R785.1)
Decision: the schedule machine moves to `medulla-types::schedule_machine` so the stored `ScheduleRecord` and the served `ScheduleView` carry one closed enum; `medulla-protocol-types` cannot depend on `medulla-jobs`. Wire text is unchanged (`enabled`/`paused`); the contract schema now names the enum (WIRE-REGEN needed for the schema vectors).

## Control lease mirror (R785.2)
Decision: `ControlLeaseStatus` in the hand-maintained `medulla/generated/models.py` becomes a `str` enum of the four Rust variants (WIRE-REGEN needed).

## Placement abstentions (R001.10)
Decision: a cost cap above the pinned `placement.max_relative_cost` abstains `PolicyLoosening{field: max_relative_cost}` instead of failing the request; a target with no declared facts is `UnknownFact` (never guessed); every other elimination is one `Infeasible` constraint, a short capacity cell named `lease:<cell>:<class>` (the same name the headroom premise carries). The family's own codes (`PLACEMENT_FACTS_INVALID`, `CAPACITY_UNAVAILABLE`) live in the decision-types placement module so `codes::resolve` knows them.

## Placement plan scale (R700.2)
Decision: the exact solver holds at most 4,096 binaries, so the plan is solved by an exact decomposition, not by a heuristic: services that can all stay on their declared, capable current hosts stay (the move level is then at its lower bound and the host level cannot fall by moving them), and only the rest enter the 0-1 program. A larger program, or an exhausted node budget, abstains `BudgetExhausted`. The node budget is the decision-policy knob `placement.node_budget`.
## Stored row revisions without a table change (R780.3, R781.4)

Decision: a change to the stored shape of a row in an existing table is a logical schema revision of that table (`eg.logical.<table>.v<n>`), which is already part of the layout digest. The previous digest is declared as a lineage predecessor with the same table set; the offline upgrade rewrites the rows in the commit that replaces the manifest. No migration runs at open, and no compatibility reader exists. Why: the only other way to move the digest is to invent a table, and the registry, the refusal code, the operator document and `store-upgrade` already follow a declared predecessor.
## Placement why-not (MEDULLA-PLACEMENT-R001.9)
Decision: the why-not of a placement answer is the sealed `WhyNot` of the decision record, carried as `FamilyAnswer::Placement(PlacementAnswer { why_not })` in the record's one family answer, so no second why-not type exists. `PlacementVerdict::why_not` builds it: an eliminated target carries `Violation::Placement { reason }` with the stable `as_why_not` string; a feasible but costlier target carries `forced_objective` (its relative cost as the one objective level) and the reason `costlier than <chosen> (<cost> > <best>)`. The chosen target has no entry. An abstained answer carries none, because its `Infeasible` reasons already name every target. The new `Violation` variant is a wire change: the Python generated models and wire vectors need the WIRE-REGEN refresh (the Python `Violation` union already lacks `PrimitiveContract`).

## Review

- Author: the crate-split spec lane, which re-pointed paths and added row clauses
- Reviewer: independent-review-split-B
- R-1: R781.4 marked four existing tests planned and placed the encrypted-shard tests in the step file. Closed by: MEDULLA-PLACEMENT-R781.4
- R-2: R781.4 Trigger, Outcome, Refuses and the failure-mode reasons were checked against `reservation_tombstone.rs` and `lineage.rs`; they hold. Closed by: MEDULLA-PLACEMENT-R781.4
## Grounding

- Placement question: `crates/medulla-server-router/src/dispatch/router/decision_plane.rs:367` serves `Method::Decide`, which reaches `crates/medulla-handler-decide/src/decide/stat_decide.rs:188` (`serve`).
- Placement read and outcome: `crates/medulla-handler-decide-ladder/src/decide/stat_placement.rs:170` (`with_read`) and `:234` (`placement_outcome`), owned by MEDULLA-PLACEMENT-R001.7.
- Pure feasibility: `crates/medulla-decision-types/src/decision/statistical/placement.rs:258` (`place`) and `:91` (`check`), owned by MEDULLA-PLACEMENT-R001.6 and MEDULLA-PLACEMENT-R001.4.
- Family registry: `crates/medulla-handler-decide/src/decide/family/registry.rs:138` registers the placement family.
- Placement plan: `crates/medulla-decision-policy/src/solve/placement.rs:98` (`plan_services`) and `crates/medulla-handler-decide-ladder/src/decide/stat_placement_plan.rs:154` (`with_read`), owned by MEDULLA-PLACEMENT-R700.2 and MEDULLA-PLACEMENT-R700.3.
- Worker admission: `crates/medulla-handler-jobs-workers/src/worker_registry.rs` (`try_handle`) calls `crates/medulla-handler-jobs-workers/src/worker_admission.rs` (`admit_worker_task`), owned by MEDULLA-PLACEMENT-R002.4.
- Heavy capability routing: `crates/medulla-handler-jobs/src/jobs/host_capabilities.rs:39` (`declared_for`), `:145` (`refuse_uncovered`) and `crates/medulla-jobs/src/store.rs:877` (`claim_next_routed`).
- Association bound: `crates/medulla-handler-jobs/src/jobs/submit.rs:9` (`MAX_ASSOCIATION_DISTINCT_ITEMS`) and `:369` (`validate_association_cardinality`), owned by MEDULLA-PLACEMENT-R003.1.
- Claim pacing: `crates/medulla-resource/src/admission.rs:97` (`ClaimPacer`) and `:129` (`try_claim`), owned by MEDULLA-PLACEMENT-R750.751.
- Schedule tick: `crates/medulla-handler-jobs/src/jobs/schedule_tick.rs:169` (`tick_pass`) calls `crates/medulla-jobs/src/schedule_run.rs:218` (`decide_window`) and `crates/medulla-jobs/src/leader_lease.rs:248` (`contend`).
- Schedule machine: `crates/medulla-method-contract/src/schedule_machine.rs` (`ScheduleState::apply`), reached from `crates/medulla-handler-jobs/src/jobs/schedules.rs:294` (`set_state`).
- Capacity lease machine: `crates/medulla-mutation-types/src/capacity_lease.rs:234` (`CapacityLeaseState`) and `:705` (`CapacityLease::fire`), owned by MEDULLA-PLACEMENT-R782.1 and MEDULLA-PLACEMENT-R786.3.
- Circuit breaker machine: `crates/medulla-resource/src/admission.rs:263` (`CircuitBreaker::apply`), owned by MEDULLA-PLACEMENT-R784.1.
- Reservation upgrade: `crates/medulla-storage-layout/src/row_upgrade/reservation_tombstone.rs:92` (`convert`), owned by MEDULLA-PLACEMENT-R781.4.
- Job authority: `crates/medulla-handler-jobs/src/jobs/submit.rs:86` (`captured_authority`), owned by MEDULLA-PLACEMENT-R790.1.
- Client placement: `medulla/placement.py:315` (`PlacementDirectory`) and `medulla/placement.py:191` (`Breaker`), owned by MEDULLA-PLACEMENT-R611.1.
<!-- frag:MEDULLA-PLACEMENT-R786.10 -->
- The queue-or-deny line is `crates/medulla-resource-store/src/redb_store/capacity_lease.rs:619` and the in-memory twin is `crates/medulla-mutation-types/src/capacity_lease.rs:960` (row MEDULLA-PLACEMENT-R786.10).
- The served answer type is `CapacityAcquireResult` at `crates/medulla-work-types-orchestration/src/native_control.rs:223` (row MEDULLA-PLACEMENT-R786.10).
<!-- /frag:MEDULLA-PLACEMENT-R786.10 -->
<!-- frag:MEDULLA-PLACEMENT-R786.11 -->
- The renew edges are B05 and B06 in `crates/medulla-mutation-types/src/capacity_lease.rs:400` to `:440` and the guard facts at `:332` (row MEDULLA-PLACEMENT-R786.11).
- The knob declaration style is `crates/medulla-server-request-context/src/knob_config.rs:467` (row MEDULLA-PLACEMENT-R786.11).
<!-- /frag:MEDULLA-PLACEMENT-R786.11 -->
<!-- frag:MEDULLA-PLACEMENT-R786.12 -->
- The helpers are in `tests/durable/test_capacity_lease_served.py:51` and `:88` (row MEDULLA-PLACEMENT-R786.12).
<!-- /frag:MEDULLA-PLACEMENT-R786.12 -->
<!-- frag:MEDULLA-PLACEMENT-R700.7 -->
- The request and host types are `crates/medulla-decision-types/src/decision/statistical/placement_plan.rs:21` to `:105` and the size bounds at `:12` (row MEDULLA-PLACEMENT-R700.7).
- The abstain enum is `crates/medulla-decision-types/src/decision/record/outcome.rs:29` and the host fact parse is `crates/medulla-handler-decide-ladder/src/decide/stat_placement_plan.rs:97` (row MEDULLA-PLACEMENT-R700.7).
- The host facts are declared by MEDULLA-MACHINE-R012.2 (row MEDULLA-PLACEMENT-R700.7).
<!-- /frag:MEDULLA-PLACEMENT-R700.7 -->
<!-- frag:MEDULLA-PLACEMENT-R700.8 -->
- The harness is `crates/medulla-handler-decide-served-stat-tests/src/decide/stat_tests/placement_plan_tests.rs:24` and the wire client test is `tests/decide/test_placement_plan_served.py:78` (row MEDULLA-PLACEMENT-R700.8).
<!-- /frag:MEDULLA-PLACEMENT-R700.8 -->
<!-- frag:MEDULLA-PLACEMENT-R791.1 -->
- The proved functions are `crates/medulla-decision-policy/src/solve/placement.rs:98` and `crates/medulla-mutation-types/src/capacity_lease.rs:216` (row MEDULLA-PLACEMENT-R791.1).
<!-- /frag:MEDULLA-PLACEMENT-R791.1 -->

## Assumptions

- A-1: The placement question reuses the decision record, so it needs no second store. Status: resolved-by-fact `crates/medulla-handler-decide-ladder/src/decide/stat_placement.rs:234`. Decision: the answer rides in the one family answer.
- A-2: Host capabilities and budgets are graph facts that an operator or a feed connector writes. Status: resolved-by-fact `crates/medulla-handler-jobs/src/jobs/host_capabilities.rs:39`. Decision: the engine reads `placement:Host` nodes and keeps no copy.
- A-3: The readiness clauses state what the code does today, and some row text states more. Status: decided D-1. Decision: the row keeps the specified behaviour as open work.
- A-4: A refusal code the code returns governs over a planned code in the row text. Status: decided D-2. Decision: the clauses name the returned code.
- A-5: Most rows state no latency or memory budget. Status: decided D-3. Decision: the hot-path rows carry the measured budgets.

## Gap sweep

- crud: MEDULLA-PLACEMENT-R751.754
- consumers: MEDULLA-PLACEMENT-R001.11
- config: MEDULLA-PLACEMENT-R002.2
- docs: MEDULLA-PLACEMENT-R786.8
- observability: MEDULLA-PLACEMENT-R751.758
- security-privacy: MEDULLA-PLACEMENT-R790.1
- performance: MEDULLA-PLACEMENT-R700.2
- deploy: MEDULLA-PLACEMENT-R781.4
- non-goals: n/a: the spec places work and decides admission, and the arbora caller owns deployment actuation

## Contradictions

- same-repo: C-1, C-2, C-3, C-4, C-5, C-6, C-7, C-8, C-9, C-10, C-11, C-12, C-13, C-14
- cross-repo-index: C-15
- constitution: C-16
- ecosystem-boundaries: none found; medulla owns the placement decision, admission and job records, and arbora owns deployment actuation (ARBORA-DEPLOY-R017)
- C-1: Rows MEDULLA-PLACEMENT-R001.3 and MEDULLA-PLACEMENT-R001.4 name a `Standalone` target. `PlacementTarget` has four members and no `Standalone` (`crates/medulla-decision-types/src/decision/statistical/placement.rs:25`). Resolution: decided D-1.
- C-2: Row MEDULLA-PLACEMENT-R700.2 said an uncovered capability abstains `Infeasible`. The code abstains `UncoveredCapability`, as MEDULLA-PLACEMENT-R700.4 states. Resolution: resolved `crates/medulla-decision-policy/src/solve/placement.rs:98`; the row text now names `UncoveredCapability`.
- C-3: Row MEDULLA-PLACEMENT-R002.14 said a value above 32 is clamped and read from an environment variable. The code refuses it and seeds it from a knob. Resolution: resolved `crates/medulla-server-request-context/src/knob_config.rs`; the row text and its bound test now follow the code.
- C-4: Row MEDULLA-PLACEMENT-R700.5 says Decide writes the plan to the decision log. Decide commits nothing (`crates/medulla-handler-decide/src/decide/statistical.rs:10`). Resolution: decided D-1.
- C-5: Rows MEDULLA-PLACEMENT-R750.752 and MEDULLA-PLACEMENT-R750.753 put the pacer at the top of `claim_next`. The pacer runs after the queue scan selects a job (`crates/medulla-jobs/src/store.rs:926`). Resolution: decided D-1.
- C-6: Row MEDULLA-PLACEMENT-R751.758 lists a `refused` tick outcome. `TickOutcome` holds only `Fired` and `Skipped` (`crates/medulla-jobs/src/schedule_run.rs:177`). Resolution: decided D-1.
- C-7: Rows MEDULLA-PLACEMENT-R780.1 to MEDULLA-PLACEMENT-R780.3 say `apply` checks the guards and no procedural check remains. Callers pass an always-true guard, and the finish path still sets `tombstone`. Resolution: decided D-1.
- C-8: Row MEDULLA-PLACEMENT-R781.3 deletes `tombstone`, but `ResourceReservationSummary` still holds it (`crates/medulla-result-types/src/epistemic_operations/resource_status.rs:170`). Resolution: decided D-1.
- C-9: Row MEDULLA-PLACEMENT-R781.4 says no upgrade runs at store open. By default the engine runs the declared offline upgrades when it opens the data directory. Resolution: decided D-4.
- C-10: Row MEDULLA-PLACEMENT-R782.3 refuses an illegal control lease edge with `TRANSITION_REFUSED`. The code answers a `Conflict` outcome (`crates/medulla-work-store/src/redb_store/work_item/control_lease.rs:125`). Resolution: decided D-2.
- C-11: Row MEDULLA-PLACEMENT-R783.8 deletes `stage_step_is_permitted`. It remains and reads the machine edge table. Row MEDULLA-PLACEMENT-R783.10 names other event names than the drain machine. Resolution: decided D-1.
- C-12: Row MEDULLA-PLACEMENT-R790.1 refuses a missing originator with `INVALID_ARGUMENT` at enqueue. The code drops that error, and the runner later fails the job with `JOB_AUTHORITY_REVOKED` (`crates/medulla-handler-jobs/src/jobs/submit.rs:86`). Resolution: decided D-2.
- C-13: Rows MEDULLA-PLACEMENT-R790.2 and MEDULLA-PLACEMENT-R790.3 move every background actor onto the job runner. Periodic sweeps still run inline (`src/main.rs:939`), and only the schedule tick narrows scopes. Resolution: decided D-1.
- C-14: Rows MEDULLA-PLACEMENT-R004.2 and MEDULLA-PLACEMENT-R611.7 name production callers. `route_heavy_job` and `TenantPool.open_routed` have only test callers. Many rows also cited stale line numbers. Resolution: decided D-1; the line numbers now cite the current definitions.
- C-15: Row MEDULLA-PLACEMENT-R785 cited `CONTRACT-R062.5` without its repository prefix. Resolution: resolved; the row now names `MEDULLA-CONTRACT-R062.5`, which the cross-repo row index holds.
- C-16: Constitution article R-III asks every row for a latency budget, a memory budget and a benchmark. Most rows state none. Resolution: decided D-3.

## Decisions

- D-1: The row text keeps the specified behaviour, and its bound test proves it. The readiness clauses state what the code does today. The gap stays open work of that row.
- D-2: The code's refusal codes govern. The readiness clauses name the codes the code returns, and the row keeps its planned codes as specified.
- D-3: Budgets live on the hot-path rows that state them, for example MEDULLA-PLACEMENT-R611.6 and MEDULLA-PLACEMENT-R700.6. The other rows are bounded pure functions or record checks that those rows measure.
- D-4: The offline upgrade is the one conversion path. The engine may run it at open by default, and the row keeps its rule that no compatibility reader exists.
- D-5: Spec prose names no third-party library or store engine. The failure-mode matrix says field default, store transaction and wire form instead.

## Alternatives

- A second placement store for host facts. Rejected: the graph already holds `placement:Host` nodes, and a copy would need a sync.
- A heuristic solver for large placement plans. Rejected: the exact decomposition keeps the plan optimal and abstains above the variable limit.
- Rewriting row text to match every code gap. Rejected: the rows state the specified behaviour, and the gaps stay visible as open work.

## Competitive techniques and target derivation (R792, R793)

- Highest random weight placement: every node scores each graph with a hash and a weight, and the graph goes to the top score. Adding a node moves only the graphs for which the new node scores highest, a fraction of 1/(n+1) in expectation, which is 0.111 for 8 to 9 nodes; the 0.125 target allows 12 percent statistical slack at 10^6 graphs.
- Balance: with 10^6 graphs over 8 nodes the standard deviation of a node's share is below 0.3 percent, so a 1.05 max-to-min ratio holds with a wide margin.
- Lookup cost: one hash and at most 64 score computations per lookup is about 1 microsecond; the 2 microsecond target covers the cache miss path.
- Online move: a specialist system copies a snapshot, replays the delta and flips ownership under an epoch; the pause is the final delta replay. A 100,000-node graph has a final delta of a few thousand batches, which fits the 500 ms target. A cold graph has no local rows, so the move is a pointer change.

- MEDULLA-PLACEMENT-R792: Stable placement of graphs on nodes by highest random weight. Closed by: MEDULLA-PLACEMENT-R792
- MEDULLA-PLACEMENT-R793: Cross-node move of a graph. Closed by: MEDULLA-PLACEMENT-R793

## Review

- Author: spec-readiness author agent PWP
- Reviewer: spec-readiness reviewer agent PWP-R
- R-1: R002.14 said a value above 32 is refused with `SCHEDULER_CONFIG_INVALID`. The knob resolver refuses it first with `KNOB_OUT_OF_RANGE` (`crates/medulla-server-request-context/src/knob_config.rs`). Only a stored policy reaches `AnalyticsWorkersOutOfRange`. Closed by: MEDULLA-PLACEMENT-R002.14
- R-2: R002.14 labelled its in-file unit test L2, and its served test entry stated the range [1, 32]. The code bound is [0, 32]. Closed by: MEDULLA-PLACEMENT-R002.14
- R-3: The R002.14 authz cell said the pool has no served entry point. The pool starts inside a served job call (`crates/medulla-handler-jobs/src/jobs/submit.rs:297`). Closed by: MEDULLA-PLACEMENT-R002.14
- R-4: R751.756 listed `TRANSITION_REFUSED` for served pause and resume. `set_state` answers a repeat without a transition, and both other pairs are legal edges. Closed by: MEDULLA-PLACEMENT-R751.756
- R-5: R785.1 listed `TRANSITION_REFUSED` on the `set_state` path, which cannot reach an illegal pair. Closed by: MEDULLA-PLACEMENT-R785.1
- R-6: Rollup R750 required children up to `.760`, but only `.750` to `.753` exist. Closed by: MEDULLA-PLACEMENT-R750
- R-7: Rollup R751 listed children `.750` to `.753` and closed at `.759`, but its children run to `.764`. Closed by: MEDULLA-PLACEMENT-R751
- R-8: Rollup R780 listed two children, but `.3` exists. Closed by: MEDULLA-PLACEMENT-R780
- R-9: Rollup R781 listed two children, but `.3` to `.6` exist. Closed by: MEDULLA-PLACEMENT-R781
- R-10: Rollup R783 listed three children, but `.4` to `.11` exist. Closed by: MEDULLA-PLACEMENT-R783
- R-11: R004.3 held two `Depends:` clauses, and its Outcome used a modal. One clause now lists all three rows. Closed by: MEDULLA-PLACEMENT-R004.3
- R-12: R001.4 cited `placement.rs:47` to `:80` and skipped `question_of` in its caller chain. The bodies sit at lines 58 to 90. Closed by: MEDULLA-PLACEMENT-R001.4
- R-13: R001.3 cited `PlacementTarget` at line 14. The enum sits at line 25. Closed by: MEDULLA-PLACEMENT-R001.3
- R-14: C-14 claimed current line citations, but several rows still cited `store.rs:742` for `claim_next`. It sits at line 853. Closed by: MEDULLA-PLACEMENT-R750.753
- R-15: R750.751 cited `set_foreground_active` and `try_claim` at stale lines. They sit at lines 117 and 129. Closed by: MEDULLA-PLACEMENT-R750.751
- R-16: R750.750 and R750.752 cited `ClaimPacer`, `PriorityClass::parse` and `AdmissionError` at stale lines. Closed by: MEDULLA-PLACEMENT-R750.752
- R-17: R784.1 cited `CircuitState`, `tick` and `observe` at stale lines. They sit at lines 236, 276 and 286. Closed by: MEDULLA-PLACEMENT-R784.1
- R-18: R785.1 cited the `JobStore` writers at stale lines. They sit at lines 853, 1079 and 1111. Closed by: MEDULLA-PLACEMENT-R785.1
- R-19: C-15 named R784 for the prefix fix, but the fixed citation sits in R785. Closed by: MEDULLA-PLACEMENT-R785
- R-20: The new matrix text and the R004.1 Outcome named third-party libraries. Closed by: decided D-5
- R-21: The dependency audit compared every row with the base revision, relative IDs and ranges included. No dependency was lost, and no cycle exists. R784 dropped a stray line that named its own children. Closed by: MEDULLA-PLACEMENT-R784
- R-22: Every code that R001.4 refuses is returned by `check` (`placement.rs:91` to `:109`). The `Standalone` text stays under C-1. Closed by: MEDULLA-PLACEMENT-R001.4
- R-23: Sampled claims C-3, C-5, C-6, C-9, C-10, C-12, C-13 and D-1 to D-4 hold against the code. Closed by: MEDULLA-PLACEMENT-R751.758
