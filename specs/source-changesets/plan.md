# MEDULLA-SCM — Implementation plan

Governing spec: [spec.md](spec.md). Rows: [requirements.md](requirements.md).

## Summary

The engine holds a repository's source as a log of changesets over a content-addressed blob store. This plan adds the changeset record and its accept path, trees by query, derived history indexes, path grants, gate verdict records, bisect, git import and export, run provenance and graph-native symbol edits. It reuses the blob store, the branch commit chain, the version-checked write path and the typed verdict record; it adds no store and no second writer authority.

## Technical Context

- **Language/Version**: Rust 2021 edition on the pinned toolchain; Python 3.14 (floor 3.12) for served tests.
- **Primary Dependencies**: `medulla-server-blob`, `medulla-transaction`, `medulla-compute`, `medulla-enrich`, `medulla-types`, `medulla-server-auth`, `medulla-handler-ingest`.
- **Storage**: Blob store for file bytes; changeset, checkpoint, index and verdict records in the engine store.
- **Testing**: Rust unit tests per crate, a seeded simulation under `tests/simulation/`, served Python tests under `tests/`, a nightly bench.
- **Target Platform**: Linux x86_64 and aarch64 hosts.
- **Project Type**: Library crates and a server handler crate.
- **Performance Goals**: A subtree read costs O(subtree); a changeset costs O(change); `SubmitSymbolEdit` p99 at most 30 ms (`MEDULLA-SCM-R013.7`).
- **Constraints**: Commit before ack; every refusal leaves the chain unchanged; cross-tenant reads use the request-boundary refusal.
- **Scale/Scope**: 22 leaf rows over 5 user stories.

## Constitution Check

- **R-I. The engine is native Rust and the only fact store**: pass. Source lives in the engine blob store and chain.
- **R-II. Every wait has a deadline**: pass. Accept is a bounded version-checked write.
- **R-III. Every row sets budgets and names a benchmark**: pass. Limits are knobs of `SchedulerConfig`; `MEDULLA-SCM-R013.7` holds the bench.
- **R-IV. Crates are small, layered and cut over hard**: pass. Pure logic sits in `medulla-compute`; the handlers sit in `medulla-handler-ingest` and call only lower crates.
- **Organization standards**: pass. Rows follow the spec standard and ecosystem boundaries.

## Project Structure

```text
crates/medulla-source-types/src/source_changeset.rs          existing: Changeset, Trailers, ChangedPath
crates/medulla-source-types/src/source_symbol_edit.rs        existing: SymbolEdit
crates/medulla-types/src/source_path_grant.rs         new: PathGrant
crates/medulla-work-types/src/scheduler_config.rs          existing: knobs added
crates/medulla-compute-assemble/src/source_symbol_edit.rs      existing: projection
crates/medulla-compute-assemble/src/source_tree.rs             new: tree_at
crates/medulla-compute-assemble/src/source_history.rs          new: history indexes
crates/medulla-compute-assemble/src/source_bisect.rs           new: next_step
crates/medulla-compute-assemble/src/source_git_objects.rs      new: git object build and parse
crates/medulla-enrich/src/symbol_edit_verify.rs       new: verify_roundtrip
crates/medulla-server-auth/src/access/path_grant.rs   new: check
crates/medulla-handler-ingest-changeset/src/source_changeset.rs       new: accept, import, export
crates/medulla-handler-ingest-changeset/src/source_tree.rs            new: read_tree
crates/medulla-handler-ingest-changeset/src/source_history.rs         new: history handlers
crates/medulla-handler-ingest-repository/src/gate_verdict.rs           new: record
crates/medulla-handler-ingest-repository/src/source_bisect.rs          new: bisect handler
crates/medulla-handler-ingest-changeset/src/source_symbol_edit.rs     new: handle_submit_symbol_edit
crates/medulla-handler-ingest-repository/src/repository_index.rs       existing: reindex_changeset added
tests/simulation/source_changesets.rs                 new: seeded simulation
benches/source_symbol_edit.rs                         new: nightly bench
```

## Phase 0: Research

See [research.md](research.md) for the gate engine, embedding freshness and release decisions of R006.1, R006.2, R015 and R016.

## Phase 1: Design

Design answers:

