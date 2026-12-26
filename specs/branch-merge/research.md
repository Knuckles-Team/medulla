# Research: branch merge

## R006 time travel: how a past version is read

- Question: the engine keeps only the current state of a graph, so how does `BranchReadAt` answer a version in the past, and what is the diff built from?
- Decision: each branch commit carries the record that produced it as its payload. `BranchWrite` stores the canonical named MessagePack of the mutation (the bytes its manifest digest already covers); a source changeset stores the changeset. The state at a version is the fold of the payloads up to the commit whose `engine_version` is asked for. The diff is the changes of the commits between two versions, each listed against the state before it. One chain, one record per commit, no retained engine snapshots and no second history store.
- Alternative refused: pinning a retained engine snapshot per commit. It costs storage per commit and needs a retention policy the engine does not have; the payload is already the durable record.
- Addressing: versions are engine versions on the chain, not commit ids, because the chain commit names no branch and the engine version is what a reader holds from a write receipt. Two commits at one version resolve to the newest. `from_version` `None` is the empty baseline, `to_version` `None` is the head.
- Entities the feed enumerates: nodes, edges and changeset paths. Any other mutation is named by its method (`other`), so no commit is silently empty.
- Page bound: knob `branch.diff_page_size`.

## Grounding

- `CreateBranch` serves in `crates/medulla-handler-graph-branch/src/graph_ops/branch.rs:126` (`handle_create_branch`); the router arm is `crates/medulla-server-router/src/dispatch/router/graph_lifecycle.rs:104` (MEDULLA-BRANCH-MERGE-R001).
- The name rule is `validate_branch_name` at `crates/medulla-mutation-types/src/branch.rs:65` (MEDULLA-BRANCH-MERGE-R002.1).
- `resolve_target` at `crates/medulla-handler-graph-branch/src/graph_ops/branch.rs:397` checks the tenant, then the registry row (MEDULLA-BRANCH-MERGE-R002).
- `BranchWrite` serves in `crates/medulla-server-router-arms/src/dispatch/router/branch_write.rs:92` (MEDULLA-BRANCH-MERGE-R002).
- The branch idempotency key is `branch_batch_id` at `crates/medulla-server-batch-compile/src/batch_compile/digest.rs:86` (MEDULLA-DURABLE-KERNEL-R019).
- `merge_base` and `classify` live at `crates/medulla-mutation-types/src/branch.rs:419` and `crates/medulla-mutation-types/src/branch.rs:466` (MEDULLA-BRANCH-MERGE-R003).
- `classify_merge` at `crates/medulla-handler-graph-branch/src/graph_ops/branch.rs:227` refuses `BRANCH_NO_COMMON_ANCESTOR` and `MERGE_TARGET_STALE`.
- `plan_branch_merge` at `crates/medulla-handler-graph-branch/src/graph_ops/branch.rs:292` routes a `main` target to `plan_trunk_merge`.
- `merge_entities` at `crates/medulla-handler-graph-branch/src/graph_ops/branch/merge.rs:159` returns the `MergePlan` (MEDULLA-BRANCH-MERGE-R004).
- `candidate_from` and `merge_conflicts` live at `crates/medulla-handler-graph-branch/src/graph_ops/branch/conflict.rs:84` and `crates/medulla-handler-graph-branch/src/graph_ops/branch/conflict.rs:210` (MEDULLA-BRANCH-MERGE-R005).
- The conflict seam is `crates/medulla-server-api/src/api/conflict_decider.rs:63`; `CONFLICT_DECIDER_MISSING` is at `crates/medulla-server-api/src/api/conflict_decider.rs:22` (MEDULLA-DECISION-ENGINE-R828).
- The schema pin is `conflict_schema_pin` at `crates/medulla-handler-decide/src/decide/stat_decide.rs:156`; it refuses `CONFLICT_SCHEMA_MISSING` today.
- `handle_branch_read_at` and `handle_branch_diff` live at `crates/medulla-handler-graph-branch/src/graph_ops/branch/time_travel.rs:748` and `crates/medulla-handler-graph-branch/src/graph_ops/branch/time_travel.rs:777` (MEDULLA-BRANCH-MERGE-R006).
- Knob `branch.diff_page_size` is declared at `crates/medulla-server-request-context/src/knob_config.rs` with default 1000 and bounds 1 to 10000. (row MEDULLA-BRANCH-MERGE-R001)
- `publish_merge` at `crates/medulla-handler-graph-branch/src/graph_ops/branch/publish.rs:496` plans and writes nothing (MEDULLA-BRANCH-MERGE-R007).
- `MergeApplyPlan::commit` at `crates/medulla-handler-graph-branch/src/graph_ops/branch/publish.rs:354` checks the head, applies the batch, then the registry step.
- `plan_trunk_merge` at `crates/medulla-handler-graph-branch/src/graph_ops/branch/publish.rs:780` plans a `main` merge with no registry step.
- The merge router arm is `crates/medulla-server-router-arms/src/dispatch/router/branch_merge.rs:27`.
- The registry transaction is `BranchRegistry::publish_merge` at `crates/medulla-persistence-auxiliary-stores/src/branch_registry_store.rs` (MEDULLA-DURABLE-KERNEL-R009).
- The branch codes are registered at `crates/medulla-method-contract/src/contract/server_error_code.rs` through `crates/medulla-method-contract/src/contract/server_error_code.rs`. (row MEDULLA-BRANCH-MERGE-R001)
- `merge_lines` lives at `crates/medulla-compute-assemble/src/line_merge.rs:111`; its test is at `crates/medulla-compute-assemble/src/line_merge.rs:203` (MEDULLA-BRANCH-MERGE-R008).
- The landing check is `check` at `crates/medulla-handler-graph-branch/src/graph_ops/branch/landing_policy.rs:61` (MEDULLA-BRANCH-MERGE-R009, MEDULLA-SCM-R008).
- `merge_file` lives at `crates/medulla-handler-graph-branch/src/graph_ops/branch/line_merge.rs:21` (MEDULLA-BRANCH-MERGE-R010, MEDULLA-SCM-R003).
- The arbora seam consumes the served methods (ARBORA-OPS-R006, `contracts/arbora-branch-operations.md:3`).
- Upstream rows: MEDULLA-DURABLE-KERNEL-R003, MEDULLA-DURABLE-KERNEL-R023, MEDULLA-DURABLE-KERNEL-R029, MEDULLA-DECISION-ENGINE-R102.1, MEDULLA-SCM-R001, MEDULLA-SCM-R002, MEDULLA-REPO-INGEST-R009.1.
<!-- frag:MEDULLA-BRANCH-MERGE-R011.1 -->
- Merge code: `crates/medulla-handler-graph-branch/src/graph_ops/branch/merge.rs` (`merge_entities`, MEDULLA-BRANCH-MERGE-R004); branch types: `crates/medulla-mutation-types/src/branch.rs`.
- Dependencies: MEDULLA-FORMAL-VERIFICATION-R001.1, MEDULLA-FORMAL-VERIFICATION-R001.2. Related: MEDULLA-FORMAL-VERIFICATION-R001.12 consumes this theorem.
<!-- /frag:MEDULLA-BRANCH-MERGE-R011.1 -->
<!-- frag:MEDULLA-BRANCH-MERGE-R011.2 -->
- Conflict relation: entity identity and three-way rule of MEDULLA-BRANCH-MERGE-R004 in `crates/medulla-handler-graph-branch/src/graph_ops/branch/merge.rs`.
- Dependencies: MEDULLA-FORMAL-VERIFICATION-R001.1, MEDULLA-FORMAL-VERIFICATION-R001.2.
<!-- /frag:MEDULLA-BRANCH-MERGE-R011.2 -->

