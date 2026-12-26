# MEDULLA-INCREMENTAL-VIEWS — Research

Governing spec: [spec.md](spec.md). Plan: [plan.md](plan.md).

Each entry states a decision, its rationale and the alternatives considered. All findings are in this platform's terms.

## Techniques

- **Incremental view maintenance.** A view keeps its result and applies only the change of its inputs. The cost of one step follows the size of the change, not the size of the view.
- **Weighted multiset deltas.** A change is a multiset of rows with signed integer weights. Weights of equal rows add. A zero weight removes the row. Linear operators such as filter and projection map a delta to a delta directly.
- **Change-propagation circuits.** A view plan compiles into a chain of stateful operators. Each operator turns an input delta into an output delta and updates its own state.
- **Join by the product rule.** The change of a join of `A` and `B` is `dA ⋈ B' + A' ⋈ dB - dA ⋈ dB` over the post-change inputs `A'` and `B'`.
- **Fixed-point iteration over deltas.** A recursive closure iterates on the new facts of the last round only. A retraction over-deletes the dependent facts and re-derives the facts that keep support.
- **Differential oracle testing.** A test applies random changes and compares the maintained result with a full recompute after every step.
- **State budgets and spill.** Each operator state has a measured size. A budget bounds resident state and moves cold state to the store.

## Decisions

### D-1. Owner: one new spec for maintenance

- Decision: file the rows in `specs/incremental-views/`, ID `MEDULLA-INCREMENTAL-VIEWS`. Cite MEDULLA-ENGINE-PARITY-R014, R015 and MEDULLA-FEDERATED-QUERY-R708 by ID.
- Rationale: no row owns the shipped kernel. The kernel serves plan views, SQL views and the closure, so one owner keeps one place for its rules.
- Alternative considered: children under MEDULLA-FEDERATED-QUERY-R708 and MEDULLA-ENGINE-PARITY-R014 and R015. Rejected for two reasons. R708 is the stored-query rollup, and its root test does not cover maintenance. Both specs predate the current standard. Extending them requires converting every task line, and that marks over 500 legacy rows as changed in the same change.

### D-2. SQL row-change events come from the parity spec

- Finding: no `InsertRow`, `UpdateRow`, `DeleteRow` or `emit_row_changes` exists. `CdcKind` has only node and edge variants (`crates/medulla-query-types/src/wire_streaming.rs:17`).
- Finding: the cited paths of MEDULLA-ENGINE-PARITY-R015.1 and R015.2 moved. `commit_txn_batch_result` is in `crates/medulla-table-store/src/tables/store.rs:2033`. The SQL commit caller is `crates/medulla-handler-query-sql/src/query/sql_catalog.rs:269`. `CdcHub::emit` is in `crates/medulla-server-cdc/src/cdc.rs:269`.
- Decision: R009, R010.1 and R010.2 depend on R015.1 and R015.2. They are not in the first slice.
- Finding: `CdcKind` carries `InsertRow`, `UpdateRow` and `DeleteRow` (`crates/medulla-query-types/src/wire_streaming.rs:17`). `CdcHub::emit_row_changes` publishes them (`crates/medulla-server-cdc/src/cdc.rs:383`).
- Finding: `commit_txn_batch_result` is in `crates/medulla-table-store/src/tables/store.rs:2298`. `CdcHub::emit` is in `crates/medulla-server-cdc/src/cdc.rs:325`.
- Decision: R009, R010.1 and R010.2 depend on MEDULLA-ENGINE-PARITY-R015.1 and R015.2, which own these events. This spec adds no second row-change path.

### D-3. `CREATE MATERIALIZED VIEW` is owned by the parity spec

- Finding: `classify_create_view` classifies a materialized view as `CreateMatView` and refuses the `OR REPLACE` form (`crates/medulla-sql-lang/src/sql/classify.rs:2532`).
- Finding: `create_matview_txn` stores the result table, its rows and the spec in one transaction (`crates/medulla-table-store/src/tables/matview.rs:66`).
- Decision: R009 depends on MEDULLA-ENGINE-PARITY-R014.1 and R014.2 for the catalog, the result table and the refresh path.