- **Owner.** Medulla. Source lives in the engine blob store and the changeset chain; pure logic sits in `medulla-compute` and the handlers in `medulla-handler-ingest`.
- **Cohesion.** One chain and one blob store; trees, history indexes, gate verdicts, bisect and provenance all derive from changeset ids.
- **Dependency direction.** Handlers in `medulla-handler-ingest` point down to `medulla-compute`, `medulla-server-blob`, `medulla-server-auth` and the type crates; `medulla-compute` depends on no handler.
- **Interface depth.** Few entry points: accept, read tree, history, record verdict, bisect, submit symbol edit. Each new derived index adds a pass over the chain, not a store.
- **Special cases.** None per caller. A refusal leaves the chain unchanged and cross-tenant reads use the one request-boundary refusal.
- **State.** The blob store and the chain hold all state; trees replay from a snapshot checkpoint and the derived indexes update incrementally, with no second copy of file bytes.
- **Environment.** Limits are knobs of `SchedulerConfig` with defaults and units; no crate in this plan reads an environment variable.

### Architecture

A repository's source has exactly two homes in the engine. Both are existing surfaces.

1. **Blob store** — the existing content-addressed chunk store (`crates/medulla-server-blob/src/blob/store.rs`). Each
   file version stores once, keyed by its sha256 digest. The bounded streaming facade
   (`crates/medulla-server-blob/src/blob/stream.rs`) moves the bytes without buffering the whole file.
2. **Changeset chain** — the append-only branch chain of MEDULLA-BRANCH-MERGE. Each changeset names
   its target branch, its parents, and the paths it changed against the first parent. The chain
   is the source of truth for the repository files.

Everything else derives from the chain. Trees answer by replaying changesets from a snapshot
checkpoint. History indexes update incrementally. The code graph re-indexes the structurally
changed files. Gate verdicts and bisect decisions record against changeset ids.

### Reuse (inventory before new components)

| Need | Existing owner |
|---|---|
| Content-addressed store, dedup, refcount GC, S3 backend | blob CAS (`crates/medulla-server-blob/src/blob/store.rs`) |
| Bounded streaming of a blob to and from the CAS | streaming facade (`crates/medulla-server-blob/src/blob/stream.rs`) |
| Sealed create-only record guard | sealed record classes (MEDULLA-DURABLE-KERNEL-R057) |
| Append-only branch chain, commit-before-ack | branch commit path (MEDULLA-BRANCH-MERGE-R002) |
| File and line granularity three-way merge | merge pass (MEDULLA-BRANCH-MERGE-R004) |
| Version-checked concurrent writes, typed conflict | write conflict path (MEDULLA-DURABLE-KERNEL-R084) |
| Incremental derived series with lineage | derived series (MEDULLA-REPO-INGEST-R004) |
| Commit and change-coupling graph | history enrichment (MEDULLA-REPO-INGEST-R601) |
| Structural fingerprints, symbols, tests, Leiden communities | enrichment and community detection (MEDULLA-REPO-INGEST-R600/R603/R011) |
| Incremental indexing boundary with base-match refusal | incremental indexing (MEDULLA-REPO-INGEST-R006.4) |
| Universal read-RLS gate | read-RLS gate (MEDULLA-DURABLE-KERNEL-R029) |
| Typed verdict model | step verdict (MEDULLA-DURABLE-KERNEL-R089.1) |
| Replayable decision records | decision replay (MEDULLA-DECISION-ENGINE-R007) |
| Off-lock snapshot reads | snapshot path (MEDULLA-DURABLE-KERNEL-R023) |

No new store. No new consensus layer. No second writer authority.

### Interfaces

Wire surface at the request boundary; each method variant goes into `crates/medulla-protocol-types/src/protocol/method/method_10.rs` beside `SourceIngestStatus`, and each route into `crates/medulla-server-graph/src/dispatch/graph_pipeline/native_routes.rs`.

