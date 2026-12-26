# Crate split plan (parked, for manual continuation)

Status: parked. This document and the branch that carries it hand the unfinished crate split to a person. Nothing here has been compiled: the branch was assembled without running cargo, so every claim below about a boundary is a static estimate that the compiler must confirm, one crate at a time.

## 1. Goal and rule

Every workspace crate is a bounded unit of work: a change to it rebuilds and re-tests only its own domain, in minutes.

The rule is `MEDULLA-CONTRACT-R077` (rows `.1` to `.3`), which supersedes the 25,000-line figure of `MEDULLA-CONTRACT-R067`:

- **Cap: 15,000 lines of Rust per crate.** The count is physical lines (`wc -l`) of every `.rs` file under the crate's `src/`. Tests that live inside `src/` count; `tests/`, `benches/` and `examples/` do not. Test crates count like any other crate.
- No allow-list, no baseline file, no per-crate override and no environment switch.
- Measured compile time: 60 seconds of self-compile time per crate at the dev profile (`MEDULLA-CONTRACT-R077.2`, `scripts/check_compile_budget.py`). Line count alone does not predict compile time, so a split also has to keep each unit under that budget.
- All splits land together, as one change, and only then does `cargo xtask crate-size-budget` become an enforced gate (`MEDULLA-CONTRACT-R067.14`). The maintainers decided that the decomposition lands all-or-nothing: per-crate pull requests cannot go green while the remaining crates are this large, and each step conflicts with the next. This branch is therefore a parking place, not a merge candidate.
- Layering stays as `MEDULLA-CONTRACT-R056.11` and `MEDULLA-SDLC-R021.1` state: a new crate sits in the same `[[tool.pipelines_hooks.coupling.cargo_layers]]` entry of `pyproject.toml` as the crate it comes from and depends only downward. No cycles.
- Behavior does not change. A move changes only where an item is declared.

Where the spec rows say 25,000 (`MEDULLA-CONTRACT-R067.x`, `plan.md` "Crate split maps"), read 15,000. The code says 15,000: `BUDGET_LINES` in `tools/xtask/src/crate_size_budget.rs`, the hook name in `.config/pre-commit.yaml`, `BUDGET_LINES` in `tests/test_crate_split_budget.py` and the `lib.rs` header sentences (section 6).

## 2. What is already split

On `main` (rows `MEDULLA-CONTRACT-R067.2` to `.13`; see `specs/public-engine-contract-and-release/plan.md`, "Crate split maps"):

| Original | Now |
|---|---|
| `medulla-decision-types` | `medulla-decision-statistical-types`, `medulla-decision-policy-types`, `medulla-decision-program-types`, `medulla-decision-types` |
| `medulla-catalog-types` | `medulla-catalog-source-types`, `medulla-catalog-types` |
| `medulla-identity-types` | `medulla-identity-core-types`, `medulla-identity-types` |
| `medulla-decision-stats` | `medulla-decision-stats-records`, `medulla-decision-stats` |
| `medulla-compute` | `medulla-compute-assemble`, `medulla-compute` |
| `medulla-handler-decide` | `medulla-handler-decide-ladder`, `-runlog`, `-learning`, `medulla-handler-decide`, and the test crates `-stat-tests`, `-family-tests`, `-served-tests` |
| `medulla-handler-admin` | `medulla-handler-admin-schema`, `medulla-handler-admin` |
| `medulla-handler-ingest` | `medulla-handler-ingest-repository`, `medulla-handler-ingest` |
| `medulla-handler-graph` | `medulla-handler-graph-gateway`, `medulla-handler-graph` |
| `medulla-handler-query` | `medulla-handler-query-read`, `medulla-handler-query` |
| `medulla-server-router` | `medulla-server-router-arms`, `medulla-server-router` |
| served tests | `medulla-served-test-harness`, `medulla-server-served-handler-tests`, `medulla-server-served-tests` |