### D-4. SQL maintenance runs inside the writing transaction

- Decision: `maintain_views` runs in `apply_mutation_txn_ops_with_crashpoints`, in the same store write transaction.
- Rationale: the view commits with its inputs, so no read sees a base change without its view change. No stale flag and no wait exist.
- Alternative considered: maintain after the commit from the change feed. Rejected: a reader may see the new base rows and the old view.

### D-5. Boot reseeds; it does not resume stored operator state

- Finding: the change ring is in memory, and `GraphCore::version` lives in `crates/medulla-graph-core/src/graph/core_cache.rs:47`, also in memory. A stored state has no durable position to resume from.
- Decision: R006 compiles and reseeds every plan view on boot.
- Alternative considered: resume from the stored state at a durable position. Rejected until a durable change position exists; resuming without one may skip changes.

### D-6. Spill reuses the existing operator-state table

- Decision: spill writes whole-view state to `MATVIEW_OPERATOR_STATE` and reloads it by key.
- Rationale: the table is already registered in the owner registries and survives backup. A new table needs three registry entries.
- Alternative considered: per-key spill inside each operator. Rejected: every change would need a store read in the change path.

### D-7. Demote, not refuse, when a view breaks a budget or a check

- Decision: a plan view that overflows, exceeds its ceiling or fails a shadow check moves to recompute mode with a typed code.
- Rationale: the caller keeps a correct answer. The code is visible in `medulla_catalog.matviews` and in metrics. This is a capability mode, not a legacy path.
- Alternative considered: refuse the read. Rejected: a read would fail for a condition the engine can serve correctly.

### D-8. Exact types only for subtraction

- Decision: incremental `sum` and `avg` accept integers and decimals only. `min` and `max` accept floats because they need no subtraction.
- Rationale: float subtraction is not exact, so a maintained float sum drifts from a recompute.

### D-9. Refusal codes

- Finding: the wire refusal vocabulary is the closed enum `ServerErrorCode` (`crates/medulla-method-contract/src/contract/server_error_code.rs:8`). MEDULLA-ENGINE-PARITY-R014.1 and MEDULLA-FEDERATED-QUERY-R708.4 already add their codes there.
- Decision: every new code of this spec is a `ServerErrorCode` variant. The decision refusal taxonomy MEDULLA-DECISION-ENGINE-R010.100 covers decision outcomes only.

### D-10. No new served method

- Decision: status is the system table `medulla_catalog.matviews`, read through SQL. View changes use `CdcRead` on feed key `view:<name>`.
- Rationale: a new method needs a new generated client contract in every language. Arbora already serves `Sql` and `CdcRead` as generated operations (ARBORA-OPS-R018).

### D-11. UQL defines no views

- Finding: UQL is one read-only method (MEDULLA-FEDERATED-QUERY FQR-01).
- Decision: a plan view is defined by `PlanMatViewDefine` with the plan that UQL compiles to. UQL `EXPLAIN` reports maintainability (R001.8).

### D-12. Stages not filed

- Decision: event-time lateness and state collection by lateness are not filed. No consumer runs unbounded stream joins today. Incremental graph algorithms are not filed either; they are warm restarts, not view maintenance.

### D-13. The R016 rollup closes on its children

- Decision: `MEDULLA-INCREMENTAL-VIEWS-R016` closes when R016.1 and R016.2 pass. Its planned root test in the reasoning crate is not written. Each machine is proven in its own crate.

### D-14. Retraction keeps the delete-and-re-derive target

- Decision: R011.5 keeps delete and re-derive for every derivation. R011.6 rebuilds only for a missing reasoner.
- Finding: `retract_axioms` rebuilds when a role axiom is removed, when refined fillers exist, or when nothing is classified (`crates/medulla-reasoner/src/owl/retract.rs:31`).
- Rationale: that rebuild is an open gap of R011.5, and the computed status of R011.5 shows it. The Trigger and Outcome clauses state behaviour that holds in both paths.
- Cause: role pairs propagate up the role hierarchy and along chains that the over-delete never revisits (`crates/medulla-reasoner/src/owl/retract.rs:26`).