- `SubmitChangeset { repo, branch, base_head, message, paths, trailers, run_trace_id }` returns an accept, a rebase receipt, or the typed conflict (R002, R003).
- `ReadTree { repo, rev, prefix, depth }` returns `{path, blob_digest, mode}` entries (R004).
- `ReadPathHistory { repo, path, rev, limit }` and `ReadBlame { repo, rev, path }` return the history and line-origin answers (R005).
- `RecordGateVerdict { changeset, gate_id, input_digest, verdict, evidence_digest, duration_ms }` returns the sealed verdict record (R008).
- `BisectStep { repo, branch, bad, good }` returns the next midpoint or the culprit (R009).
- `ImportGitHistory { request }` reads a git packfile (version 2) into the changeset chain (R010); `GitExportPack { repo, wants, haves }` is the one export and returns a packfile built by R010's `export_pack` (R014). The chain is the first-parent line: a merge commit imports as one changeset with its full parent list and a stored side pack, and history and blame follow first parents.
- `SubmitSymbolEdit { request }` projects a symbol edit to one changeset (R013).

### Decisions

- **Changesets are the source of truth, not git objects.** The engine stores file bytes by
  digest and file changes as chain records. Git objects appear at the export boundary only.
- **One chain per repository branch.** The changeset chain is the branch commit chain of
  MEDULLA-BRANCH-MERGE. No parallel log.
- **Tree reads replay from checkpoints.** Full history replay stays available. The checkpoint
  bounds the normal cost.
- **Conflicts are typed, never silent.** Disjoint paths land in parallel. Overlapping paths
  rebase on the server or refuse with `SOURCE_CONFLICT{paths}`.
- **Provenance is mandatory for agent principals.** An agent changeset names its run trace. A
  human changeset may omit it.
- **Indexes and grants live with the chain.** History index rows and path grants are rows of the
  branch registry table. They are read and written in the chain's own transactions.

### Graph-native edits (R013) and structured trailers (R002.1)

An agent edits a code symbol, not a file. The engine owns the projection from symbol to bytes.

```text
agent -> arbora source.edit_symbol (ARBORA-OPS-R848.4)
      -> Medulla SubmitSymbolEdit
         1. resolve symbol_id at base_rev -> (path, blob_digest, byte span)   code graph, MEDULLA-REPO-INGEST-R600
         2. check anchor_span_digest == digest(span bytes)                     else EDIT_BASE_STALE
         3. splice ops per file, descending span order                         bytes outside spans unchanged
         4. parse_file (crates/medulla-compute/src/parser/tree_sitter.rs:249) re-parse each changed file
         5. compare symbols: edited resolves, untouched keep structure hash    else EDIT_ROUNDTRIP_MISMATCH
         6. write blobs (R001), build one changeset (R002), accept (R003)
         7. re-index (R006), derive lifecycle edges (MEDULLA-SDLC-R001)
      <- accept, server rebase, or typed refusal
```

The file projection is the authority for bytes. The code graph is the authority for structure.
The re-parse ties both: a changeset lands only when the new bytes parse back to the declared
symbol change. A plain file changeset through `SubmitChangeset` stays available for files with
no parser.

Trailers become typed fields on the changeset. The git bridge of R010 maps them to and from the
commit message trailers. MEDULLA-SDLC reads the typed fields, never the message text.

### Amendments

#### 2026-12-14: the accept walk reads a commit that carries no changeset as no changeset

- `MEDULLA-BRANCH-MERGE-R002`'s one commit chain carries three payloads: a
  branch write's mutation (`Method`), a merge publication (`MergePublication`)
  and a source changeset (`Changeset`). The served chain view decoded every
  commit payload as a `Changeset`, so the first `SubmitChangeset` after a
  `BranchWrite` refused with the serde text `unknown field 'method'` — an
  unclassified engine refusal (`cause-88b531dc`) — and nothing landed
  (`tests/test_branch_landing_gate.py`, `tests/test_branch_merge_publish.py::
  test_fast_forward_target_reads_source_data`). The chain view now discriminates
  the payload: a `Changeset` decodes to the changeset; a `Method` or a
  `MergePublication` — commits that carry no changeset, per the row above — is
  `None`, and every walk (the `accept` walk, the history-row rebuild, the
  checkpoint count) stops there, as the 2026-12-14 entry below already assumed
  ("every chain walk stops at a parent that carries no changeset either way");
  a payload that is none of the three stays a store error. The record shape,
  the ids and the refusals are unchanged. Known limit, recorded here so no row
  grows around it silently: a changeset below a changeset-less commit is not
  reachable as a `base_head` (the walk stops above it); walking through a
  mutation commit needs the commit's parents inside the append transaction,
  which the chain view does not carry, and is future work under `MEDULLA-SCM-R002`.