## Assumptions

- A-1: A branch copies no graph data at creation. Status: resolved-by-fact `crates/medulla-handler-graph-branch/src/graph_ops/branch.rs:126`. Decision: `handle_create_branch` writes one registry row only.
- A-2: A merge into `main` never checks whether `main` moved. Status: resolved-by-fact `crates/medulla-handler-graph-branch/src/graph_ops/branch/publish.rs:780`. Decision: the trunk plan has no registry step, so `commit` skips the head check.
- A-3: The merge publication writes the graph batch first and the registry transaction second. Status: resolved-by-fact `crates/medulla-handler-graph-branch/src/graph_ops/branch/publish.rs:354`. Decision: a rerun under the replay key finishes the head move.
- A-4: The unreplayable payload refusal uses one registered code. Status: decided D-1. Decision: the code is `BRANCH_PAYLOAD_UNREPLAYABLE`.
- A-5: The diff page bound is a served knob. Status: resolved-by-fact `crates/medulla-server-request-context/src/knob_config.rs:380`. Decision: `branch.diff_page_size` defaults to 1000.
- A-6: The conflict outcome codes are open-conflict codes, not merge refusals. Status: resolved-by-fact `crates/medulla-handler-graph-branch/src/graph_ops/branch/conflict.rs:210`. Decision: only a seam failure refuses the merge.