### D-15. SQL view feeds are an open gap of R010.3

- Decision: R010.3 covers the feeds of plan views and SQL views. `view_feed_graph` resolves plan views only, so a SQL view feed read refuses `MATVIEW_UNKNOWN` today. The R010.3 row names the gap. Its bound test covers plan views only.

### D-16. The consolidate budget stays

- Decision: R002.2 keeps its budget of `O(n log n)` in the delta size. `Delta::consolidate` merges by linear search today (`crates/medulla-types/src/delta.rs:98`). That gap belongs to R002.2.

### D-17. An extreme retraction reads the source table once per commit

- Decision: R012.2 states the code. The first extreme retraction of a commit reads the post-commit source table once. Each group folds its own rows.

### D-18. Unwired metrics and board counters stay on their rows

- Decision: `view_changes_applied` and `set_view_state_bytes` have no production caller, and the board reports zero shadow counts. R005.2 and R005.4 keep the specified behaviour. Their computed status shows the gap.

### D-19. Rows list the row-expression and corrupt-state refusals their path emits

- Finding: `RowExpr::eval` refuses with `ROW_EXPR_FLOAT`, `ROW_EXPR_NOT_DECIMAL`, `ROW_EXPR_OVERFLOW`, `ROW_EXPR_TYPE`, `ROW_EXPR_UNKNOWN_COLUMN` and `ROW_EXPR_UNSUPPORTED_VALUE` (`crates/medulla-table-catalog/src/matview_incremental.rs`).
- Finding: maintenance refuses a missing result table or a negative group count with `MATVIEW_STATE_CORRUPT` (`crates/medulla-table-store/src/tables/store/matview_maintain.rs:462`).
- Finding: these codes are text prefixes, not `ServerErrorCode` variants, so they break the D-9 rule.
- Decision: R009.1, R009.3, R009.4, R009.5, R012.2 and R013.2 list each code their path emits. `ROW_EXPR_DIVIDE_BY_ZERO` comes only from the `avg` division, so R009.1 and R009.3 omit it.
- Decision: moving these codes into `ServerErrorCode` is an open gap of R009.1 under D-9.

### D-20. A float extreme refuses the commit today

- Finding: `GroupState::apply` evaluates a `min` or `max` argument with `RowExpr::eval` (`crates/medulla-table-catalog/src/matview_incremental.rs`).
- Finding: `RowExpr::eval` refuses a float cell with `ROW_EXPR_FLOAT` (`crates/medulla-table-catalog/src/matview_incremental.rs`).
- Decision: R012.3 keeps float extremes as its target. The `ROW_EXPR_FLOAT` refusal of a float extreme is an open gap of R012.2, and R012.2 lists the code.

## Plan view output delta and the catalog scope (R005.3, R005.5, R010.1)

- Output delta: `Circuit::apply` finds the change of the result from the rows the delta names whenever the result is local to them, and by a full before/after diff otherwise (a `Limit`, or a stage that sources its own predicate because the prefix is empty). One rule, no second result computation; exact in both regimes.
- `medulla_catalog.matviews` shows the views over the graph the statement runs over. The request boundary has already admitted the caller to that graph and filtered its rows, so no second access check lives in the SQL crate. A statement with no graph shows none. Statements that read `medulla_catalog` bypass the cached SQL context because view status moves without a catalog write.
- Budget proof knobs: resident state is bounded by the sum of the per-view ceilings, so the proof sets the ceiling between one view's size and the largest view's size, above half of the 16 MiB budget minimum.

## Grounding