#### 2026-12-14: the first changeset of a branch chains from the empty base

- `MEDULLA-SCM-R006` step 1 reads the expected base as `changeset.parents.first()` and the empty string "when the changeset has no parent". A branch created by `MEDULLA-BRANCH-MERGE-R001` carries a creation head (`<graph>@<base version>`, a registry head no changeset and no commit row ever carries), and `accept` stamps `parents: vec![head]` for every changeset including the branch's first — so the served first changeset met the no-generation repository's synthetic empty base (`base_revision: ""`) as a mismatch and was refused `INDEX_BASE_MISMATCH` with nothing indexed (`tests/test_scm_code_graph.py`, first land). The record shape is unchanged (MEDULLA-SCM-R010: `parents` stays the registry head the changeset extends, and every chain walk stops at a parent that carries no changeset either way). The handler now reads the history seq row — the small row `append_with` writes atomically with the changeset — before re-indexing: seq 1 names the branch's first changeset, and the index sees that changeset's chain view (`parents` cleared), because the creation head is not a member of the changeset chain. The gap gate stays: a changeset that follows a failed index write carries a changeset-carrying parent and still meets the empty base as a mismatch; a stray base against a stored generation still refuses.

#### 2026-12-13: a replayed gate verdict writes nothing

- `MEDULLA-SCM-R008`: the served `record_gate_verdict` built the verdict batch unconditionally and committed it even when `gate_verdict::record` answered `replayed: true`. The batch carries a fresh `recorded_at_ms`, so on a replay the written row differed from the stored sealed row and the sealed-write guard (`crates/medulla-row-guards/src/sealed_guard.rs`, create-only classes) refused the very replay the row allows — `GATE_VERDICT_SEALED` where `tests/test_scm_gate_verdict.py` pins `replayed: true` with the original seal. The commit is now gated on `!write.replayed`, the pattern the row's siblings already follow (`landing_policy_put`, `put_observation`, and the `sdlc/` deploy, goals, source-connections and connector-runs handlers): a replayed verdict files no defect and writes no row or edge, and the receipt answers the original seal. The read side is unchanged — the changeset must still be known and the tree digest still must match, so a replay over a changed tree still refuses `GATE_INPUT_DIGEST_MISMATCH`.

#### 2026-12-13: the revert carries the citations of the changeset it inverts

- `MEDULLA-SCM-R009.1` implemented its planned submission with `trailers: None` and a message whose first line is the row-pinned `Revert changeset <id>`. The one accept path it reuses validates every changeset against MEDULLA-SDLC-R012.3 (a changeset cites the requirements it delivers, or is a `chore`), so the engine's own revert was refused `CHANGESET_REQUIREMENT_MISSING` — a code `error_routing.rs` did not declare for `RevertChangeset`, so the served test met the mask `INTERNAL: method response code is not declared for this operation`. Two changes fix the root cause inside the row: `plan_revert` now carries the target's `Spec:` citations as the revert's structured trailers (fixes and withdrawals belong to the changeset reverted; a chore target cites nothing and stays uncarried), and the declaration set names the refusals the row already governs — the accept path's own ("Write grants, blob checks and the re-index are the ones of `SubmitChangeset`") plus `PATH_READ_DENIED`, which the row names and the table missed. The three codes that stay out are structurally unreachable on a revert (a revert never merges; its planned submission carries no run trace). Bounded proof: `crates/medulla-handler-ingest-changeset/src/source_revert.rs::tests::the_revert_carries_the_citations_of_the_changeset_it_inverts` and `crates/medulla-capabilities/src/error_routing.rs::tests::revert_refusals_are_declared_for_their_served_method`.
#### 2026-12-18: wire shapes, gate reuse and footprint decisions

Each decision names the alternative that was rejected.