## Gap sweep

- crud: MEDULLA-BRANCH-MERGE-R001, MEDULLA-BRANCH-MERGE-R002, MEDULLA-BRANCH-MERGE-R006, MEDULLA-BRANCH-MERGE-R007 (create, write, read, merge; branch delete has no served method in this spec)
- consumers: MEDULLA-BRANCH-MERGE-R001 (the arbora seam in `contracts/arbora-branch-operations.md`)
- config: MEDULLA-BRANCH-MERGE-R006 (knob `branch.diff_page_size`)
- docs: n/a: the served methods are documented by the seam contract and the row text
- observability: n/a: the branch methods emit no own trace event or metric; the dispatch chokepoint traces each request
- security-privacy: MEDULLA-BRANCH-MERGE-R001, MEDULLA-BRANCH-MERGE-R006, MEDULLA-BRANCH-MERGE-R009 (tenant checks and the visible-node read)
- performance: MEDULLA-BRANCH-MERGE-R006 (the page bound; see C-3 for the missing latency budgets)
- deploy: n/a: the registry owner file ships with the engine and needs no separate deploy step
- non-goals: MEDULLA-BRANCH-MERGE-R004 (two parallel relations on one node pair are out of scope)

## Contradictions

- same-repo: C-1, C-2, C-4 and C-5 below.
- cross-repo-index: C-6 below; ARBORA-OPS-R006 exists in the index and matches the seam.
- constitution: C-3 and C-7 below.
- ecosystem-boundaries: C-3 below; the medulla row also asks for latency and memory budgets. Branch storage and decisions stay in medulla, as the table requires.
- C-1: MEDULLA-BRANCH-MERGE-R007 names `MERGE_PAYLOAD_UNREPLAYABLE`, but the code registers `BRANCH_PAYLOAD_UNREPLAYABLE` (`crates/medulla-method-contract/src/contract/server_error_code.rs`). Resolution: decided D-1; the R007 row and T008c now name the registered code.
- C-2: The R007 test text said a moved `main` refuses `MERGE_TARGET_STALE`. The row body and `plan_trunk_merge` say a `main` merge never refuses for that. Resolution: resolved `crates/medulla-handler-graph-branch/src/graph_ops/branch/publish.rs:780`; `test-spec.md` now follows the row body.
- C-3: No row states a latency budget, a memory budget or a benchmark. `plan.md:35` marks R-III as pass. Resolution: decided D-2.
- C-4: Rows R002 and R007 cite router files under `crates/medulla-server-router`. The files live in `crates/medulla-server-router-arms`. Resolution: resolved `crates/medulla-server-router-arms/src/dispatch/router/branch_merge.rs:27`; both rows and `test-spec.md` now name the arms path.
- C-5: R008 binds `crates/medulla-compute/tests/line_merge.rs`, but the test lives in the assemble crate. Resolution: resolved `crates/medulla-compute-assemble/src/line_merge.rs:203`; `test-spec.md` now names it.
- C-6: The seam contract listed no `BRANCH_WRITE_INVALID` and no `BRANCH_PAYLOAD_UNREPLAYABLE`. Resolution: resolved `crates/medulla-method-contract/src/contract/server_error_code.rs`; the contract now lists both.
- C-7: `publish.rs` holds 1108 lines and `time_travel.rs` holds 1033 lines, over the 900-line limit of R-IV. Resolution: decided D-3.