- Change entry: `CdcHub::emit` (`crates/medulla-server-cdc/src/cdc.rs:325`) calls `matview::note_change` and `matview::apply_delta_with_output` (`crates/medulla-server-cdc/src/cdc.rs:492`).
- Delta model: `ZRow` and `Delta` (`crates/medulla-types/src/delta.rs:34`, `crates/medulla-types/src/delta.rs:73`); `Delta::consolidate` (`crates/medulla-types/src/delta.rs:98`).
- Kernel: `Circuit::compile` (`crates/medulla-exec-incremental/src/incremental/circuit.rs`), `Circuit::apply` (`crates/medulla-exec-incremental/src/incremental/circuit.rs`), `Circuit::current` (`crates/medulla-exec-incremental/src/incremental/circuit.rs`). (row MEDULLA-INCREMENTAL-VIEWS-R017.1)
- Manager: `Mode` (`crates/medulla-server-cdc/src/matview/manager.rs:37`), `PlanMatViewManager` (`crates/medulla-server-cdc/src/matview/manager.rs:183`), `apply_delta` (`crates/medulla-server-cdc/src/matview/manager.rs:428`).
- Define path: `define_plan_matview` and `index_matview` (`crates/medulla-handler-txn/src/dist_compute.rs:436`, `crates/medulla-handler-txn/src/dist_compute.rs:475`); boot reload `reload_matviews` (`crates/medulla-handler-txn/src/dist_compute.rs:694`).
- SQL views: `maintain_views` (`crates/medulla-table-store/src/tables/store/matview_maintain.rs:564`), called by `commit_with_changes` (`crates/medulla-table-store/src/tables/store.rs:2433`); view rows publish through `publish_row_changes` (`crates/medulla-table-store/src/tables/store.rs:2351`).
- View feed: `view_feed_graph` (`crates/medulla-handler-query/src/streaming.rs:179`) and the `CdcRead` arm (`crates/medulla-handler-query/src/streaming.rs:607`).
- Closure: `refresh_one` (`crates/medulla-server-cdc/src/reasoning_cascade.rs:245`) and `retract_axioms` (`crates/medulla-reasoner/src/owl/retract.rs:24`).
- Refusal vocabulary: `ServerErrorCode` (`crates/medulla-method-contract/src/contract/server_error_code.rs`). (row MEDULLA-INCREMENTAL-VIEWS-R017.1)
- Lifecycles: `MATERIALIZATION_STATUS_MACHINE` (`crates/medulla-types/src/materialization_status_machine.rs:71`) and `MaterializationPhase` (`crates/medulla-core/src/registry.rs:102`).
- Cross-repo row: `ARBORA-OPS-R018` serves `CdcRead` and `Sql`; the seam is MEDULLA-INCREMENTAL-VIEWS-R010.4 with [contracts/view-change-feed.md](contracts/view-change-feed.md).
<!-- frag:MEDULLA-INCREMENTAL-VIEWS-R017.1 -->
- Incremental path: `crates/medulla-exec-incremental/src/incremental/circuit.rs:350` (`Circuit::compile`) and `:571` (`Circuit::recompute`); delta fold: `crates/medulla-server-cdc/src/matview/incremental.rs`.
- Dependencies: MEDULLA-FORMAL-VERIFICATION-R001.1, MEDULLA-FORMAL-VERIFICATION-R001.2.
<!-- /frag:MEDULLA-INCREMENTAL-VIEWS-R017.1 -->

## Assumptions

- A-1: The change ring and the graph version live in memory only. Status: resolved-by-fact `crates/medulla-graph-core/src/graph/core_cache.rs:47`. Decision: boot reseeds every plan view (D-5).
- A-2: The wire refusal vocabulary is one closed enum. Status: resolved-by-fact `crates/medulla-method-contract/src/contract/server_error_code.rs:8`. Decision: every new code is a `ServerErrorCode` variant (D-9).
- A-3: SQL row-change events exist for maintenance to read. Status: resolved-by-fact `crates/medulla-server-cdc/src/cdc.rs:383`. Decision: the parity spec owns them (D-2).
- A-4: A float sum drifts from a recompute. Status: decided D-8. Decision: incremental `sum` and `avg` accept exact types only.
- A-5: Arbora already serves `Sql` and `CdcRead`. Status: decided D-10. Decision: no new served method.

## Gap sweep