- **A pass verdict plus an optional `not_applicable` reason records a skipped gate.** Rejected: a new `NotApplicable` variant of `VerificationVerdict`, because that enum is shared with the work types.
- **Reuse keys on a separate `closure_digest`; `input_digest` stays the whole-tree digest.** Rejected: redefining `input_digest` as the closure digest, because `record` checks it against the tree digest.
- **Only original passing verdicts are reused.** Rejected: reusing failures, because a failure may come from the environment and must run again.
- **Gate tasks use `TaskKind::External` with a hashed 38-byte name.** Rejected: a new `TaskKind` variant and the full gate id in the name, because the name bound is 128 bytes.
- **Per-class limits are `SchedulerConfig` knobs.** Rejected: a separate gate config record, because the scheduler config already holds the worker limits.
- **The embedding job reuses `IngestJobKind::Codebase` with the task id `embed:<repo>:<commit>`.** Rejected: a new job kind, because the worker queue already carries codebase jobs.
- **The repository footprint bound is 20 stored bytes per source byte as a knob.** Rejected: deriving it from the build-footprint rows, because those bound the build and not the stored bytes.
- **`BUILD_NOT_REPRODUCIBLE` is a failed gate with a task code.** Rejected: a wire refusal, because the build is a gate run and not a request.
- **Release gates check inside `record_release`, and the published digest travels in `Release.artifact_digests`.** Rejected: a new method for the digest, because the release record already carries it.
- **`SubmitDraft` is content-addressed and the accept replay uses the envelope key.** Rejected: an `idempotency_key` request field, because the router already derives the batch id from the envelope key.
- **`AcceptHunks` merges inside the registry write transaction.** Rejected: a merge before the transaction, because the head could move and raise `SOURCE_CONFLICT`.
- **The draft update follows the changeset commit and a retry completes it.** Rejected: one atomic write across both stores, because the two stores have no shared transaction.
- **The tree overlay returns digests only.** Rejected: adding a size field, because `TreeEntry` has none and the editor reads sizes through the blob methods.
- **Draft gate runs reuse `record_for_draft` with the draft id as `changeset`.** Rejected: a second verdict record type, because the seal and the bounds are the same.
- **Rust tests live in crate `src` modules and use absolute bench ceilings.** Rejected: root `tests/gates` files and a percent-regression rule, because the root package consolidates its tests and the repository forbids moving baselines.
- **The changeset identity theorem models `Changeset::canonical_id` over the full canonical record.** Rejected: a diff-only hash, because the id covers parents, author and time.

#### 2026-12-17: draft changesets for the editor

A draft is a mutable graph node, not a branch commit. It stays off the chain and adds no second log. Hunks come from the existing line diff (`diff_chunks`) and stale checks from `merge_lines` through `merge_file`. Accept builds one ordinary `SubmitChangesetRequest`. Data model and state machine: [data-model.md](data-model.md).

#### 2026-12-05: gates, embeddings and releases inside the engine

- New rows `MEDULLA-SCM-R006.1`, `R006.2`, `R015` with `.1` to `.9`, and `R016` with `.1` to `.3`. They extend this spec rather than open a new one, because the changeset log, the verdict record (R008), bisect and revert (R009) and the git bridge (R014) already live here. Decisions and the order of work are in research.md.

#### 2026-11-20: build-lane gaps resolved

- `MEDULLA-SCM-R005.3` is retired. Reason: ancestry and merge base are owned by MEDULLA-BRANCH-MERGE-R003, and a second `merge_base` would be a parallel route.
- `MEDULLA-SCM-R005`, `R005.1` and `R005.2`: the history indexes are `hist:` rows of the branch registry table. They commit in the `append_with` transaction of the changeset payload, so the index never lags the chain. A version mismatch rebuilds on the next accept, and a stale read refuses `HISTORY_INDEX_STALE`. Blame reuses the line diff of `line_merge.rs`.
- `MEDULLA-SCM-R007`: path grants are `grant:` rows of the branch registry, so the source-control store holds them and no graph node or second store does. Reads check the grants in the same snapshot as the chain. Default deny holds, and three served tests now provision a root grant first. A grant with both bits false is a stored explicit deny, not a deletion. Grants are replaced, never deleted, so a longer deny under an allowed prefix refuses reads and writes. `ReadPathHistory`, `ReadBlame` and `GitExportPack` call the same `check` in their own rows. The digest-addressed blob methods stay owner-scoped and are outside the path check. `MEDULLA-SCM-R014` now refuses with `PATH_READ_DENIED`, not a second code.
- `MEDULLA-SCM-R012`: a changeset is a branch registry record, and `accept` writes no graph edge. The graph node `commit:<changeset id>` and its `producedBy` edge are derived by MEDULLA-SDLC-R001.2 and R001.3. The run node must live in the repository graph.
- `MEDULLA-SCM-R008`: the verdict write adds the `judges` edge of MEDULLA-SDLC-R012.7 to `commit:<changeset>`.

