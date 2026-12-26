# MEDULLA-BRANCH-MERGE — Implementation plan

Governing spec: [spec.md](spec.md). Rows: [requirements.md](requirements.md).

## Summary

Branch state has two homes, both existing surfaces: a registry row in the owner-store lineage, and an append-only commit chain with parent pointers. A branch head is an engine version; `main` and every branch are named heads over one commit DAG, so creating a branch copies no rows. The merge pass computes over `(base_head, source_head, target_head)`, classifies each entity as unchanged, adopted or conflicted, validates adoptions through the existing authorities, resolves epistemic conflicts through the decision engine, and publishes one atomic change through the existing cross-modal transaction and raft path.

```text
caller (arbora)
  -> Method::CreateBranch / BranchMerge / BranchDiff / BranchReadAt   crates/medulla-protocol-types/src/protocol/method/method_11.rs
  -> dispatch_graph_lifecycle_methods   crates/medulla-server-router/src/dispatch/router/graph_lifecycle.rs
  -> graph_ops::branch                  crates/medulla-handler-graph-branch/src/graph_ops/branch.rs
  -> PersistenceBackend::commit_mutation_batch_crossmodal   crates/medulla-server-api/src/api/persistence.rs
```

No new store, no new consensus layer and no second writer authority.

## Technical Context

- **Language/Version**: Rust 2021 edition on the pinned toolchain; Python 3.14 (floor 3.12) for served tests.
- **Primary Dependencies**: `crates/medulla-types`, `crates/medulla-storage`, `crates/medulla-server-api`, `crates/medulla-server-mutation`, `crates/medulla-raft`, `crates/medulla-handler-graph`, `crates/medulla-compute`. No new third-party dependency.
- **Storage**: one new owner layout (`BranchRegistry`) under the owner-store lineage of `MEDULLA-DURABLE-KERNEL-R003`; commits live in the existing mutation-batch tables.
- **Testing**: served Python tests under `tests/test_branch_*.py` (L4) and one compute test `crates/medulla-compute/tests/line_merge.rs` (L2).
- **Target Platform**: Linux x86_64 and aarch64.
- **Project Type**: Handler, protocol and storage additions to the existing engine crates.
- **Performance Goals**: Creating a branch is one registry write. A fast-forward merge scans no entity. Diff output is bounded by `branch.diff_page_size`.
- **Constraints**: A merge never rebases silently and never claims a rollback. Every refusal precedes any write. Commit-before-ack.
- **Scale/Scope**: 10 rows over 5 user stories, 8 `FR-` labels and 5 `SC-` labels.

## Constitution Check

- **R-I. The engine is native Rust and the only fact store**: pass. Branches and merges run in the engine.
- **R-II. Every wait has a deadline**: pass. Merge publication reuses the commit path deadline.
- **R-III. Every row sets budgets and names a benchmark**: pass. `branch.diff_page_size` bounds the diff; the fast-forward path scans nothing.
- **R-IV. Crates are small, layered and cut over hard**: pass. Rows name post-split crates; the conflict decision crosses to `medulla-handler-decide` through a `ConflictDecider` trait in `medulla-server-api`, so no handler calls a sibling handler.
- **Organization standards**: pass. Rows follow the spec standard and the ecosystem boundaries.

## Project Structure

```text
crates/medulla-mutation-types/src/branch.rs                     new: Branch, BranchRef, BranchCommit, MergeOutcome, ConflictRecord
crates/medulla-mutation-types/src/versioning.rs                 new: KgTransaction, KgCommit, KgDiff
crates/medulla-storage-layout/src/owner/branch_registry.rs    new: BranchRegistry owner layout
crates/medulla-storage/src/owner/lineage.rs            existing: ALL_LAYOUTS gains the layout
crates/medulla-server-api/src/api/conflict_decider.rs  new: ConflictDecider trait
crates/medulla-handler-graph-branch/src/graph_ops/branch.rs         new: handlers and merge_conflicts
crates/medulla-handler-graph/src/graph_ops/branch/           new: merge.rs, conflict.rs, publish.rs, line_merge.rs
crates/medulla-compute-assemble/src/line_merge.rs               new: merge_lines
crates/medulla-protocol-types/src/protocol/method/method_11.rs  existing: four new Method variants
tests/test_branch_*.py                                 new: served tests
```

## Phase 0: Research

One unknown remained after the constraints were fixed; [research.md](research.md) resolves it.

1. How does `BranchReadAt` answer a past version when the engine keeps only current state, and what is the diff built from?

## Phase 1: Design

Design answers:

- **Owner.** Medulla. The branch registry lives in `medulla-storage`, the handlers in `medulla-handler-graph`, the line merge in `medulla-compute`, and the conflict decision in `medulla-handler-decide` behind a trait.
- **Cohesion.** One commit DAG, one entity-identity rule, one merge pass and one closed outcome vocabulary, so create, merge, diff and read-at share the same records.
- **Dependency direction.** Handlers point down to `medulla-server-api` and the type crates; the conflict decision crosses to `medulla-handler-decide` through `ConflictDecider`, so no handler calls a sibling handler.
- **Interface depth.** Four methods (`CreateBranch`, `BranchMerge`, `BranchDiff`, `BranchReadAt`) over one registry; a new merge rule is a new case in the merge pass, not a new method.
- **Special cases.** None per caller. The fast-forward path and the conflict path are two outcomes of the same classification.
- **State.** The registry row and the append-only commit chain hold all state; the merge pass keeps none between calls.
- **Environment.** `branch.diff_page_size` is the one named knob with a default and a unit; no crate in this plan reads an environment variable.