- crud: MEDULLA-INCREMENTAL-VIEWS-R001.6
- consumers: MEDULLA-INCREMENTAL-VIEWS-R010.4
- config: MEDULLA-INCREMENTAL-VIEWS-R007.2
- docs: MEDULLA-INCREMENTAL-VIEWS-R014
- observability: MEDULLA-INCREMENTAL-VIEWS-R005.4
- security-privacy: MEDULLA-INCREMENTAL-VIEWS-R005.3
- performance: MEDULLA-INCREMENTAL-VIEWS-R001.5
- deploy: MEDULLA-INCREMENTAL-VIEWS-R006
- non-goals: n/a: event-time lateness and incremental graph algorithms are not filed (D-12)

## Contradictions

- same-repo: C-1, C-2, C-3, C-4, C-5, C-6, C-7, C-9, C-10
- cross-repo-index: none found; `ARBORA-OPS-R018` exists in arbora and the seam contract names both rows
- constitution: C-8
- ecosystem-boundaries: none found; medulla owns view storage and query, and arbora serves the operations (D-10)
- C-1: `MEDULLA-INCREMENTAL-VIEWS-R016` names a planned root test in the reasoning crate, but its machines live in `crates/medulla-types/src/materialization_status_machine.rs:71` and `crates/medulla-core/src/registry.rs:102`. Resolution: decided D-13; see that decision above
- C-2: R011.5 required delete and re-derive for every derivation, but `retract_axioms` rebuilds for role axioms (`crates/medulla-reasoner/src/owl/retract.rs:31`). Resolution: decided D-14; R011.5 and R011.6 keep the target, R011.3 states the shipped call, and the clauses state the code
- C-3: R010.2 publishes SQL view rows to `view:<name>`, but `view_feed_graph` (`crates/medulla-handler-query/src/streaming.rs:179`) resolves plan views only. Resolution: decided D-15; see that decision above
- C-4: R002.2 budgets `O(n log n)`, but `Delta::consolidate` is a quadratic merge (`crates/medulla-types/src/delta.rs:98`). Resolution: decided D-16; see that decision above
- C-5: R012.2 budgeted a read of one group, but `recompute_group_extreme` reads the source table (`crates/medulla-table-store/src/tables/store/matview_maintain.rs:539`). Resolution: decided D-17; see that decision above
- C-6: R009.3, R010.2, R012.3, R013.2, R013.3 and R016.2 named moved files, old lines and renamed functions. Resolution: resolved MEDULLA-INCREMENTAL-VIEWS-R009.3; each row now cites the current file, line and function
- C-7: R005.2 and R005.4 specify counters and metrics that no production code updates (`crates/medulla-server-cdc/src/matview/manager.rs:157`). Resolution: decided D-18; see that decision above
- C-9: D-9 makes each refusal code a `ServerErrorCode` variant. The `ROW_EXPR_` codes and `MATVIEW_STATE_CORRUPT` are text prefixes (`crates/medulla-table-catalog/src/matview_incremental.rs`). Resolution: decided D-19; see that decision above
- C-10: R012.3 accepts float extremes, but maintenance refuses a float `min` or `max` with `ROW_EXPR_FLOAT` (`crates/medulla-table-catalog/src/matview_incremental.rs`). Resolution: decided D-20; see that decision above
- C-8: repository article R-III asks every row for budgets, and R016.1 and R016.2 had none. Resolution: resolved MEDULLA-INCREMENTAL-VIEWS-R016.1; R016.1 and R016.2 now state a budget and a benchmark

## Alternatives

- Children under MEDULLA-FEDERATED-QUERY-R708 and MEDULLA-ENGINE-PARITY-R014. Rejected: neither root test covers maintenance, and both specs predate the current standard (D-1).
- Maintain SQL views after the commit from the change feed. Rejected: a reader could see new base rows with the old view (D-4).
- Resume stored operator state on boot. Rejected: no durable change position exists, so a resume could skip changes (D-5).
- Per-key spill inside each operator. Rejected: every change would need a store read in the change path (D-6).
- Refuse the read of a view that breaks a budget. Rejected: the engine can still serve a correct answer in recompute mode (D-7).
- A new served status method. Rejected: it needs a generated client contract in every language (D-10).