## Phase 2: Task approach

`tasks.md` has one task per leaf row. Order: blob store and record (R001, R002), acceptance (R003), tree and history (R004, R005), re-index and access (R006, R007), verdicts and bisect (R008, R009), git (R010, R014), provenance (R012), symbol edits (R013), then the simulation (R011). Rows on different files run in parallel.

## Complexity Tracking

none

## Build contract

- `cargo clippy --workspace --all-targets -- -D warnings` and `cargo fmt --check` pass for every touched crate.
- The architecture, complexity and duplication gates of `.config/pre-commit.yaml` pass with no baseline entry and no suppression.
- The changeset record and tree query pass the no-duplicate-authority check against the existing commit and blob modules.
- `medulla-handler-ingest` adds `medulla-transaction` and `medulla-enrich` dependencies only; it calls no sibling handler crate.
- A public item in a compute crate has a non-test caller under a handler or server crate (`MEDULLA-CONTRACT-R055`).
- Spec rows pass `spec-standard`, `plan-conformance` and `spec-decomposition` with zero findings.

## Production caller chain

- `Method::SubmitChangeset` → `crates/medulla-server-router/src/dispatch/router/graph_lifecycle.rs` → `submit_changeset.rs::handle_submit_changeset` → `crates/medulla-handler-ingest-changeset/src/source_changeset.rs::verify_submission` and `::accept` → `stream_blob_put` (`crates/medulla-server-blob/src/blob/stream.rs:35`), `medulla_transaction_occ::occ::disjoint` (`crates/medulla-transaction-occ/src/occ.rs:79`), the branch commit path, then `reindex_changeset` and the history indexes.
- `Method::ReadTree` and the history methods → the same route file → `source_tree.rs::read_tree` and `source_history.rs` → `crates/medulla-compute-assemble/src/source_tree.rs::tree_at` and `source_history.rs`.
- `Method::SubmitSymbolEdit` → the same route file → `source_symbol_edit.rs::handle_submit_symbol_edit` → `project_symbol_edit` (`crates/medulla-compute-assemble/src/source_symbol_edit.rs:145`) → `verify_roundtrip` → `accept`.
- `Method::SubmitDraft`, `GetDraft`, `ListDrafts`, `DiscardDraft`, `AcceptHunks`, `PreviewImpact` and `RunDraftGates` → the same route file → `submit_draft.rs::handle_*` (planned) → `accept_hunks` in `crates/medulla-handler-ingest-changeset/src/source_draft.rs` (planned) → `merge_file` (`MEDULLA-BRANCH-MERGE-R010`) and `accept`. `PreviewImpact` and `RunDraftGates` call `select_gates` and `run_native_gate` (R015.3, R015.2).
- Obsolete path to delete: the planned `gate_verdicts` field of `Changeset`.

## Cross-repo seams

- Symbol edit serving: `MEDULLA-SCM-R013.4` provides, `ARBORA-OPS-R848.4` consumes; `MERISTEM-SCM-R002` applies the answer. Contract: [arbora-symbol-edit.md](contracts/arbora-symbol-edit.md).
- Git bridge export: `MEDULLA-SCM-R014` provides, `ARBORA-OPS-R851` consumes. Contract: [arbora-git-export.md](contracts/arbora-git-export.md).
- Run provenance: `MEDULLA-SCM-R012` provides, `MERISTEM-SCM-R001` consumes. Contract: [harness-run-provenance.md](contracts/harness-run-provenance.md).

- Gate catalog (contract: [gate-catalog.md](contracts/gate-catalog.md)): `MEDULLA-SCM-R015.1` consumes the gate catalog a `PIPE` row owns; `ARBORA` serves gate status over the door; `MERISTEM` runs `Tool` gates in its sandbox (R015.7). The owner rows are listed in research.md and are filed in their repositories before R015 builds.
- Draft changesets: `MEDULLA-SCM-R020.1` to `.5` provide, `ARBORA-OPS-R944.1` and `ARBORA-OPS-R944.8` consume. The editor review rows `IDE-EDITOR-R003.1` and `IDE-EDITOR-R003.2` reach them only through arbora. Contract: [ide-drafts.md](contracts/ide-drafts.md).