## Decisions

- D-1: Keep the registered code `BRANCH_PAYLOAD_UNREPLAYABLE`. A rename of a served code is a wire change. The R007 row text should follow the code.
- D-2: The page bound `branch.diff_page_size` is the one budget these rows state. This spec invents no latency budget. The spec owner adds budget rows with a benchmark.
- D-3: The next change to `publish.rs` or `time_travel.rs` splits the file first. The open R007 tasks touch `publish.rs`.
- D-4: `CONFLICT_DECIDER_MISSING` and `CONFLICT_SCHEMA_MISSING` are seam refusal texts, not `ServerErrorCode` entries. R005 and R007 keep both names as the refusal the caller reads. Task T0082 registers both in `closed_error_codes!` and the `BranchMerge` routing entry.

## Alternatives

- Retained engine snapshots per commit for time travel. Rejected: storage cost per commit and a retention policy the engine does not have.
- A branch that copies the graph at creation. Rejected: the commit chain and the target graph already isolate branch writes.
- Last-write-wins for both-sided changes. Rejected: the decision family of MEDULLA-DECISION-ENGINE-R828 resolves conflicts from evidence.
- One registry transaction that also holds the graph batch. Rejected: the graph batch must pass the one mutation compile path, and the replay key makes two commits safe.
- A second line-diff in the graph handler. Rejected: `merge_file` adapts `merge_lines`, so one diff exists.

## Review

- Author: spec-readiness author agent A
- Reviewer: spec-readiness reviewer agent R1
- R-1: The R007 row body and task T0083 (was T008c) named `MERGE_PAYLOAD_UNREPLAYABLE`; the code registers `BRANCH_PAYLOAD_UNREPLAYABLE` at `server_error_code.rs:87`. Closed by: MEDULLA-BRANCH-MERGE-R007
- R-2: The R007 Verification said a moved `main` refuses `MERGE_TARGET_STALE`. `plan_trunk_merge` has no registry step, so `commit` skips the head check. Closed by: MEDULLA-BRANCH-MERGE-R007
- R-3: The R008 Verification bound a planned path in the compute crate. The test exists at `crates/medulla-compute-assemble/src/line_merge.rs:203`. Closed by: MEDULLA-BRANCH-MERGE-R008
- R-4: R002.1 listed its rollup parent R002 in `Depends:`. The typed slice needs the branch model and name rule of R001. Closed by: MEDULLA-BRANCH-MERGE-R002.1
- R-5: `tasks.md` held two T008 lines with different states. One line remains; its follow-ups T008a, T008b and T008c, which the task grammar refuses, are now T0081, T0082 and T0083. Closed by: MEDULLA-BRANCH-MERGE-R007
- R-6: R005 and R007 refuse `CONFLICT_DECIDER_MISSING`, but the code emits it as an `UNAVAILABLE` text, not a registered code. `CONFLICT_SCHEMA_MISSING` is also unregistered. Closed by: decided D-4
- R-7: Sampled R001, R003, R006 and R009 for code truth. Their refusal codes, the knob `branch.diff_page_size` and the cited handlers match the code. Closed by: MEDULLA-BRANCH-MERGE-R006