## Review

- Author: spec-readiness author agent IV
- Reviewer: spec-readiness reviewer agent IV-R
- R-1: R009.1 listed `ROW_EXPR_DIVIDE_BY_ZERO`, which `RowExpr::eval` never emits, and missed five eval codes. Closed by: MEDULLA-INCREMENTAL-VIEWS-R009.1
- R-2: R009.3 missed `MATVIEW_STATE_CORRUPT` and the eval codes, and listed the `avg` division code. Closed by: MEDULLA-INCREMENTAL-VIEWS-R009.3
- R-3: R009.4 missed `MATVIEW_STATE_CORRUPT`, `ROW_EXPR_DIVIDE_BY_ZERO` and the eval codes. Closed by: MEDULLA-INCREMENTAL-VIEWS-R009.4
- R-4: R009.5 missed the eval, overflow and division codes that the initial fold emits at create. Closed by: MEDULLA-INCREMENTAL-VIEWS-R009.5
- R-5: R012.2 missed `MATVIEW_STATE_CORRUPT` and the eval codes, including `ROW_EXPR_TYPE` from `compare_values`. Closed by: MEDULLA-INCREMENTAL-VIEWS-R012.2
- R-6: R013.2 missed `MATVIEW_STATE_CORRUPT` from `maintain_join` and the eval codes. Closed by: MEDULLA-INCREMENTAL-VIEWS-R013.2
- R-7: the `ROW_EXPR_` codes and `MATVIEW_STATE_CORRUPT` are not `ServerErrorCode` variants, against D-9. Closed by: decided D-19
- R-8: a float `min` or `max` refuses the commit with `ROW_EXPR_FLOAT`, against the R012.3 target. Closed by: decided D-20
- R-9: R011.5 dropped its delete-and-re-derive target for every derivation and stated the rebuild instead. Closed by: MEDULLA-INCREMENTAL-VIEWS-R011.5
- R-10: R011.6 replaced its target of a rebuild only for a missing reasoner. Closed by: MEDULLA-INCREMENTAL-VIEWS-R011.6
- R-11: R009.4 named `apply_group_delta`, which the code lacks; `maintain_one` calls `GroupState::apply`. Closed by: MEDULLA-INCREMENTAL-VIEWS-R009.4
- R-12: R012.2 named the same absent `apply_group_delta` in its caller chain. Closed by: MEDULLA-INCREMENTAL-VIEWS-R012.2
- R-13: 27 rows wrote `Depends:` with short IDs; every ID is now written in full. Closed by: MEDULLA-INCREMENTAL-VIEWS-R001.3
- R-14: of 34 folded `Depends:` lines, 31 repeat their row and one lists the R016 children. Two are wrong copies. Closed by: MEDULLA-INCREMENTAL-VIEWS-R016.2
- R-15: the dropped copies sat under R016.1 (`none`) and R016.2 (the R015 list). Dropping them is correct. Closed by: MEDULLA-INCREMENTAL-VIEWS-R016.1
- R-16: no `Depends:` cycle exists, every ID resolves, and each rollup lists exactly its children. Closed by: MEDULLA-INCREMENTAL-VIEWS-R016
- R-17: escaped pipes in code spans gave R002.1, R009.2 and R011.4 more than three cells. Closed by: MEDULLA-INCREMENTAL-VIEWS-R009.2
- R-18: row prose named a metrics product, a test library, a parser library, a wire library and a binary format. Closed by: MEDULLA-INCREMENTAL-VIEWS-R005.4
- R-19: R013.3 gained a sentence of 27 words. Closed by: MEDULLA-INCREMENTAL-VIEWS-R013.3
- R-20: C-3, C-4, C-5 and C-7 hold against the cited code lines. Closed by: MEDULLA-INCREMENTAL-VIEWS-R010.3
- R-21: the renumbering of T74-T76 to T074-T076 breaks no reference; no file names the old task IDs. Closed by: MEDULLA-INCREMENTAL-VIEWS-R016