On this branch (absorbed from `split/compile-budget`, seven more first-level splits, none compiled here; each commit message says it was checked with `cargo check --all-features --all-targets` on its author's machine):

| Original | New crate | Lines moved |
|---|---|---:|
| `medulla-decision-stats-records` | `medulla-decision-adapter` | 1,159 |
| `medulla-decision-program-types` | `medulla-decision-friction` | 609 |
| `medulla-decision-statistical-types` | `medulla-decision-knowledge-flag` | 489 |
| `medulla-result-types` | `medulla-result-freshness` | 457 |
| `medulla-cypher` | `medulla-edge-index` | 1,849 |
| `medulla-graph-algos` | `medulla-graph-community` (graph, components, Louvain, Leiden; the facade re-exports the public names) | 3,745 |
| `medulla-handler-ingest-repository` | `medulla-handler-ingest-source` | 4,121 |

Those seven crates are now under the cap. The same branch also carries the compile-time work the cap belongs to: dev and test profiles at `opt-level = 0` for workspace crates and 1 for dependencies (`MEDULLA-CONTRACT-R073`, `tools/xtask/src/build_profiles.rs`, `tests/test_dev_profile_opt_level.py`), the compile-budget script (`scripts/check_compile_budget.py`, `tests/test_compile_budget.py`) and the spec rows MEDULLA-CONTRACT-R073 and MEDULLA-CONTRACT-R077.

`MEDULLA-CONTRACT-R077.3` named 46 crates over 15,000 lines when it was filed. Seven are now below it (the table above), leaving 39. The review found one crate over the cap that the filing missed: `medulla-rdf` at 15,143 lines; it is row 40 below.

Nine of the crates split on this branch are still over the cap after their first cut (`medulla-table-store`, `medulla-transaction`, `medulla-storage`, `medulla-graph-core`, `medulla-core`, `medulla-numeric`, `medulla-protocol-types`, `medulla-identity-core-types`, `medulla-raft`): the absorbed `split/compile-budget` cuts (`table-scope`, `occ`, `neighborhood`, `vocabulary`, `business`) and the honest-partial first cuts moved less than the filed partitions planned. Section 3.3 re-measures them and records their second boundaries; rows 11/13/14/15 of the filed table were never cut as filed, and the second boundaries complete their intent where it still fits.

## 3. What remains: 40 crates over the cap

Sizes are measured on this branch: `find crates/<crate>/src -name '*.rs' | xargs cat | wc -l`. The root facade (`src/`, 8,894 lines) is under the cap. The largest remaining crate is `medulla-table-store` at 24,539 lines, so every remaining crate fits in **two** crates of at most 15,000 lines; none needs three. The 3.1 numbers are the filing-time measurements; the split crates' sizes have moved since (section 3.3 re-measures the nine that are still over the cap).

How the boundaries were found. A script read each crate's module tree and built a reference graph between modules (`crate::`, `super::`, `self::` paths, `use` trees, and `lib.rs` re-exports; a module over 4,500 lines is expanded into its children). Edges point from the user to the used module. It then searched for a two-way partition in which the lower side references nothing on the upper side, both sides are at most 13,500 lines, and the number of upward references is minimal. The table lists, per crate, the smaller side (it moves to a new crate, so the original name keeps the larger share and fewer importers change), the direction of the new crate, and the number of module pairs that still point the wrong way.

Read the proposals as starting points:

- The scan sees paths, not types. It does not see trait impls, orphan-rule limits (an inherent `impl` must stay in the crate that defines the type), derive and macro expansions, `cfg` gating, or `pub(crate)` visibility that a cross-crate use needs widened to `pub`.
- A reference to a name defined in `lib.rs` is listed as "lib.rs items". Those are cheap: the item moves to the lower crate's `lib.rs` or into a leaf module.
- New crate names are provisional. Name them for what they hold, not for a layer order, and keep version suffixes out of names.
- Crates marked "0 upward refs" in the table are clean cuts by the scan. The test crates are the safest: they split by file along their test modules.

### 3.1 Summary table, in the order to do them

| # | Wave | Crate | Lines | New crate (provisional) | Moves | Stays | New crate is | Upward refs | Layer depth | Dependents |
|---|---|---|---:|---|---:|---:|---|---:|---:|---:|
| 1 | 1 | `medulla-types` | 19,078 | `medulla-method-contract` | 5,661 | 13,417 | below | 4 | 2 | 138 |
| 2 | 1 | `medulla-identity-core-types` | 22,228 | `medulla-identity-relations` | 9,186 | 13,042 | above | 6 | 3 | 53 |
| 3 | 1 | `medulla-mutation-types` | 19,607 | `medulla-harness-records` | 6,170 | 13,437 | below | 8 | 5 | 66 |
| 4 | 1 | `medulla-work-types` | 19,788 | `medulla-work-types-orchestration` | 8,702 | 11,086 | below | 4 | 7 | 62 |
| 5 | 1 | `medulla-agent-types` | 17,369 | `medulla-agent-graph-types` | 8,517 | 8,852 | above | 3 | 8 | 55 |
| 6 | 1 | `medulla-source-types` | 21,070 | `medulla-ingest-job-types` | 8,461 | 12,609 | below | 6 | 11 | 40 |
| 7 | 1 | `medulla-decision-types` | 19,388 | `medulla-decision-run-types` | 5,931 | 13,457 | above | 5 | 15 | 38 |
| 8 | 2 | `medulla-protocol-types` | 23,755 | `medulla-protocol-contracts` | 11,782 | 11,973 | below | 5 | 17 | 79 |
| 9 | 2 | `medulla-storage` | 23,900 | `medulla-storage-layout` | 10,940 | 12,960 | below | 27 | 18 | 47 |
| 10 | 2 | `medulla-numeric` | 20,122 | `medulla-numeric-business` | 8,135 | 11,987 | below | 1 | 18 | 31 |
| 11 | 2 | `medulla-transaction` | 21,913 | `medulla-transaction-graft` | 8,504 | 13,409 | below | 13 | 19 | 49 |
| 12 | 2 | `medulla-ann-codes` | 22,265 | `medulla-ann-codes-semantic-index-service` | 9,547 | 12,718 | below | 7 | 21 | 8 |
| 13 | 2 | `medulla-graph-core` | 21,989 | `medulla-graph-core-schema-sources` | 9,914 | 12,075 | above | 11 | 21 | 75 |
| 14 | 2 | `medulla-core` | 19,928 | `medulla-core-lifecycle` | 6,466 | 13,462 | below | 2 | 23 | 54 |
| 15 | 2 | `medulla-table-store` | 24,539 | `medulla-table-store-property-graph` | 11,044 | 13,495 | below | 11 | 24 | 24 |
| 16 | 3 | `medulla-exec` | 24,514 | `medulla-exec-incremental` | 11,088 | 13,426 | below | 29 | 27 | 32 |
| 17 | 3 | `medulla-federation` | 20,248 | `medulla-federation-foreign-sources` | 6,798 | 13,450 | below | 6 | 29 | 14 |
| 18 | 3 | `medulla-plan` | 23,749 | `medulla-plan-uql` | 10,329 | 13,420 | below | 1 | 31 | 35 |
| 19 | 3 | `medulla-server-api` | 22,490 | `medulla-server-request-context` | 9,056 | 13,434 | below | 9 | 33 | 49 |
| 20 | 3 | `medulla-persistence` | 23,195 | `medulla-persistence-auxiliary-stores` | 9,695 | 13,500 | below | 7 | 37 | 32 |
| 21 | 3 | `medulla-persistence-records` | 23,679 | `medulla-persistence-records-decision-record` | 11,006 | 12,673 | above | 16 | 38 | 25 |
| 22 | 4 | `medulla-handler-decide-ladder` | 17,712 | `medulla-handler-decide-base-candidates` | 8,850 | 8,862 | above | 4 | 39 | 9 |
| 23 | 4 | `medulla-raft` | 17,796 | `medulla-raft-membership` | 5,239 | 12,557 | below | 2 | 40 | 13 |
| 24 | 4 | `medulla-handler-query-read` | 16,997 | `medulla-handler-query-sql` | 6,855 | 10,142 | below | 0 | 40 | 8 |
| 25 | 4 | `medulla-handler-jobs` | 22,745 | `medulla-handler-jobs-workers` | 9,526 | 13,219 | below | 4 | 41 | 9 |
| 26 | 4 | `medulla-handler-admin-schema` | 21,801 | `medulla-handler-admin-schema-agent-library-projection` | 10,125 | 11,676 | above | 0 | 41 | 6 |
| 27 | 4 | `medulla-handler-graph-gateway` | 23,874 | `medulla-handler-graph-operations` | 10,594 | 13,280 | below | 2 | 42 | 9 |
| 28 | 4 | `medulla-handler-ingest` | 21,950 | `medulla-handler-ingest-documents` | 8,473 | 13,477 | below | 3 | 42 | 5 |
| 29 | 4 | `medulla-handler-admin` | 19,622 | `medulla-handler-admin-boot-maintenance` | 8,436 | 11,186 | below | 1 | 42 | 5 |
| 30 | 4 | `medulla-handler-decide-admission` | 16,676 | `medulla-handler-decide-policy` | 6,604 | 10,072 | below | 0 | 43 | 6 |
| 31 | 4 | `medulla-server-graph` | 20,054 | `medulla-server-graph-graph-pipeline` | 8,784 | 11,270 | above | 2 | 44 | 6 |
| 32 | 4 | `medulla-handler-decide-learning` | 18,242 | `medulla-handler-decide-learning-signals` | 5,225 | 13,017 | below | 1 | 44 | 6 |
| 33 | 4 | `medulla-handler-decide` | 19,672 | `medulla-handler-decide-commit` | 7,648 | 12,024 | below | 1 | 45 | 7 |
| 34 | 5 | `medulla-store-apply-tests` | 15,862 | `medulla-store-apply-development-lane-tests` | 3,992 | 11,870 | below | 0 | 33 | 0 |
| 35 | 5 | `medulla-handler-decide-stat-tests` | 22,706 | `medulla-handler-decide-execution-answer-tests` | 11,231 | 11,475 | below | 0 | 46 | 2 |
| 36 | 5 | `medulla-server-router-arms` | 16,018 | `medulla-server-router-boundary` | 7,999 | 8,019 | below | 0 | 46 | 3 |
| 37 | 5 | `medulla-handler-decide-served-tests` | 23,189 | `medulla-handler-decide-served-stat-tests` | 11,511 | 11,678 | above | 0 | 47 | 0 |
| 38 | 5 | `medulla-handler-decide-family-tests` | 22,910 | `medulla-handler-decide-family-served-tests` | 10,932 | 11,978 | below | 0 | 47 | 0 |
| 39 | 5 | `medulla-server-served-tests` | 18,742 | `medulla-server-served-observability-tests` | 5,980 | 12,762 | below | 1 | 50 | 0 |
| 40 | 5 | `medulla-rdf` | 15,143 | `medulla-rdf-sparql` | 12,506 | 2,637 | below | 0 | — | 51 |


### 3.2 Per-crate boundaries

Each entry gives the measured size, the proposed cut, what moves and what stays (module paths under `src/`, with line counts), the API the lower crate must expose, the upward references to resolve first and the blast radius (import sites of the moved top-level modules found outside the crate; an over-estimate, because a module name can match an unrelated path). Under each entry the full list of moved nodes is folded.

#### 1. `medulla-types`: 19,078 lines

- Workspace layer depth 2; 138 crates depend on it, 128 as a dev-dependency.
- Proposed cut: move 5,661 lines to a new crate `medulla-method-contract` (provisional name) that sits **below** `medulla-types` (`medulla-types` depends on it). `medulla-types` keeps its name, its `lib.rs` and the remaining 13,417 lines.
- Moves: `contract` 2,686, `run_metrics` 498, `transition_refused` 455, `dashboard` 275, `regime_forecast` 218, `modality` 204, `bookmark_query` 183, `corpus_retrieval` 173, `code_context` 172, `introspect` 143, `finance_accounting` 117, `schedule_machine` 96, `policy_source` 95, `contract_catalog` 78, and 7 smaller.
- Stays: `knowledge_bundle` 731, `process_import` 592, `numeric_kernel` 576, `viewport` 536, `types` 508, `msgpack` 429, `concept_id` 420, `retrieval` 414, and 48 smaller.
- Public API `medulla-method-contract` must expose to the upper crate (what the upper side imports today; make these `pub`): `transition_refused`, `contract`, `refusal_code`.
- Upward references to resolve first (4 module pairs; each is a reference from the lower crate to something that would stay in the upper one; move the item down, invert it through a trait, or move the using module to the other side): `contract` uses lib.rs items (x4); `transition_refused` uses lib.rs items (x1); `run_metrics` uses lib.rs items (x1); `refusal_code` uses lib.rs items (x1).
- Blast radius: up to 1425 import sites of the moved top-level modules outside the crate, in 125 crates (`benches`, `medulla-agent-types`, `medulla-ann-codes`, `medulla-capabilities`, `medulla-catalog-source-types`, `medulla-catalog-types`, `medulla-compute`, `medulla-compute-assemble`, `medulla-core`, `medulla-decision-adapter`, ...).

<details><summary>Every node that moves to `medulla-method-contract` (21 nodes, 5,661 lines)</summary>

`contract` 2,686, `run_metrics` 498, `transition_refused` 455, `dashboard` 275, `regime_forecast` 218, `modality` 204, `bookmark_query` 183, `corpus_retrieval` 173, `code_context` 172, `introspect` 143, `finance_accounting` 117, `schedule_machine` 96, `policy_source` 95, `contract_catalog` 78, `refusal_code` 66, `readiness_report` 57, `paper_ingest` 50, `media_tag` 38, `test_support` 26, `media_derivation` 16, `runtime_limit` 15

</details>

#### 2. `medulla-identity-core-types`: 22,228 lines

- Workspace layer depth 3; 53 crates depend on it, 40 as a dev-dependency.
- Proposed cut: move 9,186 lines to a new crate `medulla-identity-relations` (provisional name) that sits **above** `medulla-identity-core-types` (it depends on `medulla-identity-core-types`). `medulla-identity-core-types` keeps its name, its `lib.rs` and the remaining 13,042 lines.
- Moves: `identity::store` 4,439, `identity::tests` 2,290, `identity::relations` 524, `tenancy` 499, `authority_audit` 411, `identity::segment` 348, `identity::sql_dump` 209, `credential_receipt` 157, `source_coverage` 141, `identity::denials` 85, `identity_fixtures` 49, `lib.rs` 34.
- Stays: `identity::tests` 3,962, `identity::store` 1,657, `authority` 1,509, `acl` 815, `identity::ops` 732, `identity::model` 521, `identity::views` 366, `identity::audit` 349, and 17 smaller.
- Public API `medulla-identity-core-types` must expose to the upper crate (what the upper side imports today; make these `pub`): `identity`, `identity::store`, `identity::model`, `identity::views`, `identity::credentials`, `identity::text`, `identity::tests::auth`, `identity::requests_admin`, `identity::ops`, `identity::requests`, and 9 more.
- Upward references to resolve first (6 module pairs; each is a reference from the lower crate to something that would stay in the upper one; move the item down, invert it through a trait, or move the using module to the other side): `identity::views` uses lib.rs items (x6); `identity::projection` uses lib.rs items (x4); `identity::text` uses lib.rs items (x3); `identity::store` uses lib.rs items (x3); `identity::approval_key` uses lib.rs items (x1); `acl` uses lib.rs items (x1).
- Blast radius: up to 115 import sites of the moved top-level modules outside the crate, in 34 crates (`benches`, `medulla-capabilities`, `medulla-catalog`, `medulla-core`, `medulla-handler-admin-schema`, `medulla-handler-jobs`, `medulla-handler-query`, `medulla-handler-query-read`, `medulla-handler-sparql`, `medulla-identity-types`, ...).

<details><summary>Every node that moves to `medulla-identity-relations` (36 nodes, 9,186 lines)</summary>

`identity::tests::tokens` 567, `identity::relations` 524, `identity::store::tokens` 523, `tenancy` 499, `identity::store::credentials` 475, `identity::store::modes` 417, `authority_audit` 411, `identity::tests::modes` 401, `identity::store::access_ops` 396, `identity::tests::access` 373, `identity::store::auth` 355, `identity::segment` 348, `identity::store::sessions` 336, `identity::store::users` 328, `identity::store::import` 304, `identity::tests::factors` 298, `identity::store::mfa` 294, `identity::store::webauthn` 220, `identity::sql_dump` 209, `identity::store::approval_keys` 203, `identity::tests::delegation_agent_run` 184, `credential_receipt` 157, `identity::tests::mfa_totp` 150, `identity::tests::revocation` 147, `identity::store::session_reference` 145, `source_coverage` 141, `identity::tests::wire_logins` 122, `identity::store::throttle` 108, `identity::store::authority` 102, `identity::store::recovery` 88, `identity::denials` 85, `identity::store::tenant` 76, `identity::store::verdict` 69, `identity_fixtures` 49, `identity::tests::sql_dump` 48, `lib.rs` 34

</details>

#### 3. `medulla-mutation-types`: 19,607 lines

- Workspace layer depth 5; 66 crates depend on it, 3 as a dev-dependency.
- Proposed cut: move 6,170 lines to a new crate `medulla-harness-records` (provisional name) that sits **below** `medulla-mutation-types` (`medulla-mutation-types` depends on it). `medulla-mutation-types` keeps its name, its `lib.rs` and the remaining 13,437 lines.
- Moves: `harness_metrics` 1,313, `governed_change` 1,145, `evolution_metrics` 675, `harness_session_search` 667, `consensus` 544, `capacity_throttle` 499, `benchmark_claim` 425, `pg_operational_surface` 387, `participant_transaction_machine` 261, `parent_transaction_machine` 254.
- Stays: `mutation` 2,982, `capacity_lease` 2,186, `mutation_scope` 835, `commit_descriptor` 832, `memory_sync` 745, `outbox` 745, `branch` 691, `mutation_outbox` 539, and 19 smaller.
- Public API `medulla-harness-records` must expose to the upper crate (what the upper side imports today; make these `pub`): `capacity_throttle`, `pg_operational_surface`.
- Upward references to resolve first (8 module pairs; each is a reference from the lower crate to something that would stay in the upper one; move the item down, invert it through a trait, or move the using module to the other side): `benchmark_claim` uses lib.rs items (x3); `harness_metrics` uses lib.rs items (x2); `pg_operational_surface` uses lib.rs items (x1); `participant_transaction_machine` uses lib.rs items (x1); `parent_transaction_machine` uses lib.rs items (x1); `harness_session_search` uses lib.rs items (x1); and 2 more.
- Blast radius: up to 31 import sites of the moved top-level modules outside the crate, in 18 crates (`benches`, `medulla-handler-admin-schema`, `medulla-handler-decide-family-tests`, `medulla-handler-query`, `medulla-handler-query-read`, `medulla-isolation`, `medulla-protocol-types`, `medulla-raft`, `medulla-rdf`, `medulla-resource-store`, ...).

<details><summary>Every node that moves to `medulla-harness-records` (10 nodes, 6,170 lines)</summary>

`harness_metrics` 1,313, `governed_change` 1,145, `evolution_metrics` 675, `harness_session_search` 667, `consensus` 544, `capacity_throttle` 499, `benchmark_claim` 425, `pg_operational_surface` 387, `participant_transaction_machine` 261, `parent_transaction_machine` 254

</details>

#### 4. `medulla-work-types`: 19,788 lines

- Workspace layer depth 7; 62 crates depend on it, 48 as a dev-dependency.
- Proposed cut: move 8,702 lines to a new crate `medulla-work-types-orchestration` (provisional name) that sits **below** `medulla-work-types` (`medulla-work-types` depends on it). `medulla-work-types` keeps its name, its `lib.rs` and the remaining 11,086 lines.
- Moves: `orchestration` 2,985, `work_market` 1,869, `control_lease` 1,300, `work_item_read` 1,096, `native_control` 519, `run_completion` 243, `host_start` 220, `source_query_approval` 181, `observation_state` 149, `downtime` 140.
- Stays: `memory` 1,906, `scheduler_config` 1,534, `work_item_machine` 1,210, `jobs` 1,056, `worker_registry` 918, `action_spec` 701, `work_item_command_log` 606, `search_task` 489, and 13 smaller.
- Public API `medulla-work-types-orchestration` must expose to the upper crate (what the upper side imports today; make these `pub`): `work_item_read`, `host_start`, `run_completion`.
- Upward references to resolve first (4 module pairs; each is a reference from the lower crate to something that would stay in the upper one; move the item down, invert it through a trait, or move the using module to the other side): `orchestration` uses lib.rs items (x4); `work_market` uses lib.rs items (x3); `work_item_read` uses lib.rs items (x1); `run_completion` uses lib.rs items (x1).
- Blast radius: up to 207 import sites of the moved top-level modules outside the crate, in 46 crates (`benches`, `medulla-agent-types`, `medulla-capabilities`, `medulla-catalog`, `medulla-catalog-types`, `medulla-compute`, `medulla-compute-assemble`, `medulla-decision-outcome-types`, `medulla-decision-program-types`, `medulla-decision-types`, ...).

<details><summary>Every node that moves to `medulla-work-types-orchestration` (10 nodes, 8,702 lines)</summary>

`orchestration` 2,985, `work_market` 1,869, `control_lease` 1,300, `work_item_read` 1,096, `native_control` 519, `run_completion` 243, `host_start` 220, `source_query_approval` 181, `observation_state` 149, `downtime` 140

</details>

#### 5. `medulla-agent-types`: 17,369 lines

- Workspace layer depth 8; 55 crates depend on it, 51 as a dev-dependency.
- Proposed cut: move 8,517 lines to a new crate `medulla-agent-graph-types` (provisional name) that sits **above** `medulla-agent-types` (it depends on `medulla-agent-types`). `medulla-agent-types` keeps its name, its `lib.rs` and the remaining 8,852 lines.
- Moves: `agent_graph` 2,685, `agent_component::facts` 969, `agent_topology` 929, `delegation` 727, `agent_ontology` 695, `agent_guardrail` 571, `policy_document` 477, `agent_component::validation` 459, `agent_component::search` 384, `agent_component::proposal` 158, `concept_lineage` 155, `agent_fixtures` 106, `agent_component::content` 97, `agent_component::skill_edit` 71, and 1 smaller.
- Stays: `agent_component` 3,610, `agent_library` 2,498, `agent_template` 1,525, `agent_component::capability_descriptor` 727, `agent_component::input_capabilities` 150, `agent_component::red_team` 126, `agent_component::source_effect` 121, `agent_component::skill_admission` 95.
- Public API `medulla-agent-types` must expose to the upper crate (what the upper side imports today; make these `pub`): `agent_component`, `agent_library`, `agent_component::red_team`, `agent_template`, `agent_component::capability_descriptor`.
- Upward references to resolve first (3 module pairs; each is a reference from the lower crate to something that would stay in the upper one; move the item down, invert it through a trait, or move the using module to the other side): `agent_component` uses lib.rs items (x5); `agent_template` uses lib.rs items (x2); `agent_library` uses lib.rs items (x1).
- Blast radius: up to 372 import sites of the moved top-level modules outside the crate, in 50 crates (`benches`, `medulla-capabilities`, `medulla-catalog`, `medulla-catalog-source-types`, `medulla-catalog-types`, `medulla-compute`, `medulla-compute-assemble`, `medulla-core`, `medulla-decision-outcome-types`, `medulla-decision-policy`, ...).

<details><summary>Every node that moves to `medulla-agent-graph-types` (15 nodes, 8,517 lines)</summary>

`agent_graph` 2,685, `agent_component::facts` 969, `agent_topology` 929, `delegation` 727, `agent_ontology` 695, `agent_guardrail` 571, `policy_document` 477, `agent_component::validation` 459, `agent_component::search` 384, `agent_component::proposal` 158, `concept_lineage` 155, `agent_fixtures` 106, `agent_component::content` 97, `agent_component::skill_edit` 71, `lib.rs` 34

</details>

#### 6. `medulla-source-types`: 21,070 lines

- Workspace layer depth 11; 40 crates depend on it, 23 as a dev-dependency.
- Proposed cut: move 8,461 lines to a new crate `medulla-ingest-job-types` (provisional name) that sits **below** `medulla-source-types` (`medulla-source-types` depends on it). `medulla-source-types` keeps its name, its `lib.rs` and the remaining 12,609 lines.
- Moves: `machine` 2,711, `source_ingestion` 2,446, `ingest_job` 713, `supply_chain_report` 662, `source_document` 468, `source_transcript` 452, `meeting_transcript` 432, `source_path_grant` 303, `schema_drift_methods` 191, `source_bisect` 83.
- Stays: `lifecycle` 2,156, `source_connection` 1,003, `agent_goal` 976, `source_changeset` 931, `stored_query` 889, `delivery` 788, `connector_run` 729, `deploy_record` 627, and 19 smaller.
- Public API `medulla-ingest-job-types` must expose to the upper crate (what the upper side imports today; make these `pub`): `supply_chain_report`.
- Upward references to resolve first (6 module pairs; each is a reference from the lower crate to something that would stay in the upper one; move the item down, invert it through a trait, or move the using module to the other side): `machine` uses lib.rs items (x2); `supply_chain_report` uses lib.rs items (x1); `source_transcript` uses lib.rs items (x1); `source_path_grant` uses lib.rs items (x1); `source_document` uses lib.rs items (x1); `ingest_job` uses lib.rs items (x1).
- Blast radius: up to 113 import sites of the moved top-level modules outside the crate, in 24 crates (`benches`, `medulla-compute-assemble`, `medulla-core`, `medulla-decision-types`, `medulla-document`, `medulla-handler-admin`, `medulla-handler-graph`, `medulla-handler-ingest`, `medulla-handler-ingest-repository`, `medulla-handler-ingest-source`, ...).

<details><summary>Every node that moves to `medulla-ingest-job-types` (10 nodes, 8,461 lines)</summary>

`machine` 2,711, `source_ingestion` 2,446, `ingest_job` 713, `supply_chain_report` 662, `source_document` 468, `source_transcript` 452, `meeting_transcript` 432, `source_path_grant` 303, `schema_drift_methods` 191, `source_bisect` 83

</details>

#### 7. `medulla-decision-types`: 19,388 lines

- Workspace layer depth 15; 38 crates depend on it, 31 as a dev-dependency.
- Proposed cut: move 5,931 lines to a new crate `medulla-decision-run-types` (provisional name) that sits **above** `medulla-decision-types` (it depends on `medulla-decision-types`). `medulla-decision-types` keeps its name, its `lib.rs` and the remaining 13,457 lines.
- Moves: `decision::statistical` 2,163, `decision_fixtures` 1,228, `decision::jobs` 905, `decision::knob_families` 420, `participant_memory` 328, `decision::context_bundle` 293, `decision::replay` 285, `ontology` 233, `decision::load_set_knobs` 56, `lib.rs` 20.
- Stays: `decision::statistical` 5,783, `decision::harness_contrast` 1,423, `decision::record` 950, `decision::code_registry` 551, `decision::instruction_disclosure` 530, `decision::tool_relevance` 495, `decision::local_certification` 472, `decision::request` 458, and 13 smaller.
- Public API `medulla-decision-types` must expose to the upper crate (what the upper side imports today; make these `pub`): `decision::statistical`, `decision::record`, `decision::local_certification`, `decision::request`, `decision::statistical::retrieval_generation`, `decision::statistical::head`, `decision::statistical::run_credit`, `decision::statistical::feedback`, `decision::statistical::harness_config`, `decision`, and 7 more.
- Upward references to resolve first (5 module pairs; each is a reference from the lower crate to something that would stay in the upper one; move the item down, invert it through a trait, or move the using module to the other side): `decision::statistical::retrieval_generation` uses `decision::statistical::retrieval` (x1); `decision::program` uses lib.rs items (x2); `decision::record` uses lib.rs items (x1); `decision::instruction_disclosure` uses lib.rs items (x1); `decision::context_source` uses lib.rs items (x1).
- Blast radius: up to 521 import sites of the moved top-level modules outside the crate, in 42 crates (`benches`, `medulla-capabilities`, `medulla-compute`, `medulla-compute-assemble`, `medulla-decision-adapter`, `medulla-decision-outcome-types`, `medulla-decision-policy`, `medulla-decision-stats`, `medulla-decision-stats-records`, `medulla-graph-core`, ...).

<details><summary>Every node that moves to `medulla-decision-run-types` (13 nodes, 5,931 lines)</summary>

`decision_fixtures` 1,228, `decision::statistical::log` 1,031, `decision::jobs` 905, `decision::statistical::retrieval` 576, `decision::knob_families` 420, `decision::statistical::retrieval_adapter` 409, `participant_memory` 328, `decision::context_bundle` 293, `decision::replay` 285, `ontology` 233, `decision::statistical::retrieval_calibration` 147, `decision::load_set_knobs` 56, `lib.rs` 20

</details>

#### 8. `medulla-protocol-types`: 23,755 lines

- Workspace layer depth 17; 79 crates depend on it, 81 as a dev-dependency.
- Proposed cut: move 11,782 lines to a new crate `medulla-protocol-contracts` (provisional name) that sits **below** `medulla-protocol-types` (`medulla-protocol-types` depends on it). `medulla-protocol-types` keeps its name, its `lib.rs` and the remaining 11,973 lines.
- Moves: `result_contract` 4,413, `mutation_batch` 2,681, `change_envelope` 1,701, `storage_wire` 854, `protocol_fixtures` 771, `protocol::support_01` 603, `protocol` 363, `error_registry` 153, `messaging_wire` 107, `protocol::domain_scope` 66, `blob_contract` 41, `protocol::governed_wire_codes` 29.
- Stays: `protocol::method` 8,927, `protocol::tests` 1,037, `debezium_bridge` 461, `protocol::support_00` 432, `protocol::support_04` 400, `protocol::support_02` 393, `protocol::support_03` 269, `lib.rs` 54.
- Public API `medulla-protocol-contracts` must expose to the upper crate (what the upper side imports today; make these `pub`): `protocol`, `change_envelope`, `protocol::support_01`, `error_registry`, `result_contract`, `mutation_batch`, `storage_wire`.
- Upward references to resolve first (5 module pairs; each is a reference from the lower crate to something that would stay in the upper one; move the item down, invert it through a trait, or move the using module to the other side): `change_envelope` uses lib.rs items (x15); `mutation_batch` uses lib.rs items (x7); `result_contract` uses lib.rs items (x2); `error_registry` uses lib.rs items (x2); `protocol` uses lib.rs items (x1).
- Blast radius: up to 1468 import sites of the moved top-level modules outside the crate, in 88 crates (`benches`, `examples`, `medulla-ann-codes`, `medulla-capabilities`, `medulla-core`, `medulla-cypher`, `medulla-epistemic`, `medulla-federation`, `medulla-graph-core`, `medulla-handler-admin`, ...).

<details><summary>Every node that moves to `medulla-protocol-contracts` (12 nodes, 11,782 lines)</summary>

`result_contract` 4,413, `mutation_batch` 2,681, `change_envelope` 1,701, `storage_wire` 854, `protocol_fixtures` 771, `protocol::support_01` 603, `protocol` 363, `error_registry` 153, `messaging_wire` 107, `protocol::domain_scope` 66, `blob_contract` 41, `protocol::governed_wire_codes` 29

</details>

#### 9. `medulla-storage`: 23,900 lines

- Workspace layer depth 18; 47 crates depend on it, 2 as a dev-dependency.
- Proposed cut: move 10,940 lines to a new crate `medulla-storage-layout` (provisional name) that sits **below** `medulla-storage` (`medulla-storage` depends on it). `medulla-storage` keeps its name, its `lib.rs` and the remaining 12,960 lines.
- Moves: `recovery` 2,963, `physical` 2,667, `object` 1,460, `kernel` 848, `capability` 721, `owner::blob_shared` 467, `scoped` 412, `tables` 356, `owner::table_api` 234, `owner::row_key` 216, `owner::layout` 180, `codec` 98, `owner::identity` 61, `payload` 53, and 6 smaller.
- Stays: `owner::sql_checkpoint_upgrade` 1,939, `owner::agent_library_upgrade` 1,506, `owner::tests` 1,324, `owner::offline_upgrade` 1,305, `owner::lineage` 1,173, `owner::registry` 1,095, `owner::contract` 862, `owner::lineage_tests` 696, and 13 smaller.
- Public API `medulla-storage-layout` must expose to the upper crate (what the upper side imports today; make these `pub`): `physical`, `owner`, `kernel`, `owner::layout`, `owner::domain`, `recovery`, `tables`, `owner::identity`, `owner::table_api`, `owner::blob_shared`, and 8 more.
- Upward references to resolve first (27 module pairs; each is a reference from the lower crate to something that would stay in the upper one; move the item down, invert it through a trait, or move the using module to the other side): `physical` uses lib.rs items (x111); `owner` uses lib.rs items (x27); `recovery` uses lib.rs items (x25); `tables` uses lib.rs items (x22); `recovery` uses `owner::registry` (x4); `kernel` uses lib.rs items (x11); and 6 more.
- Blast radius: up to 14 import sites of the moved top-level modules outside the crate, in 8 crates (`benches`, `medulla-handler-txn`, `medulla-persistence`, `medulla-persistence-ops`, `medulla-server`, `medulla-server-store-tests`, `medulla-transaction`, `src`).

<details><summary>Every node that moves to `medulla-storage-layout` (20 nodes, 10,940 lines)</summary>

`recovery` 2,963, `physical` 2,667, `object` 1,460, `kernel` 848, `capability` 721, `owner::blob_shared` 467, `scoped` 412, `tables` 356, `owner::table_api` 234, `owner::row_key` 216, `owner::layout` 180, `codec` 98, `owner::identity` 61, `payload` 53, `owner::grant` 52, `owner::domain` 46, `owner` 43, `owner::handle` 40, `owner::branch_registry` 12, `owner::observe_startup` 11

</details>

#### 10. `medulla-numeric`: 20,122 lines

- Workspace layer depth 18; 31 crates depend on it, 1 as a dev-dependency.
- Proposed cut: move 8,135 lines to a new crate `medulla-numeric-business` (provisional name) that sits **below** `medulla-numeric` (`medulla-numeric` depends on it). `medulla-numeric` keeps its name, its `lib.rs` and the remaining 11,987 lines.
- Moves: `business` 3,773, `calibration` 1,002, `detkernel` 871, `series::streaming` 372, `series::matrix_profile` 303, `linalg` 280, `series` 245, `reductions` 236, `series::motif_tests` 201, `series::window` 163, `series::streaming_tests` 161, `series::stampi` 151, `series::stampi_tests` 86, `series::mass` 86, and 3 smaller.
- Stays: `evaluation` 2,790, `cluster` 1,941, `risk` 1,772, `py` 1,467, `series::state_space` 1,179, `series::kalman` 735, `random` 426, `series::kernel` 334, and 8 smaller.
- Public API `medulla-numeric-business` must expose to the upper crate (what the upper side imports today; make these `pub`): `error`, `detkernel`, `series`, `series::window`, `linalg`, `reductions`, `calibration`, `series::streaming`, `series::stampi`.
- Upward references to resolve first (1 module pairs; each is a reference from the lower crate to something that would stay in the upper one; move the item down, invert it through a trait, or move the using module to the other side): `detkernel` uses lib.rs items (x1).
- Blast radius: up to 61 import sites of the moved top-level modules outside the crate, in 22 crates (`medulla-ann`, `medulla-decision-stats`, `medulla-decision-stats-records`, `medulla-exec`, `medulla-finance`, `medulla-finance-market`, `medulla-finance-quant`, `medulla-graph-algos`, `medulla-handler-decide-admission`, `medulla-handler-graph`, ...).

<details><summary>Every node that moves to `medulla-numeric-business` (17 nodes, 8,135 lines)</summary>

`business` 3,773, `calibration` 1,002, `detkernel` 871, `series::streaming` 372, `series::matrix_profile` 303, `linalg` 280, `series` 245, `reductions` 236, `series::motif_tests` 201, `series::window` 163, `series::streaming_tests` 161, `series::stampi` 151, `series::stampi_tests` 86, `series::mass` 86, `series::distance` 77, `error` 65, `series::fft` 63

</details>

#### 11. `medulla-transaction`: 21,913 lines

- Workspace layer depth 19; 49 crates depend on it, 1 as a dev-dependency.
- Proposed cut: move 8,504 lines to a new crate `medulla-transaction-graft` (provisional name) that sits **below** `medulla-transaction` (`medulla-transaction` depends on it). `medulla-transaction` keeps its name, its `lib.rs` and the remaining 13,409 lines.
- Moves: `graft` 2,321, `participant` 1,483, `commit` 987, `tests::fault_restart` 587, `tests::replay` 571, `replay` 473, `tests` 451, `admitted` 355, `tests::confinement` 317, `tests::backup_replay` 232, `ledger` 186, `read` 175, `tests::recovery_binding` 147, `maintenance` 117, and 1 smaller.
- Stays: `tests::outbox` 2,384, `outbox::claim` 1,462, `tests::scope_group` 1,147, `tests::graft` 1,022, `kernel` 936, `outbox::index` 871, `outbox::cursor` 722, `tests::ledger` 586, and 19 smaller.
- Public API `medulla-transaction-graft` must expose to the upper crate (what the upper side imports today; make these `pub`): `tables`, `tests`, `admitted`, `graft`, `replay`, `ledger`, `read`, `commit`, `maintenance`.
- Upward references to resolve first (13 module pairs; each is a reference from the lower crate to something that would stay in the upper one; move the item down, invert it through a trait, or move the using module to the other side): `admitted` uses lib.rs items (x20); `tables` uses lib.rs items (x17); `graft` uses lib.rs items (x17); `commit` uses lib.rs items (x17); `ledger` uses lib.rs items (x10); `commit` uses `outbox` (x2); and 6 more.
- Blast radius: up to 3 import sites of the moved top-level modules outside the crate, in 2 crates (`medulla-ann-codes`, `medulla-store-apply-tests`).

<details><summary>Every node that moves to `medulla-transaction-graft` (15 nodes, 8,504 lines)</summary>

`graft` 2,321, `participant` 1,483, `commit` 987, `tests::fault_restart` 587, `tests::replay` 571, `replay` 473, `tests` 451, `admitted` 355, `tests::confinement` 317, `tests::backup_replay` 232, `ledger` 186, `read` 175, `tests::recovery_binding` 147, `maintenance` 117, `tables` 102

</details>

#### 12. `medulla-ann-codes`: 22,265 lines

- Workspace layer depth 21; 8 crates depend on it, 1 as a dev-dependency.
- Proposed cut: move 9,547 lines to a new crate `medulla-ann-codes-semantic-index-service` (provisional name) that sits **below** `medulla-ann-codes` (`medulla-ann-codes` depends on it). `medulla-ann-codes` keeps its name, its `lib.rs` and the remaining 12,718 lines.
- Moves: `semantic_index_service` 4,406, `semantic_ann_codes::stage` 821, `semantic_ann_codes::persist` 615, `semantic_ann_codes::reconciliation` 563, `semantic_ann_codes::promotion` 514, `semantic_ann_codes::tombstone` 483, `semantic_ann_codes::checkpoint` 436, `semantic_ann_codes::predecessor` 376, `semantic_ann_codes` 357, `semantic_ann_codes::reconciliation_codec` 287, `semantic_ann_codes::batch` 275, `semantic_ann_codes::semantic_source_reconciliation_machine` 181, `semantic_ann_codes::record` 127, `semantic_ann_codes::s6_inputs` 106.
- Stays: `semantic_ann_codes::tests` 4,098, `semantic_ann_codes::stage_pipeline_tests` 1,342, `semantic_ann_codes::stage_refusal_tests` 928, `semantic_ann_codes::write_door_tests` 907, `semantic_ann_codes::door` 718, `semantic_ann_codes::refresh` 558, `semantic_ann_codes::binding` 554, `semantic_ann_codes::completion` 515, and 14 smaller.
- Public API `medulla-ann-codes-semantic-index-service` must expose to the upper crate (what the upper side imports today; make these `pub`): `semantic_ann_codes`, `semantic_ann_codes::batch`, `semantic_ann_codes::reconciliation`, `semantic_ann_codes::stage`, `semantic_ann_codes::record`, `semantic_ann_codes::persist`, `semantic_ann_codes::predecessor`, `semantic_ann_codes::reconciliation_codec`, `semantic_ann_codes::tombstone`, `semantic_ann_codes::checkpoint`, and 2 more.
- Upward references to resolve first (7 module pairs; each is a reference from the lower crate to something that would stay in the upper one; move the item down, invert it through a trait, or move the using module to the other side): `semantic_ann_codes::reconciliation` uses lib.rs items (x17); `semantic_index_service` uses `test_scope_grant` (x2); `semantic_ann_codes::stage` uses lib.rs items (x8); `semantic_ann_codes` uses lib.rs items (x7); `semantic_ann_codes::batch` uses lib.rs items (x5); `semantic_index_service` uses lib.rs items (x2); and 1 more.
- Blast radius: up to 24 import sites of the moved top-level modules outside the crate, in 7 crates (`medulla-handler-jobs`, `medulla-handler-retrieve`, `medulla-rdf`, `medulla-server`, `medulla-server-graph`, `medulla-server-ops`, `medulla-server-served-handler-tests`).

<details><summary>Every node that moves to `medulla-ann-codes-semantic-index-service` (14 nodes, 9,547 lines)</summary>

`semantic_index_service` 4,406, `semantic_ann_codes::stage` 821, `semantic_ann_codes::persist` 615, `semantic_ann_codes::reconciliation` 563, `semantic_ann_codes::promotion` 514, `semantic_ann_codes::tombstone` 483, `semantic_ann_codes::checkpoint` 436, `semantic_ann_codes::predecessor` 376, `semantic_ann_codes` 357, `semantic_ann_codes::reconciliation_codec` 287, `semantic_ann_codes::batch` 275, `semantic_ann_codes::semantic_source_reconciliation_machine` 181, `semantic_ann_codes::record` 127, `semantic_ann_codes::s6_inputs` 106

</details>

#### 13. `medulla-graph-core`: 21,989 lines

- Workspace layer depth 21; 75 crates depend on it, 3 as a dev-dependency.
- Proposed cut: move 9,914 lines to a new crate `medulla-graph-core-schema-sources` (provisional name) that sits **above** `medulla-graph-core` (it depends on `medulla-graph-core`). `medulla-graph-core` keeps its name, its `lib.rs` and the remaining 12,075 lines.
- Moves: `graph::schema_sources` 2,324, `graph::snapshot` 738, `neighborhood` 517, `graph::txn_edges` 484, `graph::core_edge_queries` 358, `memory_snapshot` 353, `graph::analysis_support` 346, `graph::core_stream_enqueue` 343, `graph::core_expand` 341, `graph::core_index_changes` 280, `graph::core_broker_claim` 260, `graph::core_broker_reclaim` 238, `graph::core_decay` 237, `graph::core_path_queries` 236, and 20 smaller.
- Stays: `graph` 4,013, `index` 1,977, `rls` 642, `path_persist` 497, `graph::view` 460, `graph::txn_maintenance` 458, `graph::txn_memory` 356, `scene` 350, and 20 smaller.
- Public API `medulla-graph-core` must expose to the upper crate (what the upper side imports today; make these `pub`): `graph`, `index`, `broker_keys`, `scene`, `jsonpath`, `bloom`, `graph::view`, `path_persist`, `graph::txn_nodes`.
- Upward references to resolve first (11 module pairs; each is a reference from the lower crate to something that would stay in the upper one; move the item down, invert it through a trait, or move the using module to the other side): `test_threads` uses lib.rs items (x8); `graph` uses lib.rs items (x6); `graph` uses `rls_view_cache` (x1); `graph` uses `rls_projection_cache` (x1); `test_scope_grant` uses lib.rs items (x4); `path_persist` uses lib.rs items (x4); and 5 more.
- Blast radius: up to 725 import sites of the moved top-level modules outside the crate, in 78 crates (`benches`, `examples`, `medulla-compute`, `medulla-compute-assemble`, `medulla-core`, `medulla-cypher`, `medulla-edge-index`, `medulla-epistemic`, `medulla-exec`, `medulla-graph-algos`, ...).

<details><summary>Every node that moves to `medulla-graph-core-schema-sources` (34 nodes, 9,914 lines)</summary>

`graph::schema_sources` 2,324, `graph::snapshot` 738, `neighborhood` 517, `graph::txn_edges` 484, `graph::core_edge_queries` 358, `memory_snapshot` 353, `graph::analysis_support` 346, `graph::core_stream_enqueue` 343, `graph::core_expand` 341, `graph::core_index_changes` 280, `graph::core_broker_claim` 260, `graph::core_broker_reclaim` 238, `graph::core_decay` 237, `graph::core_path_queries` 236, `rls_projection_cache` 212, `graph::core_ledger` 199, `graph::txn_trajectory` 196, `graph::core_memory` 181, `graph::core_cache` 181, `graph::core_scene` 175, `graph::core_trajectory` 170, `graph::core_state` 164, `rls_view_cache` 162, `cold_tier` 162, `per_actor_cache` 158, `graph::core_ontology` 152, `graph::txn_scene` 143, `graph::core_helpers` 127, `graph::core_node_mutation` 95, `graph::core_index_property` 94, `graph::core_path_dirty` 91, `lib.rs` 76, `graph::core_neighborhood` 68, `graph::core_edge_lifecycle` 53

</details>

#### 14. `medulla-core`: 19,928 lines

- Workspace layer depth 23; 54 crates depend on it, 2 as a dev-dependency.
- Proposed cut: move 6,466 lines to a new crate `medulla-core-lifecycle` (provisional name) that sits **below** `medulla-core` (`medulla-core` depends on it). `medulla-core` keeps its name, its `lib.rs` and the remaining 13,462 lines.
- Moves: `lifecycle` 1,319, `ontology` 643, `process_import` 643, `dashboard` 553, `sensitive_scan` 449, `compute` 430, `process_compile` 381, `source_hierarchy` 380, `glossary` 371, `architecture_view` 368, `persist_lock` 210, `spec_folder` 206, `obligation_machine` 177, `ecosystem` 169, and 1 smaller.
- Stays: `broker` 3,379, `process_exchange` 2,753, `registry` 2,707, `durable_apply` 1,036, `architecture_exchange` 853, `quality` 376, `domain_pack` 317, `batch_apply` 288, and 10 smaller.
- The lower crate is imported by the upper only through the new manifest edge; no module path is shared (verify with the compiler).
- Upward references to resolve first (2 module pairs; each is a reference from the lower crate to something that would stay in the upper one; move the item down, invert it through a trait, or move the using module to the other side): `process_compile` uses lib.rs items (x1); `persist_lock` uses lib.rs items (x1).
- Blast radius: up to 58 import sites of the moved top-level modules outside the crate, in 28 crates (`benches`, `medulla-decision-plan`, `medulla-handler-admin-schema`, `medulla-handler-decide-ladder`, `medulla-handler-decide-family-tests`, `medulla-handler-decide-served-tests`, `medulla-handler-graph-gateway`, `medulla-handler-ingest`, `medulla-handler-ingest-repository`, `medulla-handler-ingest-source`, ...).

<details><summary>Every node that moves to `medulla-core-lifecycle` (15 nodes, 6,466 lines)</summary>

`lifecycle` 1,319, `ontology` 643, `process_import` 643, `dashboard` 553, `sensitive_scan` 449, `compute` 430, `process_compile` 381, `source_hierarchy` 380, `glossary` 371, `architecture_view` 368, `persist_lock` 210, `spec_folder` 206, `obligation_machine` 177, `ecosystem` 169, `approval_machine` 167

</details>

#### 15. `medulla-table-store`: 24,539 lines

- Workspace layer depth 24; 24 crates depend on it, 6 as a dev-dependency.
- Proposed cut: move 11,044 lines to a new crate `medulla-table-store-property-graph` (provisional name) that sits **below** `medulla-table-store` (`medulla-table-store` depends on it). `medulla-table-store` keeps its name, its `lib.rs` and the remaining 13,495 lines.
- Moves: `tables::property_graph` 3,604, `tables::store` 2,216, `tables::ann_authority` 1,680, `tables::embedding_binding` 1,163, `tables::matview_incremental` 1,083, `tables::column_advice` 474, `plan_scope` 353, `tables::matview` 281, `tables` 78, `tables::ann_plan` 71, `tables::index_plan` 41.
- Stays: `tables::store` 13,364, `tables::nearest` 75, `contract` 38, `lib.rs` 18.
- Public API `medulla-table-store-property-graph` must expose to the upper crate (what the upper side imports today; make these `pub`): `tables::property_graph`, `tables::matview_incremental`, `tables::matview`, `tables`, `tables::ann_plan`, `tables::column_advice`, `tables::index_plan`, `tables::ann_authority`.
- Upward references to resolve first (11 module pairs; each is a reference from the lower crate to something that would stay in the upper one; move the item down, invert it through a trait, or move the using module to the other side): `tables::store::source_batch` uses `tables::store` (x22); `tables::ann_authority` uses `tables::store` (x7); `tables::property_graph` uses lib.rs items (x23); `tables::matview` uses `tables::store` (x3); `tables::store::occ` uses `tables::store` (x2); `tables::property_graph` uses `tables::store` (x2); and 5 more.
- Blast radius: up to 96 import sites of the moved top-level modules outside the crate, in 26 crates (`benches`, `medulla-ann-codes`, `medulla-edge-index`, `medulla-handler-ingest-repository`, `medulla-handler-jobs`, `medulla-handler-query`, `medulla-handler-query-read`, `medulla-handler-retrieve`, `medulla-handler-sparql`, `medulla-handler-txn`, ...).

<details><summary>Every node that moves to `medulla-table-store-property-graph` (13 nodes, 11,044 lines)</summary>

`tables::property_graph` 3,604, `tables::store::source_batch` 1,792, `tables::ann_authority` 1,680, `tables::embedding_binding` 1,163, `tables::matview_incremental` 1,083, `tables::column_advice` 474, `tables::store::occ` 372, `plan_scope` 353, `tables::matview` 281, `tables` 78, `tables::ann_plan` 71, `tables::store::dev_scope_grant` 52, `tables::index_plan` 41

</details>

#### 16. `medulla-exec`: 24,514 lines

- Workspace layer depth 27; 32 crates depend on it, 32 as a dev-dependency.
- Proposed cut: move 11,088 lines to a new crate `medulla-exec-incremental` (provisional name) that sits **below** `medulla-exec` (`medulla-exec` depends on it). `medulla-exec` keeps its name, its `lib.rs` and the remaining 13,426 lines.
- Moves: `incremental` 1,646, `policy_mask` 1,419, `exec::topic` 1,363, `learned_cost` 952, `rowset` 785, `exec::vector_rank` 653, `exec::constraints` 598, `exec::evaluate` 528, `exec::evaluate_rule` 438, `pred_eval` 394, `dag` 390, `access_check` 337, `sql_text` 294, `exec::pred_sql` 264, and 8 smaller.
- Stays: `exec` 3,690, `exec::dispatch` 2,235, `optimizer` 1,553, `cost` 1,474, `exec::propagate_history` 574, `runtime` 545, `exec::company_context` 403, `exec::usage` 363, and 18 smaller.
- Public API `medulla-exec-incremental` must expose to the upper crate (what the upper side imports today; make these `pub`): `rowset`, `learned_cost`, `policy_mask`, `dag`, `budget`, `pred_eval`, `exec::tsscan`, `exec::derive`, `exec::evaluate`, `exec::evaluate_rule`.
- Upward references to resolve first (29 module pairs; each is a reference from the lower crate to something that would stay in the upper one; move the item down, invert it through a trait, or move the using module to the other side): `exec::vector_rank` uses `exec` (x3); `exec::evaluate_rule` uses `exec` (x3); `exec::topic` uses `exec` (x2); `exec::derive` uses `exec` (x2); `exec::constraints` uses `exec::expand` (x2); `exec::vector_rank` uses lib.rs items (x7); and 6 more.
- Blast radius: up to 235 import sites of the moved top-level modules outside the crate, in 32 crates (`benches`, `medulla-federation`, `medulla-graphql`, `medulla-handler-admin`, `medulla-handler-decide`, `medulla-handler-decide-ladder`, `medulla-handler-decide-learning`, `medulla-handler-decide-served-tests`, `medulla-handler-decide-stat-tests`, `medulla-handler-jobs`, ...).

<details><summary>Every node that moves to `medulla-exec-incremental` (22 nodes, 11,088 lines)</summary>

`incremental` 1,646, `policy_mask` 1,419, `exec::topic` 1,363, `learned_cost` 952, `rowset` 785, `exec::vector_rank` 653, `exec::constraints` 598, `exec::evaluate` 528, `exec::evaluate_rule` 438, `pred_eval` 394, `dag` 390, `access_check` 337, `sql_text` 294, `exec::pred_sql` 264, `exec::motif` 255, `budget` 216, `exec::tsscan` 153, `pushdown_plan` 101, `exec::reason` 87, `exec::skill` 84, `exec::derive` 78, `algebra` 53

</details>

#### 17. `medulla-federation`: 20,248 lines

- Workspace layer depth 29; 14 crates depend on it, 12 as a dev-dependency.
- Proposed cut: move 6,798 lines to a new crate `medulla-federation-foreign-sources` (provisional name) that sits **below** `medulla-federation` (`medulla-federation` depends on it). `medulla-federation` keeps its name, its `lib.rs` and the remaining 13,450 lines.
- Moves: `federation` 2,825, `federation_opt::capability` 690, `federation_ssrf` 536, `federation_opt::columns` 517, `federation_trino` 432, `federation_sql_tests` 294, `federation_registry_tests` 290, `federation_tests` 242, `federation_opt::accel` 181, `federation_opt::oq2` 168, `warehouse_foreign` 158, `federation_opt` 154, `clickhouse_foreign` 143, `sqlite_foreign` 116, and 1 smaller.
- Stays: `federation_opt::tests` 1,869, `federation_opt::plan_evolution` 1,217, `federation_opt::run` 1,149, `column_lineage` 691, `source_query_log` 500, `federation_opt::remote` 449, `federation_opt::sql` 424, `federation_opt::mcp` 411, and 31 smaller.
- Public API `medulla-federation-foreign-sources` must expose to the upper crate (what the upper side imports today; make these `pub`): `federation_opt`, `federation_opt::capability`, `federation`, `federation_opt::accel`, `test_guard`, `federation_ssrf`, `federation_opt::oq2`.
- Upward references to resolve first (6 module pairs; each is a reference from the lower crate to something that would stay in the upper one; move the item down, invert it through a trait, or move the using module to the other side): `federation` uses lib.rs items (x17); `federation_ssrf` uses lib.rs items (x7); `federation_opt::oq2` uses lib.rs items (x4); `federation_opt` uses lib.rs items (x3); `federation_trino` uses lib.rs items (x1); `federation_opt::columns` uses lib.rs items (x1).
- Blast radius: up to 65 import sites of the moved top-level modules outside the crate, in 15 crates (`benches`, `medulla-handler-admin`, `medulla-handler-jobs`, `medulla-handler-query-read`, `medulla-handler-sparql`, `medulla-nlq`, `medulla-plan`, `medulla-quantum-jobs`, `medulla-server`, `medulla-server-api`, ...).

<details><summary>Every node that moves to `medulla-federation-foreign-sources` (15 nodes, 6,798 lines)</summary>

`federation` 2,825, `federation_opt::capability` 690, `federation_ssrf` 536, `federation_opt::columns` 517, `federation_trino` 432, `federation_sql_tests` 294, `federation_registry_tests` 290, `federation_tests` 242, `federation_opt::accel` 181, `federation_opt::oq2` 168, `warehouse_foreign` 158, `federation_opt` 154, `clickhouse_foreign` 143, `sqlite_foreign` 116, `test_guard` 52

</details>

#### 18. `medulla-plan`: 23,749 lines

- Workspace layer depth 31; 35 crates depend on it, 1 as a dev-dependency.
- Proposed cut: move 10,329 lines to a new crate `medulla-plan-uql` (provisional name) that sits **below** `medulla-plan` (`medulla-plan` depends on it). `medulla-plan` keeps its name, its `lib.rs` and the remaining 13,420 lines.
- Moves: `uql` 3,939, `advanced_crossmodal_tests` 781, `tsdb_scan_tests` 770, `rules` 533, `cross_modal_seam_tests` 476, `sensor_fuse_tests` 460, `text_tests` 380, `vector_rank_tests` 377, `geo_tests` 362, `epistemic_tests` 350, `hierarchy_source` 251, `duckdb_foreign` 230, `stream_tests` 212, `derive_tests` 208, and 6 smaller.
- Stays: `retrieval_round` 1,351, `tests` 1,325, `context_bundle` 775, `corpus_retrieval` 727, `search_task` 711, `rerank` 640, `retrieval_feedback` 638, `code_context` 618, and 21 smaller.
- Public API `medulla-plan-uql` must expose to the upper crate (what the upper side imports today; make these `pub`): `hierarchy_source`, `uql`, `duckdb_foreign`.
- Upward references to resolve first (1 module pairs; each is a reference from the lower crate to something that would stay in the upper one; move the item down, invert it through a trait, or move the using module to the other side): `uql` uses lib.rs items (x1).
- Blast radius: up to 16 import sites of the moved top-level modules outside the crate, in 10 crates (`benches`, `medulla-graphql`, `medulla-handler-decide-served-tests`, `medulla-handler-decide-stat-tests`, `medulla-handler-graph-gateway`, `medulla-handler-query`, `medulla-handler-query-read`, `medulla-server`, `medulla-server-served-tests`, `tests`).

<details><summary>Every node that moves to `medulla-plan-uql` (20 nodes, 10,329 lines)</summary>

`uql` 3,939, `advanced_crossmodal_tests` 781, `tsdb_scan_tests` 770, `rules` 533, `cross_modal_seam_tests` 476, `sensor_fuse_tests` 460, `text_tests` 380, `vector_rank_tests` 377, `geo_tests` 362, `epistemic_tests` 350, `hierarchy_source` 251, `duckdb_foreign` 230, `stream_tests` 212, `derive_tests` 208, `probabilistic_tests` 188, `vector_reasoning_tests` 176, `embedder_tests` 169, `retrieval_clock` 167, `docjson_tests` 150, `sqlite_capture` 150

</details>

#### 19. `medulla-server-api`: 22,490 lines

- Workspace layer depth 33; 49 crates depend on it, 48 as a dev-dependency.
- Proposed cut: move 9,056 lines to a new crate `medulla-server-request-context` (provisional name) that sits **below** `medulla-server-api` (`medulla-server-api` depends on it). `medulla-server-api` keeps its name, its `lib.rs` and the remaining 13,434 lines.
- Moves: `knob_config` 1,765, `batch_compile::canonical` 1,257, `oidc` 1,108, `authority_context` 921, `carrier` 771, `mutation_batch` 767, `routed_write_coalescer` 591, `request_replay` 579, `batch_compile::terminal_outcome` 490, `http1` 265, `server_context` 187, `batch_compile` 103, `client_session` 98, `service_grant` 80, and 2 smaller.
- Stays: `api` 2,362, `batch_compile::compile` 2,152, `schema_compose` 1,649, `txn` 1,084, `handlers` 916, `icv_guard` 864, `state` 728, `batch_compile::digest` 554, and 16 smaller.
- Public API `medulla-server-request-context` must expose to the upper crate (what the upper side imports today; make these `pub`): `carrier`, `authority_context`, `batch_compile`, `mutation_batch`, `server_context`, `knob_config`, `batch_compile::canonical`, `routed_write_coalescer`, `identity_view`, `batch_compile::terminal_outcome`.
- Upward references to resolve first (9 module pairs; each is a reference from the lower crate to something that would stay in the upper one; move the item down, invert it through a trait, or move the using module to the other side): `request_replay` uses lib.rs items (x5); `oidc` uses `api` (x1); `authority_context` uses `api` (x1); `knob_config` uses lib.rs items (x3); `mutation_batch` uses lib.rs items (x2); `routed_write_coalescer` uses lib.rs items (x1); and 3 more.
- Blast radius: up to 803 import sites of the moved top-level modules outside the crate, in 50 crates (`benches`, `medulla-handler-admin`, `medulla-handler-admin-schema`, `medulla-handler-compute`, `medulla-handler-decide`, `medulla-handler-decide-ladder`, `medulla-handler-decide-family-tests`, `medulla-handler-decide-learning`, `medulla-handler-decide-admission`, `medulla-handler-decide-served-tests`, ...).

<details><summary>Every node that moves to `medulla-server-request-context` (16 nodes, 9,056 lines)</summary>

`knob_config` 1,765, `batch_compile::canonical` 1,257, `oidc` 1,108, `authority_context` 921, `carrier` 771, `mutation_batch` 767, `routed_write_coalescer` 591, `request_replay` 579, `batch_compile::terminal_outcome` 490, `http1` 265, `server_context` 187, `batch_compile` 103, `client_session` 98, `service_grant` 80, `identity_view` 69, `outbox_operator` 5

</details>

#### 20. `medulla-persistence`: 23,195 lines

- Workspace layer depth 37; 32 crates depend on it, 30 as a dev-dependency.
- Proposed cut: move 9,695 lines to a new crate `medulla-persistence-auxiliary-stores` (provisional name) that sits **below** `medulla-persistence` (`medulla-persistence` depends on it). `medulla-persistence` keeps its name, its `lib.rs` and the remaining 13,500 lines.
- Moves: `object_store_backend` 1,870, `branch_registry_store` 1,289, `cost` 1,264, `redb_backend` 831, `node_info_store` 770, `cold_offload` 743, `redb_backend::xshard_certificate` 466, `redb_backend::work_item_read` 380, `tenant_catalog` 370, `redb_backend::backend_load` 321, `redb_backend::backend_open` 309, `read_through` 307, `redb_backend::timeseries` 250, `cluster_hierarchy_store` 200, and 3 smaller.
- Stays: `online_reshard` 2,223, `shard_migrate` 1,760, `backup` 1,047, `durable_stores` 891, `redb_backend::writer_commands` 821, `redb_backend::commands` 609, `redb_backend::shard_writer` 568, `redb_backend::writer_thread` 528, and 30 smaller.
- Public API `medulla-persistence-auxiliary-stores` must expose to the upper crate (what the upper side imports today; make these `pub`): `redb_backend`, `redb_backend::xshard_certificate`, `tenant_catalog`, `node_info_store`, `branch_registry_store`.
- Upward references to resolve first (7 module pairs; each is a reference from the lower crate to something that would stay in the upper one; move the item down, invert it through a trait, or move the using module to the other side): `redb_backend` uses lib.rs items (x4); `object_store_backend` uses lib.rs items (x4); `node_info_store` uses lib.rs items (x3); `tenant_catalog` uses lib.rs items (x2); `read_through` uses lib.rs items (x2); `cluster_hierarchy_store` uses lib.rs items (x1); and 1 more.
- Blast radius: up to 165 import sites of the moved top-level modules outside the crate, in 31 crates (`benches`, `medulla-handler-admin`, `medulla-handler-admin-schema`, `medulla-handler-decide`, `medulla-handler-decide-family-tests`, `medulla-handler-decide-served-tests`, `medulla-handler-decide-stat-tests`, `medulla-handler-graph`, `medulla-handler-ingest-repository`, `medulla-handler-jobs`, ...).

<details><summary>Every node that moves to `medulla-persistence-auxiliary-stores` (17 nodes, 9,695 lines)</summary>

`object_store_backend` 1,870, `branch_registry_store` 1,289, `cost` 1,264, `redb_backend` 831, `node_info_store` 770, `cold_offload` 743, `redb_backend::xshard_certificate` 466, `redb_backend::work_item_read` 380, `tenant_catalog` 370, `redb_backend::backend_load` 321, `redb_backend::backend_open` 309, `read_through` 307, `redb_backend::timeseries` 250, `cluster_hierarchy_store` 200, `redb_backend::backend_object_root` 134, `redb_backend::scrub_api_tests` 124, `redb_backend::backend_archive` 67

</details>

#### 21. `medulla-persistence-records`: 23,679 lines

- Workspace layer depth 38; 25 crates depend on it, 23 as a dev-dependency.
- Proposed cut: move 11,006 lines to a new crate `medulla-persistence-records-decision-record` (provisional name) that sits **above** `medulla-persistence-records` (it depends on `medulla-persistence-records`). `medulla-persistence-records` keeps its name, its `lib.rs` and the remaining 12,673 lines.
- Moves: `decision_record` 2,338, `usage_ledger` 1,344, `connector_pack::projection` 993, `write_back` 887, `connector_pack::catalog_authority` 633, `agent_library::replay` 585, `agent_library::write` 543, `connector_pack::descriptor` 434, `agent_library::admission` 418, `connector_pack::approval` 355, `connector_pack::projection_retry` 342, `concept_lineage` 336, `agent_library::reward` 197, `connector_pack::declaration` 194, and 10 smaller.
- Stays: `agent_component` 2,239, `agent_library` 2,088, `agent_graph` 1,471, `agent_revision` 1,317, `agent_template` 1,199, `connector_pack` 906, `agent_pin_resolution` 566, `decision_jobs` 520, and 12 smaller.
- Public API `medulla-persistence-records` must expose to the upper crate (what the upper side imports today; make these `pub`): `agent_library`, `agent_revision`, `agent_fixtures`, `connector_pack::undecodable`, `connector_pack::admitted`, `agent_component`, `connector_pack`, `agent_row`, `agent_graph`, `agent_pin_resolution`, and 2 more.
- Upward references to resolve first (16 module pairs; each is a reference from the lower crate to something that would stay in the upper one; move the item down, invert it through a trait, or move the using module to the other side): `agent_revision` uses lib.rs items (x61); `agent_library` uses lib.rs items (x28); `agent_component` uses lib.rs items (x13); `agent_pin_resolution` uses lib.rs items (x9); `connector_pack` uses lib.rs items (x6); `agent_revision` uses `agent_library::admission` (x1); and 6 more.
- Blast radius: up to 206 import sites of the moved top-level modules outside the crate, in 26 crates (`medulla-handler-admin`, `medulla-handler-admin-schema`, `medulla-handler-decide`, `medulla-handler-decide-ladder`, `medulla-handler-decide-family-tests`, `medulla-handler-decide-learning`, `medulla-handler-decide-admission`, `medulla-handler-decide-served-tests`, `medulla-handler-decide-stat-tests`, `medulla-handler-graph`, ...).

<details><summary>Every node that moves to `medulla-persistence-records-decision-record` (24 nodes, 11,006 lines)</summary>

`decision_record` 2,338, `usage_ledger` 1,344, `connector_pack::projection` 993, `write_back` 887, `connector_pack::catalog_authority` 633, `agent_library::replay` 585, `agent_library::write` 543, `connector_pack::descriptor` 434, `agent_library::admission` 418, `connector_pack::approval` 355, `connector_pack::projection_retry` 342, `concept_lineage` 336, `agent_library::reward` 197, `connector_pack::declaration` 194, `guardrail_rule` 188, `agent_library::admission_tests` 179, `agent_library::receipt` 177, `agent_library::batch` 176, `agent_library::skill_admission` 172, `agent_library::open_tests` 155, `connector_pack::conformance` 125, `agent_library::list` 108, `fleet_components` 69, `lib.rs` 58

</details>

#### 22. `medulla-handler-decide-ladder`: 17,712 lines

- Workspace layer depth 39; 9 crates depend on it, 3 as a dev-dependency.
- Proposed cut: move 8,850 lines to a new crate `medulla-handler-decide-base-candidates` (provisional name) that sits **above** `medulla-handler-decide-ladder` (it depends on `medulla-handler-decide-ladder`). `medulla-handler-decide-ladder` keeps its name, its `lib.rs` and the remaining 8,862 lines.
- Moves: `decide::family` 3,670, `decide::candidates` 736, `decide::stat_promotion` 597, `decide::stat_tool_subset` 478, `decide::stat_harness_contrast` 431, `decide::features` 410, `decide::tool_index` 342, `decide::stat_skill_ablation` 321, `decide::stat_generation` 306, `decide::stat_thought_search` 275, `decide::stat_pointer` 219, `decide::stat_model_capacity` 184, `decide::safety_stage` 160, `decide::shape` 159, and 7 smaller.
- Stays: `decide::stat_log` 1,081, `decide::run_record` 785, `decide::drift_registry` 589, `decide::stat_executor` 513, `decide::stat_usage_guidance` 457, `decide::stat_retention` 364, `decide::stat_placement` 357, `decide::telemetry` 335, and 27 smaller.
- Public API `medulla-handler-decide-ladder` must expose to the upper crate (what the upper side imports today; make these `pub`): `decide::stat_executor`, `decide`, `decide::stat_support`, `decide::stat_vectors`, `decide::stat_placement`, `decide::stat_placement_plan`, `decide::stat_harness_adoption`, `decide::stat_log_reader`, `decide::stat_skill_tier`, `decide::stat_proposals`, and 3 more.
- Upward references to resolve first (4 module pairs; each is a reference from the lower crate to something that would stay in the upper one; move the item down, invert it through a trait, or move the using module to the other side): `decide::stat_recommend` uses `decide::family` (x1); `decide::topology_schema` uses lib.rs items (x3); `decide::served_adapter` uses lib.rs items (x1); `decide::assemble_shield` uses lib.rs items (x1).
- Blast radius: up to 229 import sites of the moved top-level modules outside the crate, in 10 crates (`medulla-handler-decide`, `medulla-handler-decide-family-tests`, `medulla-handler-decide-learning`, `medulla-handler-decide-admission`, `medulla-handler-decide-served-tests`, `medulla-handler-decide-stat-tests`, `medulla-server`, `medulla-server-router`, `medulla-server-served-handler-tests`, `tests`).

<details><summary>Every node that moves to `medulla-handler-decide-base-candidates` (21 nodes, 8,850 lines)</summary>

`decide::family` 3,670, `decide::candidates` 736, `decide::stat_promotion` 597, `decide::stat_tool_subset` 478, `decide::stat_harness_contrast` 431, `decide::features` 410, `decide::tool_index` 342, `decide::stat_skill_ablation` 321, `decide::stat_generation` 306, `decide::stat_thought_search` 275, `decide::stat_pointer` 219, `decide::stat_model_capacity` 184, `decide::safety_stage` 160, `decide::shape` 159, `solve` 148, `decide::stat_capability_outcome` 125, `decide::stat_classes` 103, `decide::connector_points` 78, `decide::commit` 67, `decide::planned_write` 22, `lib.rs` 19

</details>

#### 23. `medulla-raft`: 17,796 lines

- Workspace layer depth 40; 13 crates depend on it, 14 as a dev-dependency.
- Proposed cut: move 5,239 lines to a new crate `medulla-raft-membership` (provisional name) that sits **below** `medulla-raft` (`medulla-raft` depends on it). `medulla-raft` keeps its name, its `lib.rs` and the remaining 12,557 lines.
- Moves: `raft::store` 2,990, `raft::membership_shrink` 1,425, `raft` 824.
- Stays: `raft::multi` 2,585, `raft::placement` 2,303, `raft::command` 2,191, `raft::network` 1,785, `raft::xread` 1,057, `raft::modality` 940, `raft::reshard` 696, `raft::config` 670, and 2 smaller.
- Public API `medulla-raft-membership` must expose to the upper crate (what the upper side imports today; make these `pub`): `raft`, `raft::membership_shrink`, `raft::store`.
- Upward references to resolve first (2 module pairs; each is a reference from the lower crate to something that would stay in the upper one; move the item down, invert it through a trait, or move the using module to the other side): `raft::store` uses `raft::network` (x1); `raft` uses lib.rs items (x2).
- Blast radius: up to 52 import sites of the moved top-level modules outside the crate, in 15 crates (`medulla-handler-admin-schema`, `medulla-handler-graph`, `medulla-handler-ingest-repository`, `medulla-handler-jobs`, `medulla-handler-txn`, `medulla-raft-xshard`, `medulla-rdf`, `medulla-server-cluster-tests`, `medulla-server-consensus`, `medulla-server-graph`, ...).

<details><summary>Every node that moves to `medulla-raft-membership` (3 nodes, 5,239 lines)</summary>

`raft::store` 2,990, `raft::membership_shrink` 1,425, `raft` 824

</details>

#### 24. `medulla-handler-query-read`: 16,997 lines

- Workspace layer depth 40; 8 crates depend on it, 7 as a dev-dependency.
- Proposed cut: move 6,855 lines to a new crate `medulla-handler-query-sql` (provisional name) that sits **below** `medulla-handler-query-read` (`medulla-handler-query-read` depends on it). `medulla-handler-query-read` keeps its name, its `lib.rs` and the remaining 10,142 lines.
- Moves: `query::explain_handlers` 740, `query::explain_wire_b` 673, `query::run_trace_export` 599, `query::sql_catalog` 571, `query::code_map` 537, `query::document_encoding` 524, `query::graphql` 391, `query::column_lineage` 386, `query::foreign_watermarks` 291, `query` 268, `query::standards` 264, `query::source_coverage` 259, `query::segment_filter` 233, `query::corpus_retrieve` 222, and 6 smaller.
- Stays: `query::planning` 2,091, `query::explain_wire_a` 847, `query::sql_read` 837, `query::sql_dispatch` 758, `nl` 692, `query::code_context` 566, `query::harness_metrics` 535, `query::spec_intelligence` 462, and 17 smaller.
- Public API `medulla-handler-query-sql` must expose to the upper crate (what the upper side imports today; make these `pub`): `query`, `query::code_map`, `query::column_lineage`, `query::segment_filter`.
- Upward references: none found by the static scan. This is a clean cut.
- Blast radius: up to 19 import sites of the moved top-level modules outside the crate, in 7 crates (`medulla-handler-mining`, `medulla-handler-query`, `medulla-server`, `medulla-server-auth`, `medulla-server-graph`, `medulla-server-router-arms`, `medulla-server-served-tests`).

<details><summary>Every node that moves to `medulla-handler-query-sql` (20 nodes, 6,855 lines)</summary>

`query::explain_handlers` 740, `query::explain_wire_b` 673, `query::run_trace_export` 599, `query::sql_catalog` 571, `query::code_map` 537, `query::document_encoding` 524, `query::graphql` 391, `query::column_lineage` 386, `query::foreign_watermarks` 291, `query` 268, `query::standards` 264, `query::source_coverage` 259, `query::segment_filter` 233, `query::corpus_retrieve` 222, `query::projection` 193, `query::run_metrics` 153, `query::entity_link` 149, `query::schema_projections` 141, `query::sql_matview` 138, `query::foreign_leg` 123

</details>

#### 25. `medulla-handler-jobs`: 22,745 lines

- Workspace layer depth 41; 9 crates depend on it, 0 as a dev-dependency.
- Proposed cut: move 9,526 lines to a new crate `medulla-handler-jobs-workers` (provisional name) that sits **below** `medulla-handler-jobs` (`medulla-handler-jobs` depends on it). `medulla-handler-jobs` keeps its name, its `lib.rs` and the remaining 13,219 lines.
- Moves: `jobs::executor_quality` 1,290, `jobs` 1,187, `task_queue` 1,040, `jobs::executor_profile` 1,031, `mutation_outbox` 777, `jobs::program_validation` 590, `native_write_authority` 356, `jobs::executor_claim` 329, `jobs::executor_program` 304, `jobs::executor_analytical` 268, `jobs::score_source` 246, `worker_admission` 224, `jobs::worker_validation` 221, `worker_registry` 221, and 13 smaller.
- Stays: `delegation` 1,719, `jobs::schedule_tick` 1,420, `work_item` 1,274, `jobs::graph_tests` 1,000, `work_item_tests` 815, `jobs::publication` 774, `jobs::submit` 763, `jobs::results_program` 588, and 19 smaller.
- Public API `medulla-handler-jobs-workers` must expose to the upper crate (what the upper side imports today; make these `pub`): `jobs`, `jobs::prelude_jobs`, `jobs::prelude_std`, `jobs::prelude_server`, `native_write_authority`, `task_queue`, `jobs::score_source`, `jobs::executor_claim`, `jobs::helpers`, `scheduler_config`, and 1 more.
- Upward references to resolve first (4 module pairs; each is a reference from the lower crate to something that would stay in the upper one; move the item down, invert it through a trait, or move the using module to the other side): `jobs` uses lib.rs items (x3); `task_queue` uses lib.rs items (x2); `quality_rule` uses lib.rs items (x1); `native_write_authority` uses lib.rs items (x1).
- Blast radius: up to 41 import sites of the moved top-level modules outside the crate, in 13 crates (`benches`, `medulla-capabilities`, `medulla-handler-ingest`, `medulla-server`, `medulla-server-api`, `medulla-server-auth`, `medulla-server-consensus`, `medulla-server-graph`, `medulla-server-mutation`, `medulla-server-router`, ...).

<details><summary>Every node that moves to `medulla-handler-jobs-workers` (27 nodes, 9,526 lines)</summary>

`jobs::executor_quality` 1,290, `jobs` 1,187, `task_queue` 1,040, `jobs::executor_profile` 1,031, `mutation_outbox` 777, `jobs::program_validation` 590, `native_write_authority` 356, `jobs::executor_claim` 329, `jobs::executor_program` 304, `jobs::executor_analytical` 268, `jobs::score_source` 246, `worker_admission` 224, `jobs::worker_validation` 221, `worker_registry` 221, `scheduler_config` 218, `development_lane` 194, `jobs::executor_usage_cluster` 175, `bundle_import_recovery` 162, `jobs::sensitive_claims` 157, `quality_rule` 153, `jobs::data_plane_write` 118, `jobs::dataset_profile` 93, `jobs::helpers` 79, `jobs::downtime_complete` 56, `jobs::prelude_server` 15, `jobs::prelude_jobs` 13, `jobs::prelude_std` 9

</details>

#### 26. `medulla-handler-admin-schema`: 21,801 lines

- Workspace layer depth 41; 6 crates depend on it, 5 as a dev-dependency.
- Proposed cut: move 10,125 lines to a new crate `medulla-handler-admin-schema-agent-library-projection` (provisional name) that sits **above** `medulla-handler-admin-schema` (it depends on `medulla-handler-admin-schema`). `medulla-handler-admin-schema` keeps its name, its `lib.rs` and the remaining 11,676 lines.
- Moves: `admin::connector_pack` 2,716, `agent_library_projection` 1,562, `admin::agent` 1,279, `namespace_migration` 1,190, `knowledge_bundle` 975, `admin::component_content` 589, `admin::introspect` 570, `admin::skill_admission` 207, `admin::skill_source_edit` 185, `admin::backup` 178, `admin` 146, `admin::ownership` 136, `admin::prompt_receipt` 130, `admin::concept_lineage` 107, and 3 smaller.
- Stays: `admin::connector_pack` 7,046, `graph_schema` 3,964, `admin::saga` 197, `connector_pack_projection` 160, `raft_admin` 124, `admin::describe_contract` 105, `admin::package_validation` 80.
- Public API `medulla-handler-admin-schema` must expose to the upper crate (what the upper side imports today; make these `pub`): `admin::connector_pack::import::validation`, `admin::connector_pack::seed`, `admin::connector_pack::import`, `admin::connector_pack::import::vocabulary`, `admin::connector_pack::contract_diff`, `admin::connector_pack::import::front_matter`, `admin::connector_pack::import::desired`, `graph_schema`, `admin::connector_pack::import::json`, `admin::connector_pack::import::crosswalk`, and 1 more.
- Upward references: none found by the static scan. This is a clean cut.
- Blast radius: up to 24 import sites of the moved top-level modules outside the crate, in 8 crates (`medulla-handler-admin`, `medulla-server`, `medulla-server-auth`, `medulla-server-router`, `medulla-server-router-arms`, `medulla-server-served-tests`, `medulla-server-store-tests`, `src`).

<details><summary>Every node that moves to `medulla-handler-admin-schema-agent-library-projection` (22 nodes, 10,125 lines)</summary>

`agent_library_projection` 1,562, `admin::agent` 1,279, `namespace_migration` 1,190, `knowledge_bundle` 975, `admin::connector_pack::import::planning` 842, `admin::connector_pack::import::release` 819, `admin::connector_pack::import::skill_graph` 634, `admin::component_content` 589, `admin::introspect` 570, `admin::skill_admission` 207, `admin::connector_pack::import::seed_entries` 195, `admin::skill_source_edit` 185, `admin::backup` 178, `admin` 146, `admin::ownership` 136, `admin::prompt_receipt` 130, `admin::connector_pack::import::modality_tests` 122, `admin::concept_lineage` 107, `admin::connector_pack::import::external_schema` 104, `admin::workflow_registry` 75, `admin::profile` 43, `lib.rs` 37

</details>

#### 27. `medulla-handler-graph-gateway`: 23,874 lines

- Workspace layer depth 42; 9 crates depend on it, 4 as a dev-dependency.
- Proposed cut: move 10,594 lines to a new crate `medulla-handler-graph-operations` (provisional name) that sits **below** `medulla-handler-graph-gateway` (`medulla-handler-graph-gateway` depends on it). `medulla-handler-graph-gateway` keeps its name, its `lib.rs` and the remaining 13,280 lines.
- Moves: `graph_ops::gateway_graph` 1,919, `harness_admission` 1,587, `graph_ops::semantic` 999, `graph_ops::finance_performance` 695, `graph_ops::finance_accounting` 687, `graph_ops::process_compile` 584, `graph_ops::assistant_profile` 566, `graph_ops::domain_pack` 468, `graph_ops::discover_plan` 454, `graph_ops::policy_source` 401, `graph_ops::retrieval_feedback` 353, `graph_ops::discover_quality` 351, `graph_ops::finance_order_limit_check` 288, `graph_ops::run_failure_defect` 206, and 8 smaller.
- Stays: `pipeline` 1,859, `graph_ops::memory_surface` 1,796, `graph_ops::gateway_graph_routes` 1,119, `graph_ops::finance_order_proposal` 865, `graph_ops::participant_surface` 745, `graph_ops::finance_records` 733, `graph_ops::retention_cleanup` 667, `graph_ops::memory_snapshot` 647, and 20 smaller.
- Public API `medulla-handler-graph-operations` must expose to the upper crate (what the upper side imports today; make these `pub`): `graph_ops`, `graph_ops::gateway_graph`, `graph_ops::ops_context`, `graph_ops::finance_order_limit_check`, `graph_ops::process_compile`, `graph_ops::assistant_profile`, `harness_admission`, `graph_ops::run_failure_defect`, `graph_ops::finance_alerts`, `graph_ops::policy_source`.
- Upward references to resolve first (2 module pairs; each is a reference from the lower crate to something that would stay in the upper one; move the item down, invert it through a trait, or move the using module to the other side): `harness_admission` uses lib.rs items (x10); `graph_ops::assistant_profile` uses `graph_ops::gateway` (x1).
- Blast radius: up to 45 import sites of the moved top-level modules outside the crate, in 12 crates (`benches`, `medulla-handler-decide`, `medulla-handler-decide-family-tests`, `medulla-handler-decide-admission`, `medulla-handler-decide-served-tests`, `medulla-handler-graph`, `medulla-server`, `medulla-server-graph`, `medulla-server-router`, `medulla-server-router-arms`, ...).

<details><summary>Every node that moves to `medulla-handler-graph-operations` (22 nodes, 10,594 lines)</summary>

`graph_ops::gateway_graph` 1,919, `harness_admission` 1,587, `graph_ops::semantic` 999, `graph_ops::finance_performance` 695, `graph_ops::finance_accounting` 687, `graph_ops::process_compile` 584, `graph_ops::assistant_profile` 566, `graph_ops::domain_pack` 468, `graph_ops::discover_plan` 454, `graph_ops::policy_source` 401, `graph_ops::retrieval_feedback` 353, `graph_ops::discover_quality` 351, `graph_ops::finance_order_limit_check` 288, `graph_ops::run_failure_defect` 206, `graph_ops::architecture_exchange` 205, `graph_ops::discover_seed_tests` 202, `graph_ops::finance_alerts` 170, `graph_ops::discover_generation_tests` 128, `graph_ops` 124, `graph_ops::argument_map` 119, `graph_ops::harness_session` 68, `graph_ops::ops_context` 20

</details>

#### 28. `medulla-handler-ingest`: 21,950 lines

- Workspace layer depth 42; 5 crates depend on it, 7 as a dev-dependency.
- Proposed cut: move 8,473 lines to a new crate `medulla-handler-ingest-documents` (provisional name) that sits **below** `medulla-handler-ingest` (`medulla-handler-ingest` depends on it). `medulla-handler-ingest` keeps its name, its `lib.rs` and the remaining 13,477 lines.
- Moves: `source_ingestion` 5,452, `source_ingestion::transcript` 1,062, `source_ingestion::sweep` 896, `source_ingestion::quality` 513, `source_ingestion::proposals` 320, `source_ingestion::media_tag` 143, `document_delete` 87.
- Stays: `source_ingestion::spec_projection` 3,564, `source_changeset` 2,590, `source_ingestion::documents` 1,452, `web_ingest` 1,296, `meeting_transcript` 917, `ingest_readback` 513, `paper_ingest` 499, `data_prep_declaration` 483, and 9 smaller.
- Public API `medulla-handler-ingest-documents` must expose to the upper crate (what the upper side imports today; make these `pub`): `source_ingestion`.
- Upward references to resolve first (3 module pairs; each is a reference from the lower crate to something that would stay in the upper one; move the item down, invert it through a trait, or move the using module to the other side): `source_ingestion` uses lib.rs items (x8); `source_ingestion` uses `paper_ingest` (x1); `source_ingestion::sweep` uses lib.rs items (x1).
- Blast radius: up to 13 import sites of the moved top-level modules outside the crate, in 8 crates (`benches`, `medulla-handler-admin`, `medulla-rdf`, `medulla-server-graph`, `medulla-server-router-arms`, `medulla-server-served-handler-tests`, `src`, `tests`).

<details><summary>Every node that moves to `medulla-handler-ingest-documents` (7 nodes, 8,473 lines)</summary>

`source_ingestion` 5,452, `source_ingestion::transcript` 1,062, `source_ingestion::sweep` 896, `source_ingestion::quality` 513, `source_ingestion::proposals` 320, `source_ingestion::media_tag` 143, `document_delete` 87

</details>

#### 29. `medulla-handler-admin`: 19,622 lines

- Workspace layer depth 42; 5 crates depend on it, 5 as a dev-dependency.
- Proposed cut: move 8,436 lines to a new crate `medulla-handler-admin-boot-maintenance` (provisional name) that sits **below** `medulla-handler-admin` (`medulla-handler-admin` depends on it). `medulla-handler-admin` keeps its name, its `lib.rs` and the remaining 11,186 lines.
- Moves: `admin::connector_pack` 7,859, `boot_maintenance` 254, `admin::package_validation_tests` 246, `admin::workflow_registry_tests` 60, `admin` 17.
- Stays: `admin::connector_pack` 4,807, `graph_schema` 4,172, `connector_pack_projection` 1,416, `admin::cluster` 556, `admin::component_content_tests` 209, `lib.rs` 26.
- Public API `medulla-handler-admin-boot-maintenance` must expose to the upper crate (what the upper side imports today; make these `pub`): `admin::connector_pack::tests`, `admin::connector_pack`, `admin::connector_pack::tests::sync_harness`.
- Upward references to resolve first (1 module pairs; each is a reference from the lower crate to something that would stay in the upper one; move the item down, invert it through a trait, or move the using module to the other side): `admin::connector_pack` uses lib.rs items (x2).
- Blast radius: up to 8 import sites of the moved top-level modules outside the crate, in 7 crates (`medulla-persistence`, `medulla-server`, `medulla-server-mutation`, `medulla-server-router`, `medulla-server-served-handler-tests`, `medulla-server-served-tests`, `src`).

<details><summary>Every node that moves to `medulla-handler-admin-boot-maintenance` (20 nodes, 8,436 lines)</summary>

`admin::connector_pack::tests::source_approval` 1,760, `admin::connector_pack::tests::admin` 897, `admin::connector_pack::tests` 826, `admin::connector_pack::tests::storage_acceptance` 747, `admin::connector_pack::tests::content_model` 746, `admin::connector_pack` 564, `admin::connector_pack::tests::source_sync` 534, `admin::connector_pack::tests::sync_harness` 373, `admin::connector_pack::tests::scale` 345, `admin::connector_pack::tests::pack_source` 338, `boot_maintenance` 254, `admin::package_validation_tests` 246, `admin::connector_pack::tests::concept_lineage` 174, `admin::connector_pack::tests::external_schema` 133, `admin::connector_pack::tests::sql_columns` 122, `admin::connector_pack::release_approval` 113, `admin::connector_pack::self_served_catalog` 98, `admin::connector_pack::tests::embedding_set` 89, `admin::workflow_registry_tests` 60, `admin` 17

</details>

#### 30. `medulla-handler-decide-admission`: 16,676 lines

- Workspace layer depth 43; 6 crates depend on it, 1 as a dev-dependency.
- Proposed cut: move 6,604 lines to a new crate `medulla-handler-decide-policy` (provisional name) that sits **below** `medulla-handler-decide-admission` (`medulla-handler-decide-admission` depends on it). `medulla-handler-decide-admission` keeps its name, its `lib.rs` and the remaining 10,072 lines.
- Moves: `decide::family` 3,363, `decide::policy_activation` 863, `decide::stat_task_plan` 859, `decide::stat_generation_cycle` 442, `decide::stat_reputation` 433, `decide::stat_generation_space` 193, `decide::steps_read` 169, `decide::stat_retrieval` 159, `decide::stat_generation_hi` 70, `decide` 46, `decide::stat_view_lo` 7.
- Stays: `decide::family` 8,055, `decide::assemble` 671, `decide::stat_writeback` 495, `decide::stat_decision_reads` 493, `decide::definitions_read` 238, `decide::stat_topology` 105, `lib.rs` 15.
- Public API `medulla-handler-decide-policy` must expose to the upper crate (what the upper side imports today; make these `pub`): `decide`, `decide::steps_read`, `decide::stat_task_plan`.
- Upward references: none found by the static scan. This is a clean cut.
- Blast radius: up to 31 import sites of the moved top-level modules outside the crate, in 6 crates (`medulla-handler-decide`, `medulla-handler-decide-family-tests`, `medulla-handler-decide-learning`, `medulla-handler-decide-served-tests`, `medulla-handler-decide-stat-tests`, `medulla-server-router`).

<details><summary>Every node that moves to `medulla-handler-decide-policy` (29 nodes, 6,604 lines)</summary>

`decide::policy_activation` 863, `decide::stat_task_plan` 859, `decide::stat_generation_cycle` 442, `decide::stat_reputation` 433, `decide::family::held_item_admission` 307, `decide::family::runtime_quota` 288, `decide::family::probe_verdict` 283, `decide::family::resolve_conflict` 215, `decide::family::trajectory_ladder` 212, `decide::family::recruit` 201, `decide::stat_generation_space` 193, `decide::family::autonomy` 188, `decide::family::analyst_synthesis` 177, `decide::family::insight_selection` 176, `decide::family::branch_outcome` 173, `decide::steps_read` 169, `decide::stat_retrieval` 159, `decide::family::step_verification` 146, `decide::family::answer_ranking` 144, `decide::family::population_drift` 141, `decide::family::context_replacement` 141, `decide::family::reward_decomposition` 138, `decide::family::fanout_width` 134, `decide::family::serving_technique` 111, `decide::family::task_plan` 94, `decide::family::capacity_proposal` 94, `decide::stat_generation_hi` 70, `decide` 46, `decide::stat_view_lo` 7

</details>

#### 31. `medulla-server-graph`: 20,054 lines

- Workspace layer depth 44; 6 crates depend on it, 6 as a dev-dependency.
- Proposed cut: move 8,784 lines to a new crate `medulla-server-graph-graph-pipeline` (provisional name) that sits **above** `medulla-server-graph` (it depends on `medulla-server-graph`). `medulla-server-graph` keeps its name, its `lib.rs` and the remaining 11,270 lines.
- Moves: `dispatch::graph_pipeline` 7,367, `dispatch::changeset_lifecycle` 546, `semantic_activation` 507, `dispatch::change_envelope_draft` 330, `lib.rs` 30, `handlers` 4.
- Stays: `dispatch::graph_pipeline` 3,344, `dispatch::change_envelope` 1,748, `dispatch::policy_evolution` 1,335, `dispatch::sparql_update` 1,105, `dispatch::stewardship` 1,061, `dispatch::glossary` 736, `dispatch::request_boundary` 697, `dispatch::shared` 547, and 4 smaller.
- Public API `medulla-server-graph` must expose to the upper crate (what the upper side imports today; make these `pub`): `dispatch::graph_pipeline`, `dispatch::change_envelope`, `dispatch`, `dispatch::shared`, `dispatch::request_boundary`, `dispatch::graph_client`, `dispatch::graph_pipeline::dispatch_helpers`.
- Upward references to resolve first (2 module pairs; each is a reference from the lower crate to something that would stay in the upper one; move the item down, invert it through a trait, or move the using module to the other side): `dispatch::graph_pipeline` uses lib.rs items (x1); `dispatch::change_envelope` uses lib.rs items (x1).
- Blast radius: up to 49 import sites of the moved top-level modules outside the crate, in 9 crates (`benches`, `medulla-server`, `medulla-server-consensus`, `medulla-server-identity`, `medulla-server-router`, `medulla-server-router-arms`, `medulla-server-served-tests`, `src`, `tests`).

<details><summary>Every node that moves to `medulla-server-graph-graph-pipeline` (20 nodes, 8,784 lines)</summary>

`dispatch::graph_pipeline::repository_index` 2,452, `dispatch::graph_pipeline::native_routes` 1,184, `dispatch::graph_pipeline::web_ingest` 581, `dispatch::changeset_lifecycle` 546, `dispatch::graph_pipeline::modality` 539, `dispatch::graph_pipeline::semantic_enrichment` 529, `semantic_activation` 507, `dispatch::graph_pipeline::graph_access` 357, `dispatch::change_envelope_draft` 330, `dispatch::graph_pipeline::graph_dispatch` 291, `dispatch::graph_pipeline::memory_derive` 291, `dispatch::graph_pipeline::gateway` 239, `dispatch::graph_pipeline::document_ops` 220, `dispatch::graph_pipeline::meeting_transcript` 183, `dispatch::graph_pipeline::data_prep` 147, `dispatch::graph_pipeline::lineage_ingest` 143, `dispatch::graph_pipeline::ingest_readback` 117, `dispatch::graph_pipeline::source_reads` 94, `lib.rs` 30, `handlers` 4

</details>

#### 32. `medulla-handler-decide-learning`: 18,242 lines

- Workspace layer depth 44; 6 crates depend on it, 2 as a dev-dependency.
- Proposed cut: move 5,225 lines to a new crate `medulla-handler-decide-learning-signals` (provisional name) that sits **below** `medulla-handler-decide-learning` (`medulla-handler-decide-learning` depends on it). `medulla-handler-decide-learning` keeps its name, its `lib.rs` and the remaining 13,017 lines.
- Moves: `decide::family` 2,294, `decide::stat_adapter` 668, `decide::stat_rule_promotion` 634, `decide::correction` 558, `decide::stat_belief` 235, `decide::windows_read` 173, `decide::stat_penalty` 165, `decide::stat_promotion_hi` 130, `decide::stat_held_item_critique` 94, `decide::stat_verdict_dataset` 86, `decide::stat_delegation` 78, `decide` 68, `decide::stat_log_corrections` 42.
- Stays: `decide::family` 8,100, `decide::stat_jobs` 1,409, `decide::knowledge_flag` 629, `decide::stat_walk_forward` 475, `decide::stat_skill_eval` 472, `decide::stat_replay` 437, `decide::stat_memory_change` 371, `decide::stat_view` 297, and 8 smaller.
- Public API `medulla-handler-decide-learning-signals` must expose to the upper crate (what the upper side imports today; make these `pub`): `decide`, `decide::stat_penalty`, `decide::family::merge_arming`, `decide::stat_verdict_dataset`, `decide::stat_delegation`, `decide::stat_held_item_critique`, `decide::stat_promotion_hi`, `decide::family::tool_relevance`.
- Upward references to resolve first (1 module pairs; each is a reference from the lower crate to something that would stay in the upper one; move the item down, invert it through a trait, or move the using module to the other side): `decide` uses lib.rs items (x1).
- Blast radius: up to 35 import sites of the moved top-level modules outside the crate, in 6 crates (`medulla-handler-decide`, `medulla-handler-decide-family-tests`, `medulla-handler-decide-served-tests`, `medulla-handler-decide-stat-tests`, `medulla-server-router`, `medulla-server-router-arms`).

<details><summary>Every node that moves to `medulla-handler-decide-learning-signals` (19 nodes, 5,225 lines)</summary>

`decide::stat_adapter` 668, `decide::stat_rule_promotion` 634, `decide::correction` 558, `decide::family::route` 486, `decide::family::run_adjustment` 359, `decide::family::merge_arming` 359, `decide::family::command_config` 329, `decide::family::tool_relevance` 278, `decide::family::defect_triage` 271, `decide::stat_belief` 235, `decide::family::probe_selection` 212, `decide::windows_read` 173, `decide::stat_penalty` 165, `decide::stat_promotion_hi` 130, `decide::stat_held_item_critique` 94, `decide::stat_verdict_dataset` 86, `decide::stat_delegation` 78, `decide` 68, `decide::stat_log_corrections` 42

</details>

#### 33. `medulla-handler-decide`: 19,672 lines

- Workspace layer depth 45; 7 crates depend on it, 7 as a dev-dependency.
- Proposed cut: move 7,648 lines to a new crate `medulla-handler-decide-commit` (provisional name) that sits **below** `medulla-handler-decide` (`medulla-handler-decide` depends on it). `medulla-handler-decide` keeps its name, its `lib.rs` and the remaining 12,024 lines.
- Moves: `decide::commit` 1,605, `decide::stat_tests` 1,045, `decide::claims` 1,004, `decide::knowledge_curation` 807, `decide::loops` 704, `decide::stat_freshness` 563, `decide::stat_distilled` 440, `decide::stat_concentration` 366, `decide::entry_stage` 201, `decide::stat_trajectory` 192, `decide::participant_card` 189, `decide::stat_feedback` 137, `decide::limit_stage` 111, `decide` 104, and 3 smaller.
- Stays: `decide::stat_decide` 1,670, `decide::stat_learning` 1,158, `decide::execution_answer` 929, `decide::family` 757, `decide::stat_test_support` 743, `usage` 691, `decide::skill_telemetry` 681, `decide::belief_revise` 649, and 22 smaller.
- Public API `medulla-handler-decide-commit` must expose to the upper crate (what the upper side imports today; make these `pub`): `decide`, `decide::stat_concentration`, `decide::stat_trajectory`, `decide::stat_distilled`, `decide::stat_freshness`, `decide::claims`, `decide::limit_stage`, `decide::entry_stage`, `decide::stat_feedback`, `decide::stat_package_run`.
- Upward references to resolve first (1 module pairs; each is a reference from the lower crate to something that would stay in the upper one; move the item down, invert it through a trait, or move the using module to the other side): `decide` uses lib.rs items (x3).
- Blast radius: up to 113 import sites of the moved top-level modules outside the crate, in 9 crates (`benches`, `medulla-handler-decide-family-tests`, `medulla-handler-decide-served-tests`, `medulla-handler-decide-stat-tests`, `medulla-server`, `medulla-server-router`, `medulla-server-router-arms`, `medulla-server-served-handler-tests`, `tests`).

<details><summary>Every node that moves to `medulla-handler-decide-commit` (17 nodes, 7,648 lines)</summary>

`decide::commit` 1,605, `decide::stat_tests` 1,045, `decide::claims` 1,004, `decide::knowledge_curation` 807, `decide::loops` 704, `decide::stat_freshness` 563, `decide::stat_distilled` 440, `decide::stat_concentration` 366, `decide::entry_stage` 201, `decide::stat_trajectory` 192, `decide::participant_card` 189, `decide::stat_feedback` 137, `decide::limit_stage` 111, `decide` 104, `decide::seam` 79, `decide::participant_derivation` 74, `decide::stat_package_run` 27

</details>

#### 34. `medulla-store-apply-tests`: 15,862 lines

- Workspace layer depth 33; 0 crates depend on it, 0 as a dev-dependency.
- Proposed cut: move 3,992 lines to a new crate `medulla-store-apply-development-lane-tests` (provisional name) that sits **below** `medulla-store-apply-tests` (`medulla-store-apply-tests` depends on it). `medulla-store-apply-tests` keeps its name, its `lib.rs` and the remaining 11,870 lines.
- Moves: `development_lane_tests` 3,766, `restore_round_trip_tests` 226.
- Stays: `mutation_batch_tests` 5,954, `resource_reservation_tests` 3,795, `work_item_capability_tests` 952, `security_tests` 712, `shard_control_tests` 280, `commit_ops_phase_measurement` 135, `lib.rs` 42.
- The lower crate is imported by the upper only through the new manifest edge; no module path is shared (verify with the compiler).
- Upward references: none found by the static scan. This is a clean cut.
- Blast radius: no import site outside the crate names a moved top-level module by path (check re-exports in `lib.rs` and the facade).

<details><summary>Every node that moves to `medulla-store-apply-development-lane-tests` (2 nodes, 3,992 lines)</summary>

`development_lane_tests` 3,766, `restore_round_trip_tests` 226

</details>

#### 35. `medulla-handler-decide-stat-tests`: 22,706 lines

- Workspace layer depth 46; 2 crates depend on it, 1 as a dev-dependency.
- Proposed cut: move 11,231 lines to a new crate `medulla-handler-decide-execution-answer-tests` (provisional name) that sits **below** `medulla-handler-decide-stat-tests` (`medulla-handler-decide-stat-tests` depends on it). `medulla-handler-decide-stat-tests` keeps its name, its `lib.rs` and the remaining 11,475 lines.
- Moves: `decide::stat_tests` 10,644, `decide::execution_answer_tests` 318, `decide::coverage_tests` 262, `decide` 7.
- Stays: `decide::stat_tests` 11,460, `lib.rs` 15.
- Public API `medulla-handler-decide-execution-answer-tests` must expose to the upper crate (what the upper side imports today; make these `pub`): `decide::stat_tests`, `decide::stat_tests::retrieval_tests`, `decide::stat_tests::learning_tests`, `decide::stat_tests::assemble_tests`, `decide::stat_tests::log_tests`, `decide::stat_tests::harness_contrast_tests`, `decide::stat_tests::kernel_family_support`, `decide::stat_tests::consumer_tests`, `decide`, `decide::stat_tests::scorer_tests`.
- Upward references: none found by the static scan. This is a clean cut.
- Blast radius: up to 120 import sites of the moved top-level modules outside the crate, in 2 crates (`medulla-handler-decide-family-tests`, `medulla-handler-decide-served-tests`).

<details><summary>Every node that moves to `medulla-handler-decide-execution-answer-tests` (18 nodes, 11,231 lines)</summary>

`decide::stat_tests::task_plan_tests` 1,848, `decide::stat_tests` 1,219, `decide::stat_tests::assemble_tests` 1,068, `decide::stat_tests::consumer_tests` 976, `decide::stat_tests::placement_tests` 920, `decide::stat_tests::harness_contrast_tests` 722, `decide::stat_tests::resolve_entity_tests` 699, `decide::stat_tests::retrieval_tests` 697, `decide::stat_tests::log_tests` 592, `decide::stat_tests::learning_tests` 471, `decide::stat_tests::belief_revision_tests` 467, `decide::stat_tests::scorer_tests` 378, `decide::execution_answer_tests` 318, `decide::stat_tests::certification_tests` 317, `decide::coverage_tests` 262, `decide::stat_tests::belief_tests` 188, `decide::stat_tests::kernel_family_support` 82, `decide` 7

</details>

#### 36. `medulla-server-router-arms`: 16,018 lines

- Workspace layer depth 46; 3 crates depend on it, 0 as a dev-dependency.
- Proposed cut: move 7,999 lines to a new crate `medulla-server-router-boundary` (provisional name) that sits **below** `medulla-server-router-arms` (`medulla-server-router-arms` depends on it). `medulla-server-router-arms` keeps its name, its `lib.rs` and the remaining 8,019 lines.
- Moves: `dispatch::router` 4,343, `dispatch::request_boundary` 1,862, `dispatch::telemetry` 1,285, `dispatch::incident` 389, `dispatch::quality` 72, `dispatch` 48.
- Stays: `dispatch::router` 8,004, `lib.rs` 15.
- Public API `medulla-server-router-boundary` must expose to the upper crate (what the upper side imports today; make these `pub`): `dispatch::router`, `dispatch`, `dispatch::incident`, `dispatch::quality`, `dispatch::router::read_tree`.
- Upward references: none found by the static scan. This is a clean cut.
- Blast radius: up to 7 import sites of the moved top-level modules outside the crate, in 3 crates (`medulla-server`, `medulla-server-router`, `medulla-server-served-tests`).

<details><summary>Every node that moves to `medulla-server-router-boundary` (21 nodes, 7,999 lines)</summary>

`dispatch::request_boundary` 1,862, `dispatch::telemetry` 1,285, `dispatch::router::source_ingest` 648, `dispatch::router::memory_change` 636, `dispatch::router::submit_changeset` 533, `dispatch::router::share` 516, `dispatch::router::changeset_index` 411, `dispatch::incident` 389, `dispatch::router::knowledge_bundle` 313, `dispatch::router::import_git_history` 301, `dispatch::router::git_export_pack` 221, `dispatch::router::revert_changeset` 183, `dispatch::router::read_tree` 120, `dispatch::router::telemetry` 102, `dispatch::router::graph_source` 87, `dispatch::router::set_path_grant` 79, `dispatch::quality` 72, `dispatch::router::bookmark_binding` 72, `dispatch::router` 64, `dispatch::router::resource_cost` 57, `dispatch` 48

</details>

#### 37. `medulla-handler-decide-served-tests`: 23,189 lines

- Workspace layer depth 47; 0 crates depend on it, 0 as a dev-dependency.
- Proposed cut: move 11,511 lines to a new crate `medulla-handler-decide-served-stat-tests` (provisional name) that sits **above** `medulla-handler-decide-served-tests` (it depends on `medulla-handler-decide-served-tests`). `medulla-handler-decide-served-tests` keeps its name, its `lib.rs` and the remaining 11,678 lines.
- Moves: `decide::stat_tests` 11,496, `lib.rs` 15.
- Stays: `decide::stat_tests` 11,675, `decide` 3.
- Public API `medulla-handler-decide-served-tests` must expose to the upper crate (what the upper side imports today; make these `pub`): `decide::stat_tests`.
- Upward references: none found by the static scan. This is a clean cut.
- Blast radius: no import site outside the crate names a moved top-level module by path (check re-exports in `lib.rs` and the facade).

<details><summary>Every node that moves to `medulla-handler-decide-served-stat-tests` (33 nodes, 11,511 lines)</summary>

`decide::stat_tests::skill_telemetry_tests` 930, `decide::stat_tests::route_tests` 785, `decide::stat_tests::skill_evolution_tests` 783, `decide::stat_tests::writeback_queue_tests` 659, `decide::stat_tests::trajectory_ladder_tests` 564, `decide::stat_tests::run_adjustment_tests` 510, `decide::stat_tests::step_verification_tests` 493, `decide::stat_tests::probe_verdict_tests` 489, `decide::stat_tests::reputation_tests` 482, `decide::stat_tests::policy_activation_tests` 473, `decide::stat_tests::usage_guidance_tests` 464, `decide::stat_tests::playbook_triage_tests` 401, `decide::stat_tests::reward_decomposition_tests` 373, `decide::stat_tests::skill_workflow_tests` 363, `decide::stat_tests::placement_plan_tests` 354, `decide::stat_tests::process_decision_tests` 318, `decide::stat_tests::temporal_basis_tests` 316, `decide::stat_tests::retention_tests` 303, `decide::stat_tests::recursion_mode_tests` 280, `decide::stat_tests::retrieval_eval_tests` 272, `decide::stat_tests::topology_tests` 223, `decide::stat_tests::retrieval_adoption_tests` 203, `decide::stat_tests::probe_selection_tests` 199, `decide::stat_tests::resolve_conflict_tests` 198, `decide::stat_tests::scale_intent_tests` 185, `decide::stat_tests::tool_action_admission_tests` 165, `decide::stat_tests::revert_family_tests` 145, `decide::stat_tests::reasoning_paradigm_tests` 138, `decide::stat_tests::serving_technique_tests` 132, `decide::stat_tests::run_observation_tests` 119, `decide::stat_tests::process_remediation_tests` 108, `decide::stat_tests::pretool_risk_tests` 69, `lib.rs` 15

</details>

#### 38. `medulla-handler-decide-family-tests`: 22,910 lines

- Workspace layer depth 47; 0 crates depend on it, 0 as a dev-dependency.
- Proposed cut: move 10,932 lines to a new crate `medulla-handler-decide-family-served-tests` (provisional name) that sits **below** `medulla-handler-decide-family-tests` (`medulla-handler-decide-family-tests` depends on it). `medulla-handler-decide-family-tests` keeps its name, its `lib.rs` and the remaining 11,978 lines.
- Moves: `decide::stat_tests` 10,929, `decide` 3.
- Stays: `decide::stat_tests` 11,963, `lib.rs` 15.
- Public API `medulla-handler-decide-family-served-tests` must expose to the upper crate (what the upper side imports today; make these `pub`): `decide::stat_tests`.
- Upward references: none found by the static scan. This is a clean cut.
- Blast radius: no import site outside the crate names a moved top-level module by path (check re-exports in `lib.rs` and the facade).

<details><summary>Every node that moves to `medulla-handler-decide-family-served-tests` (31 nodes, 10,932 lines)</summary>

`decide::stat_tests::instruction_disclosure_tests` 985, `decide::stat_tests::fanout_tests` 883, `decide::stat_tests::friction_report_tests` 616, `decide::stat_tests::drift_refresh_tests` 543, `decide::stat_tests::comparative_analysis_tests` 496, `decide::stat_tests::held_item_admission_tests` 451, `decide::stat_tests::paper_admission_tests` 435, `decide::stat_tests::commit_tests` 405, `decide::stat_tests::feedback_loop_tests` 393, `decide::stat_tests::entry_trust_tests` 374, `decide::stat_tests::generated_code_admission_tests` 352, `decide::stat_tests::harness_adoption_tests` 338, `decide::stat_tests::freshness_refresh_tests` 336, `decide::stat_tests::field_shielding_tests` 335, `decide::stat_tests::org_runtime_tests` 333, `decide::stat_tests::memory_change_tests` 331, `decide::stat_tests::insight_tests` 325, `decide::stat_tests::failure_patterns_tests` 315, `decide::stat_tests::knob_tests` 304, `decide::stat_tests::item_recommendation_tests` 293, `decide::stat_tests::limit_guard_tests` 288, `decide::stat_tests::evaluator_tests` 270, `decide::stat_tests::feedback_tests` 267, `decide::stat_tests::council_tests` 223, `decide::stat_tests::nl_tests` 222, `decide::stat_tests::context_replacement_tests` 222, `decide::stat_tests::lifecycle_record_tests` 206, `decide::stat_tests::review_tests` 206, `decide::stat_tests` 100, `decide::stat_tests::connector_triage_tests` 82, `decide` 3

</details>

#### 39. `medulla-server-served-tests`: 18,742 lines

- Workspace layer depth 50; 0 crates depend on it, 0 as a dev-dependency.
- Proposed cut: move 5,980 lines to a new crate `medulla-server-served-observability-tests` (provisional name) that sits **below** `medulla-server-served-tests` (`medulla-server-served-tests` depends on it). `medulla-server-served-tests` keeps its name, its `lib.rs` and the remaining 12,762 lines.
- Moves: `split_tests::observability` 1,742, `split_tests::agent_run_served_tests` 946, `split_tests::bookmark_served_tests` 745, `split_tests::deploy_record_served_tests` 455, `split_tests::stored_query_workspace_tests` 411, `split_tests::graph_algorithm_scope_tests` 348, `split_tests::neighborhood_tests` 344, `split_tests::tenant_separation_tests` 283, `split_tests::harness_edit_served_tests` 231, `split_tests::cluster_hierarchy_served_tests` 204, `split_tests::medulla_server_obs_telemetry_snapshot_tests` 127, `split_tests` 91, `split_tests::ingest_materialize_service_level_tests` 53.
- Stays: `tests` 6,564, `split_tests::medulla_wire_wire_tests` 2,150, `split_tests::incremental_views` 867, `tests::shex_served` 773, `tests::foreign_tenancy` 642, `split_tests::business_ops_served_tests` 469, `tests::nl_explain` 385, `split_tests::build_slot_lease_served_tests` 334, and 5 smaller.
- Public API `medulla-server-served-observability-tests` must expose to the upper crate (what the upper side imports today; make these `pub`): `split_tests`.
- Upward references to resolve first (1 module pairs; each is a reference from the lower crate to something that would stay in the upper one; move the item down, invert it through a trait, or move the using module to the other side): `split_tests::observability` uses lib.rs items (x1).
- Blast radius: no import site outside the crate names a moved top-level module by path (check re-exports in `lib.rs` and the facade).

<details><summary>Every node that moves to `medulla-server-served-observability-tests` (13 nodes, 5,980 lines)</summary>

`split_tests::observability` 1,742, `split_tests::agent_run_served_tests` 946, `split_tests::bookmark_served_tests` 745, `split_tests::deploy_record_served_tests` 455, `split_tests::stored_query_workspace_tests` 411, `split_tests::graph_algorithm_scope_tests` 348, `split_tests::neighborhood_tests` 344, `split_tests::tenant_separation_tests` 283, `split_tests::harness_edit_served_tests` 231, `split_tests::cluster_hierarchy_served_tests` 204, `split_tests::medulla_server_obs_telemetry_snapshot_tests` 127, `split_tests` 91, `split_tests::ingest_materialize_service_level_tests` 53

</details>

#### 40. `medulla-rdf`: 15,143 lines

Missed by the MEDULLA-CONTRACT-R077.3 filing; added by the review. Measured now: 15,143 lines.

- 51 crates depend on it.
- Proposed cut: move 12,506 lines to a new crate `medulla-rdf-sparql` (provisional name) that sits **below** `medulla-rdf` (`medulla-rdf` depends on it). `medulla-rdf` keeps its name, its `lib.rs` and the remaining 2,637 lines.
- Moves: `sparql` 8,026 (`sparql.rs` 715 + `sparql/` 7,311), `update` 1,661 (`update.rs` 420 + `update/` 1,241), `mapping` 1,539, `rdfxml` 633, `geosparql` 590, `guard` 57.
- Stays: `pack` 1,211, `jsonld` 854, `contract`, `archimate_types`, `open_metadata_types`, `ontology_hash`, `spatial_index`, `graph_media` and `lib.rs` — 2,637 lines.
- Upward references: 0. The cluster is self-contained: `update` uses `sparql` (internal once both move), `mapping` and `sparql` reference each other (`crate::sparql::Projection` / five `crate::mapping::` symbols), so they move together; the cluster's only other outward uses are `crate::rdfxml::parse`/`serialize` (rdfxml moves) and `crate::guard` (57 lines, moves with it).
- Unlike every other row, the child is the larger side. The direction is forced by the reference graph: the kept modules (`pack`, `jsonld`, `contract`) reference the cluster, so the cluster must be the child; the "smaller side moves" convention cannot apply here.

### 3.3 Second boundaries: the nine split crates still over the cap

Sizes re-measured after the `origin/main` merge and the first cuts; the filing-time numbers in 3.1 are stale for these nine. Rows 11, 13, 14 and 15 were never cut as filed: the absorbed `split/compile-budget` branch cut different partitions of the same crates (`medulla-transaction-occ`, `medulla-graph-neighborhood`, `medulla-core-vocabulary`, `medulla-table-scope`), and the honest-partial first cuts of rows 2, 8, 9 and 23 moved less than planned. The second boundaries below complete the filed intent where it still fits and add the partitions the current shape needs. Wave 6: run them after every row of section 3.1 for the same crate is done.

| # | Wave | Crate | Lines now | First cut (done) | Second cut | Lines moved | Origin after | Upward refs |
|---|---|---|---:|---|---|---:|---:|---|
| 41 | 6 | `medulla-table-store` | 24,267 | `medulla-table-scope` | `medulla-table-store-property-graph` (row 15's name, absorbing the ann + matview clusters) + an item-level carve from `store.rs` | ~9,600 | ~14,650 | many — invert |
| 42 | 6 | `medulla-transaction` | 21,747 | `medulla-transaction-occ` | `medulla-transaction-graft` (row 11) + `medulla-transaction-outbox` | 7,576 | 14,171 | 0 |
| 43 | 6 | `medulla-storage` | 21,938 | `medulla-storage-layout` | `medulla-storage-upgrades` + `medulla-storage-lineage` | 7,398 | 14,540 | 0 |
| 44 | 6 | `medulla-graph-core` | 21,661 | `medulla-graph-neighborhood` | `medulla-graph-core-schema-sources` (row 13) + `medulla-graph-core-index` | 7,400 | 14,261 | 6 module pairs |
| 45 | 6 | `medulla-core` | 19,034 | `medulla-core-vocabulary` | `medulla-core-lifecycle` (row 14) + `medulla-core-process` | 5,113 | 13,921 | 0 |
| 46 | 6 | `medulla-numeric` | 16,346 | `medulla-numeric-business` (row 10) | `medulla-numeric-risk` | 1,772 | 14,574 | 0 |
| 47 | 6 | `medulla-protocol-types` | 17,867 | `medulla-protocol-contracts` (row 8) | `medulla-protocol-types-mutation-batch` | 4,161 | 13,706 | 0 (test-only fixture ref) |
| 48 | 6 | `medulla-identity-core-types` | 19,089 | `medulla-identity-relations` (row 2) | `medulla-identity-store` | 6,124 | 12,965 | 4 refs — move down |
| 49 | 6 | `medulla-raft` | 16,374 | `medulla-raft-membership` (row 23) | `medulla-raft-command` | 2,191 | 14,183 | 4+ refs — invert |
| 50 | gap | `medulla-persistence` | 19,744 | `medulla-persistence-auxiliary-stores` (row 20) | `medulla-persistence-shardops` | ~6,933 | ~12,811 | 6 module pairs — 5 move down, 1 inverts |
| 51 | gap | `medulla-handler-ingest` | 19,540 | `medulla-handler-ingest-documents` (row 28) | `medulla-handler-ingest-changeset` | 7,262 | 12,286 | 0 — closed component |
| 52 | gap | `medulla-reasoner` | 16,199 | — | `medulla-reasoner-datalog` | 5,125 | ~11,074 | 0 stay→moved; child→origin 5 pairs + 1 widening |

Rows 50–52 are boundaries filed by the gap audit (re-measured on the merged tree) and run ahead of the wave-6 queue; row 51 has landed. The wave-6 rows stay queued behind the section-3.1 rows of the same crate.

Per-crate boundaries:

- **41. `medulla-table-store`**: the peripheral clusters move to `medulla-table-store-property-graph`: `property_graph/` 3,604; the ann cluster 3,042 (`ann_authority/` 1,305, `ann_authority.rs` 387, `ann_plan.rs` 71, `embedding_binding.rs` 1,163, `nearest.rs` 75, `index_plan.rs` 41); the matview cluster 1,999 (`matview.rs` 333, `matview_incremental.rs` 1,083, `store/matview_maintain.rs` 583); `column_advice.rs` 474. That is 9,119 lines and leaves the origin at 15,148 — still over the cap, because the store cluster (`store.rs` 9,452 + `store/` 6,148) is itself over it. The residual comes from an item-level carve of ~500 lines out of `store.rs` (Known traps, "cut at item level when a module cut cascades"); pick the items at execution time. `store/ann_durable.rs` and `store/ann_source.rs` stay: they are inherent impls of `TableStore`, and inherent impls stay with their type. The moved modules call `TableStore`/`TableTxn`/`TxnOp` methods heavily — invert through an access trait defined in the child, the review's rule for upward references.
- **42. `medulla-transaction`**: `medulla-transaction-graft` (row 11's cut, now 2,334: `graft.rs` 1,360 + `graft/` 974) and `medulla-transaction-outbox` (5,242: `outbox/`). Zero references from either partition to the rest of the crate — a clean cut. `src/tests/` (8,069) stays as the shared harness; inline test modules move with the code they test.
- **43. `medulla-storage`**: `medulla-storage-upgrades` (5,217: `agent_library_upgrade` 1,517, `offline_upgrade` 1,360, `sql_checkpoint_upgrade` 1,939, `jobs_upgrade.rs` 401) and `medulla-storage-lineage` (2,181: `lineage.rs` 1,207 + its three test/fixture modules). Zero outward references — a clean cut. `owner/` keeps the registry, contract, layout and the rest (13,964 − 7,398 = 6,566).
- **44. `medulla-graph-core`**: `medulla-graph-core-schema-sources` (row 13's cut, `graph/schema_sources.rs` 2,501) and `medulla-graph-core-index` (`index.rs` 1,380 + `index/` 597 + the rls cluster 1,016 + `graph/txn_*` 1,906 = 4,899). Six references from the index/rls/txn set to `crate::graph::` items remain; move those items down or invert. The txn/index grouping is provisional — re-measure the seams at execution time and drop to item level if the grouping does not hold.
- **45. `medulla-core`**: `medulla-core-lifecycle` (row 14's cut, 1,319) and `medulla-core-process` (`process_exchange.rs` 2,753 + `process_import.rs` 643 + `process_compile.rs` 398). Zero outward references — a clean cut.
- **46. `medulla-numeric`**: `medulla-numeric-risk` (1,772). Zero outward references. `cluster.rs` (1,941) stays with the `[profile.test.package.medulla-numeric]` `opt-level = 3` override — the override follows the k-means code (review item 3).
- **47. `medulla-protocol-types`**: `medulla-protocol-types-mutation-batch` takes `mutation_batch` (2,609) and `change_envelope` (1,552) together: they are bidirectionally coupled (`change_envelope` uses `MutationBatch`/`MutationOperation`; `mutation_batch`'s test module uses `protocol_fixtures::change_envelope`), so one child holds both. Zero production upward references; the child's inline tests need the fixture helper — move that helper down or build it in-crate.
- **48. `medulla-identity-core-types`**: `medulla-identity-store` takes `identity/store` (6,124). `IdentityStore` and its inherent children move together (impls stay with their type). Four outward references (`identity::MAX_THROTTLE_KEYS` and three `crate::identity::` uses): move the items down. `identity/tests` (6,253) stays unless a module tests moved code — check per module at execution time.
- **49. `medulla-raft`**: `medulla-raft-command` takes `raft/command` (2,191: `native/` catalog/sealed + the enrichment tests). It references `RaftRequest`, `GroupId`, `ReplicatedMutation` and `network` from the origin — invert through traits in the child or move those items down. `raft/store` (2,992) stays: `medulla-raft-membership` already took the self-contained `membership_shrink` subset (row 23's honest partial).
- **50. `medulla-persistence`**: `medulla-persistence-shardops` (BELOW) takes `online_reshard` (2,139 + its `diff/` 84), `shard_migrate` (630 + `inplace`/`payload`/`readiness`/`swap`), `backup` (1,033), `durable_stores` (891), `rebalance` (492), `tenant_catalog` (370) and `writer_reply` (63) — 6,832 — plus seven items extracted from stay files (~101: the private-integrity block and its two cfg-gated helpers, `ADMIN_MUTATIONS_STORE`, `RAFT_META`, `ENCRYPTION_CANARY`, `ENCRYPTION_KEY_BINDING_KEY`, `shard_index`, `NODE_INFO_PHYSICAL_STORE`). Five of the six upward module pairs resolve by moving those items down; the sixth (`Cmd` inside `online_reshard`) cannot move down — its variants carry a decision-certificate type pinned to the origin tree — so it inverts through a three-method `RawGraphChannel` trait in the child, with the origin owning all `Cmd` construction. The `redb_backend/` tree (9,009 — inherent impls stay with their type), `object_store_backend/`, `backup_replay`, `node_info_store`, `provenance_anchor` and `lib.rs`'s `AsRedb` stay. Post-cut: child ≈6,958 · origin ≈12,811.
- **51. `medulla-handler-ingest`** (landed): `medulla-handler-ingest-changeset` (BELOW) takes the served method-handler surface — `source_changeset` (+ `git`/`provenance`), `source_history`, `source_symbol_edit`, `source_tree`, `source_revert`, `web_ingest` (+ its tests), `meeting_transcript`, `ingest_readback`, `data_prep_declaration` and `lineage` — 7,262 incl. its `lib.rs`. A closed component: zero origin↔moved edges in either direction; the moved modules' sibling refs to the existing repository/source children follow the established same-layer pattern. `source_ingestion` (11,287), `paper_ingest` (499) and `lifecycle_status` (480) stay — their edges into `source_ingestion` internals would become child→origin. Post-cut: origin 12,286.
- **52. `medulla-reasoner`**: `medulla-reasoner-datalog` (ABOVE — the child depends on the origin) takes `rules` (3,044: engine, capability, syntax, owl_rules, builtins, proof, tests), `reasoning` (998) and `reasoning_closure` (1,083, incl. its cuda backend) — 5,125. Zero stay→moved pairs; the child→origin surface is five module pairs, all landing on `owl.rs`, plus exactly one visibility widening (`term_key` pub(crate)→pub). `owl` and `tableau` stay: they are bidirectionally coupled (owl calls the tableau entry points; tableau uses owl's shared items), so neither side cuts alone; `contract.rs` stays because its orphan-rule impls require a local `ProofNode`. Post-cut: origin ≈11,074.

## 4. Order of work, and why

Work bottom-up by layer depth, in the waves of the table, on one branch:

1. **Wave 1, the type crates** (`medulla-types` to `medulla-decision-types`). They are imported by almost everything above them; `medulla-types` alone has 138 dependent crates. Splitting them first means every higher crate is edited once, against final import paths, instead of being rewritten again each time a lower crate changes. Compile errors also propagate upward, so the lower layers need to be stable before their dependents are touched. This is the largest blast radius and the largest part of the mechanical edit work.
2. **Wave 2, storage and graph core** (`medulla-protocol-types`, `medulla-storage`, `medulla-numeric`, `medulla-transaction`, `medulla-ann-codes`, `medulla-graph-core`, `medulla-core`, `medulla-table-store`). Storage and the table store have dense internal cycles (see `medulla-storage`, 27 module pairs that point upward, and `medulla-table-store`, 11): spend the design effort here first, while the rest of the tree is still stable.
3. **Wave 3, engine** (`medulla-exec`, `medulla-federation`, `medulla-plan`, `medulla-server-api`, `medulla-persistence`, `medulla-persistence-records`). Persistence and its records crate carry the largest upward-reference counts of the wave.
4. **Wave 4, handlers** (`medulla-handler-*`, `medulla-raft`, `medulla-server-graph`). These sit near the top, have few dependents, and mostly cut along family or feature boundaries already visible in their module names.
5. **Wave 5, test crates and the router arms.** They have no dependents, the cuts are by file, and none has an upward reference. Do them last because they depend on everything and change whenever a code crate moves.

Within a wave, do the clean cuts (0 upward references) first and the crates with the most upward references (`medulla-storage`, `medulla-table-store`, `medulla-persistence-records`, `medulla-exec`, `medulla-transaction`) with the most care and the most review time.

Land the whole set as one fast-forward and only then flip the gate (section 6). Do not open per-crate pull requests: that was tried and it does not go green while the other crates are still large.

## 5. Mechanical steps per split

Do the same sequence for each crate, and commit each split as its own commit on the one branch (message: `refactor(<crate>): split <what> into <new crate>`, with the `Spec: MEDULLA-CONTRACT-R077.3` trailer in the same paragraph as the body, and the lines moved and the line count left in the crate in the body).

1. **Resolve upward references first**, inside the crate, before moving anything: move the referenced item down into a leaf module of the lower side, or move the using module to the upper side, or invert the dependency through a trait defined in the lower side. Keep this a separate commit so the move itself is a pure `git mv`. Compile (`cargo check -p <crate> --all-features --all-targets`) after it.
2. **Create the crate**: `crates/<new>/Cargo.toml` and `src/lib.rs`. Copy the package metadata, edition, lints and `[features]` conventions from a neighbour that was split earlier (for example `crates/medulla-edge-index/Cargo.toml`). Keep the header sentence in `lib.rs`: "Budget: 15,000 lines of Rust".
3. **Move the files with `git mv`**, with their inline tests and their `tests/` files. `// spec: <ROW-ID>` comments travel with the test they annotate; do not edit them. Make moved items `pub` where the other side imports them. Declare the modules in the new `lib.rs`.
4. **Dependencies**: start the new crate's `[dependencies]` from the original's, then delete what it does not use. The lower crate must not depend on the upper one. The upper crate gains a dependency on the lower. Feature flags the moved code uses are declared on the new crate and forwarded from the original (and from the facade's `full` feature set in the root `Cargo.toml` where the original was forwarded).
5. **Workspace membership**: add `crates/<new>` to `[workspace] members` in the root `Cargo.toml` and, if the facade or any crate lists the original as a path dependency, add the new one beside it. Add the crate to the same `[[tool.pipelines_hooks.coupling.cargo_layers]]` entry in `pyproject.toml` as its origin. Do not edit `crates/medulla-workspace-hack` or `Cargo.lock` by hand: regenerate both (`cargo xtask workspace-hack` with the pinned `cargo-hakari`, then `cargo update -w --offline` or the repository's lock refresh).
6. **Re-exports**: the rule is none. Every importer names the new crate; no re-export keeps the old path (`MEDULLA-CONTRACT-R077.3`). The one exception is where a consumer cannot reasonably change, and `medulla-graph-algos` shows the form: the facade re-exports the public names of the moved modules while importers of module paths name the new crate.
7. **Update every importer**: find them with `grep -rn 'medulla_<origin>::<moved_module>'` over `crates/`, `src/`, `tests/`, `benches/`, `examples/` and `tools/`, including grouped `use medulla_x::{a, b}` lists, and add the new crate to each importer's `Cargo.toml` (normal or dev dependency, whichever it used).
8. **Move the tests with the code**: unit tests inside moved modules move with them. Integration tests under `crates/<origin>/tests/` that exercise only moved items move to `crates/<new>/tests/`. A test that needs both halves stays with the upper crate. Test helpers that another crate's tests import need a `test-support` feature on the crate that owns them; test seams in production code compile under `cfg(any(test, feature = "test-support"))`.
9. **Spec paths**: every row in `specs/**` that names a moved path (`crates/<origin>/src/<module>...`, in `requirements.md`, `test-spec.md`, `tasks.md`, `plan.md`, `contracts/`, `evidence/`) is rewritten to the new path in the same commit. Find them with `git grep -n 'crates/<origin>/src/<module>' -- specs tests scripts docs`. The test name after `::` does not change. Check that every moved test still carries its `// spec:` comment and that its spec row still resolves (pre-commit `spec`, `check-public-specs`).
10. **Python tests and scripts** that hard-code crate paths or line budgets (for example `tests/test_crate_split_budget.py` and tests named for a crate) are updated in the same commit. Add the split to `tests/test_crate_split_budget.py` (both sides within the budget, no manifest edge from lower to upper, old paths gone).
11. Count the result: `find crates/<crate>/src -name '*.rs' | xargs cat | wc -l` for both crates, each at most 15,000, ideally with some headroom.

## 6. Gates to run, and the final flip

Per split (on a build host; the author of this branch did not run cargo): `cargo check --all-features --all-targets` for the two crates and every crate that imports the moved modules, then `cargo test -p <crate>` for both, `cargo clippy -p <crate> --all-targets -- -D warnings`, and `cargo fmt --check`.

Before the single landing, over the whole workspace:

- `cargo xtask crate-isolation` (every crate builds alone with its own default features: a split often leaves a feature that only the whole-workspace build enables), plus `cargo check --workspace --all-features --all-targets` and the tests.
- `cargo xtask crate-size-budget` (after the constant flips), `cargo xtask workspace-hack`, `cargo xtask build-profiles`, `cargo xtask orphan-modules`, `cargo xtask registry-test-ownership`, `cargo xtask dispatch-decomposition`, `cargo xtask p2-modality-architecture`, `cargo xtask p2-analytics-reasoning-architecture`, `cargo xtask sole-write-envelope`, `cargo xtask mint-lease-call-sites`, `cargo xtask decide-budgets`; `cargo xtask checks` runs the non-standalone ones together.
- `python scripts/check_crate_graph.py` (layers, sibling rule, facade rule), `cargo deny`, `cargo-lock-current`, and the Python suite that touches crate paths.
- The compile budget: `cargo build --timings --tests --all-features -p <crates>` on a host with a warm dependency cache, then `python scripts/check_compile_budget.py <timing-report>.html`. No workspace unit may take more than 60 seconds.
- The pre-commit hooks as the commit runs them. `pre-commit run --files ...` does not run the `always_run` hooks with `pass_filenames: false`, and several of the gates below are exactly those.

The final flip, one change after every crate is under the cap (`MEDULLA-CONTRACT-R067.14`, `MEDULLA-CONTRACT-R077.1`):

- `BUDGET_LINES` becomes `15_000` in `tools/xtask/src/crate_size_budget.rs`, with the summary and unit tests (`a_crate_of_15001_lines_fails_and_15000_passes`) updated, and the check registers with `standalone: false`.
- `.config/pre-commit.yaml`: the `crate-size-budget` hook runs at stage `pre-push` and its name says 15,000.
- `.specify/memory/constitution.md`, Article R-IV: drop the words "once the crate split lands".
- `tests/test_crate_split_budget.py`: `BUDGET_LINES = 15_000`.
- Every `lib.rs` header: "Budget: 15,000 lines of Rust".
- The status of the MEDULLA-CONTRACT-R067 and MEDULLA-CONTRACT-R077 rows is computed from the test bindings; do not hand-edit a status.

## 7. Known traps

- **Do not split one crate at a time and merge.** A per-crate pull request cannot go green while the other crates are large (cold builds of the big crates take tens of minutes), and each step conflicts with the next. Keep one integration branch, check as you go, test once at the end.
- **Cut at item level when a module cut cascades.** The first draft of the `medulla-handler-decide` map cut at module level and listed 15 upward module pairs; resolving them by moving whole modules down pulled about 58,000 lines into the base crate. The cut that worked moved individual items into new sibling modules (`*_lo`, `*_hi`) of the crate that must hold them. If a cut grows the lower side past the cap, go to item level instead of moving more modules.
- **Inherent impls stay with their type.** An `impl Type { ... }` must be in the crate that defines `Type`, so a type and its `impl` blocks (for example every `identity::store` child of `IdentityStore`) move together. Trait impls follow the orphan rule.
- **Visibility widens.** Items another crate names go from `pub(super)`, `pub(crate)` or private to `pub`. Do it deliberately and keep the public surface of the crate documented; the `public-surface` hook reports changes.
- **Extraction manufactures clone-gate findings.** Moving or extracting code can make a duplicate-function finding out of code that was never copied, because a literal that was inline becomes a function that is structurally identical to an unrelated one. Fix it by removing the repetition, for example by driving the code from a table, not by renaming to defeat the matcher.
- **Gates keyed on a symbol name or a byte offset break under extraction.** A baseline keyed on the enclosing function name is not invariant under extract-method; architecture checks that slice a dispatch source file by byte offset or match indented literals report a property as missing while it holds exactly. Before believing a gate that goes red during a split, check whether the property moved; key on content or on the call graph, and when you repair a gate, plant the rename case. `dispatch-decomposition`, `p2-modality-architecture`, `p2-analytics-reasoning-architecture` and `sole-write-envelope` are the ones most exposed here.
- **Doc comments re-attach.** Inserting a free helper directly above a documented item moves that item's `///` onto the helper. Re-read the doc comments after every extraction.
- **Line count does not predict compile time.** A 9,800-line crate has taken over thirty minutes at `opt-level = 1` and a 23,700-line one twenty-five, so the 60-second per-crate compile budget is a second, measured gate. A single huge derive-heavy or generated module compiles slowly whatever its line count; split along seams where compile time concentrates, and measure.
- **Generated artifacts are regenerated, never edited**: the workspace-hack crate, `Cargo.lock`, and anything under a generated directory. Do not commit generated files.
- **Wire and serde names are contracts.** A split must not rename an enum or a field that is serialized; a rename of a serde enum is a wire change. Moving a type between crates does not change its serialized form, but changing its Rust name together with a `rename_all` default would.
- **Do not hide upward references behind a re-export or a `dyn` hole to make the numbers pass.** The cap exists to bound the unit of rebuild; a crate that re-exports its upper neighbour defeats the purpose. Invert the dependency through a trait defined in the lower crate when a real inversion is needed.
- **Stage explicitly.** In a shared checkout, never stage with `git add -A` or `git add .`; list the paths you changed.
- **Specs state the current state only.** When a row's path changes, change the row; do not add a note that says it moved.

## 8. How this branch was assembled

The branch `park/crate-split` is `main` plus the commits of `split/compile-budget` (a fast-forward, ten commits). The other branches that were examined are described in the pull request: they were already on `main`, superseded by it, or not split work. Without running cargo, the checks made were structural: every crate directory is a workspace member or is reached by a path dependency, every path dependency resolves, `Cargo.lock` lists every crate, every importer of the seven new crates declares a dependency on it, and no source file still names a removed module path. That says nothing about whether it type-checks.