Design decisions:

1. **View semantics, not copy-on-branch.** Branch creation costs one registry row and no graph data.
2. **Entity identity reuses existing authorities.** A node uses `(tenant, type, key)` and an edge uses `(source, target, relation_type)`.
3. **Conflicts are epistemic records, not heuristics.** The engine never guesses. An owner-pinned policy decides, or the conflict stays open and queryable.
4. **Closed outcome vocabulary.** Clients branch on `MergeOutcome`, never on prose.
5. **One commit chain.** A source changeset is the payload of a branch commit; no second chain exists.
6. **One line merge.** `merge_lines` in `medulla-compute` is the only diff3; `merge_file` adapts it.
7. **History is the chain.** Each branch commit carries its record as the payload, so a version reads and diffs by folding the chain (`branch/time_travel.rs`); the engine keeps no second copy of past states.

Data entities are in [data-model.md](data-model.md); the shortest served proof is in [quickstart.md](quickstart.md); the seam has a document in `contracts/`.

## Phase 2: Task approach

`tasks.md` holds one task per leaf row, producer first. The model and registry row precede writes, reads and merge. Tasks that edit `branch.rs` run in series; the line merge (T005) runs in parallel.

## Complexity Tracking

none

## Build contract

- `cargo clippy --workspace --all-targets -- -D warnings` and `cargo fmt --check` pass for every touched crate.
- The architecture, complexity and duplication gates of `.config/pre-commit.yaml` pass with no baseline entry and no suppression.
- The merge pass reuses the existing commit and validation authorities; the no-duplicate-authority check finds no parallel one.
- A public item in a handler crate has a non-test caller in `crates/medulla-server-router`. `MEDULLA-CONTRACT-R055` gates this.
- Spec rows pass `spec-standard`, `plan-conformance` and `spec-decomposition` with zero findings.
- Release proof follows `MEDULLA-CONTRACT`.

## Production caller chain

- `Method::CreateBranch`, `Method::BranchMerge`, `Method::BranchDiff` and `Method::BranchReadAt` arms in `dispatch_graph_lifecycle_methods` (`crates/medulla-server-router/src/dispatch/router/graph_lifecycle.rs:7`, chained at `router.rs:145`) to the handlers in `crates/medulla-handler-graph-branch/src/graph_ops/branch.rs` (`BranchDiff` and `BranchReadAt`: `branch/time_travel.rs`).
- `handle_branch_merge` to `merge_entities` (`branch/merge.rs`), `resolve` (`branch/conflict.rs`) and `publish_merge` (`branch/publish.rs`) to `commit_mutation_batch_crossmodal` (`crates/medulla-server-api/src/api/persistence.rs:314`).
- `Method::BranchWrite` in `dispatch_graph_lifecycle_methods` to `handle_branch_write` (`crates/medulla-server-router-arms/src/dispatch/router/branch_write.rs`), which resolves the target with `resolve_target`, commits the mutation to the branch target graph through `dispatch_graph_op`, then appends the commit with `BranchRegistry::append_commit`.
- Obsolete paths to delete: none; every path above is new.

### 3.3.7 hardening decisions

<!-- frag:MEDULLA-BRANCH-MERGE-R011.1 -->
- Rejected for R011.1: a property test over random changesets as the proof, because a test samples inputs and the row claims the laws for every changeset; the theorem is checked by the prover.
<!-- /frag:MEDULLA-BRANCH-MERGE-R011.1 -->
<!-- frag:MEDULLA-BRANCH-MERGE-R011.2 -->
- Rejected for R011.2: proving only that conflicts are reported, because a detector that reports every pair would satisfy it; the theorem is an equivalence so a false report also fails.
<!-- /frag:MEDULLA-BRANCH-MERGE-R011.2 -->

## Cross-repo seams

- Served branch operations: `MEDULLA-BRANCH-MERGE-R001` provides, `ARBORA-OPS-R006` consumes. Contract: [arbora-branch-operations.md](contracts/arbora-branch-operations.md).

### Amendments

#### 2026-12-14: a change both sides made identically converges instead of conflicting

`MEDULLA-BRANCH-MERGE-R004` compares each entity's base, source and target
  versions and reads every `(changed vs base, changed vs base)` = `(true, true)`
  as a `ConflictRecord`. A trunk re-merge breaks that reading: after a merge
  published a branch write to `main`, the node is absent at the branch's base
  version and present, identically, in both the source fold and the target —
  the same change on both sides, not two changes. `merge_entities` read it as a
  both-sides conflict, so `tests/test_branch_merge_publish.py::test_merge_into_main_writes_the_base_graph`'s re-run merge routed through `merge_conflicts`
  and refused `CONFLICT_SCHEMA_MISSING` (`cause-76e9e42f`) although nothing
  differed. The `(true, true)` case now converges when the source and target
  versions are equal: the identity is unchanged — nothing publishes, no conflict
  record is built, the target keeps its row (a re-merge of an already-published
  write reads this way; the R007 trunk re-run answers `up_to_date` with no
  registry write). Differing both-sides versions stay conflicts, unchanged. The
  R004 row carries the rule.
