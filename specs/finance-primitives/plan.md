# MEDULLA-FINANCE-PRIMITIVES — Implementation plan

Governing spec: [spec.md](spec.md). Rows: [requirements.md](requirements.md).

## Summary

Medulla is the one authority for typed finance facts, fixed-point portfolio accounting, strategy evaluation, sealed backtest evidence and informational advice. Every served operation enters at the dispatch boundary of `crates/medulla-server-router`, passes `crates/medulla-server-graph` and reaches one of two handler paths. Stateless numeric and market calculations run in `crates/medulla-handler-compute`. Record, accounting, alert and proposal operations that need the graph core run in `crates/medulla-handler-graph`. Shared kernels live once in `crates/medulla-numeric`; the finance crates are callers. The work extends existing owners first: `finance-v1` ontology and shapes, `crates/medulla-finance-market` for `BacktestRun` and `AnalysisSnapshot`, `crates/medulla-finance` for lot accounting and `crates/medulla-finance-quant` for factor, leverage and execution kernels.

```text
arbora (admission, auth, principal) --> medulla dispatch
  FinanceMarket / NumericEvaluate / FinanceRecordPut,Get / FinanceAlertRaise / FinanceOrderStage,Promote
    stateless  --> medulla-handler-compute  finance/routes.rs --> medulla-finance-market, -quant, medulla-numeric
    graph core --> medulla-handler-graph    gateway route FinanceRecords / terminal.rs read chain
                      --> medulla-finance, SHACL validation, MutationBatch, outbox
```

## Technical Context

- **Language/Version**: Rust 2021 edition on the pinned toolchain of `rust-toolchain.toml`; Python 3.14 (floor 3.12) for served client tests.
- **Primary Dependencies**: The workspace crates named in Project Structure and the standard library. No broker, market or model service.
- **Storage**: The engine graph store holds immutable source records and sealed results through the mutation gateway. Derived series state uses the existing derived-state commit. The finance outbox holds event intents.
- **Testing**: Rust unit tests per crate, served Rust tests under `tests/` through signed dispatch, and `tests/test_finance_record_client.py` for the client.
- **Target Platform**: Linux x86_64 and aarch64 hosts without AVX2 assumptions; the pinned soft-float kernel and fixed-point money keep digests bit-identical.
- **Project Type**: Library crates and server handler crates.
- **Performance Goals**: Each served kernel names its budget in its row; the hot-path rows (`MEDULLA-FINANCE-PRIMITIVES-R002.10`, `MEDULLA-FINANCE-PRIMITIVES-R613.6`, `MEDULLA-FINANCE-PRIMITIVES-R018.6`) hold the latency measurements.
- **Constraints**: Tenant visibility precedes every read or count. No binary float in a persisted monetary result. Each refusal has one stable code. No version suffix in a name. No second state store.
- **Scale/Scope**: The 164 leaf rows of `requirements.md` over 6 user stories and 15 `FR-` labels.

**Knob convention.** An engine knob named `knob x.y` in this spec's rows is a typed field of the server configuration, read from the command line or from the environment variable `MEDULLA_<NAME>` (the dotted name upper-cased, dots as underscores) and bounds-checked at startup: a value outside the stated range refuses startup with the knob name. Decision knobs are the exception and live only in the `MEDULLA-DECISION-ENGINE-R179` registry. Rows do not restate this.

## Constitution Check

- **R-I. The engine is native Rust and the only fact store**: pass. Every row lands in a Rust crate and the engine store.
- **R-II. Every wait has a deadline**: pass. Root searches, filters and simulations carry explicit iteration or step bounds.
- **R-III. Every row sets budgets and names a benchmark**: pass. Hot-path rows hold the budgets.
- **R-IV. Crates are small, layered and cut over hard**: pass. Rows name post-split crates; `medulla-handler-graph` calls the kernel crate `medulla-decision-outcome-types`, not a sibling handler crate; retired `Finance<Kernel>` methods are deleted in the same release.
- **Organization standards**: pass. Rows follow the spec standard and ecosystem boundaries.

## Project Structure

```text
crates/medulla-core/ontology/finance-v1.ttl, finance-v1.shapes.ttl   existing: classes and shapes, extended
crates/medulla-finance-types/src/wire_finance.rs                              existing: record kinds, policy, version gate
crates/medulla-types/src/numeric_kernel.rs                            new: NumericEvaluateOp, output, refusal
crates/medulla-finance-types/src/finance_event_envelope.rs                    existing: alert envelope
crates/medulla-numeric/src/evaluation/, series/, calibration/         existing and new: shared kernels
crates/medulla-finance/src/                                           existing: lot accounting, import, golden fixtures
crates/medulla-finance-market/src/market/                             existing: BacktestRun, AnalysisSnapshot, digest
crates/medulla-finance-quant/src/                                     existing: factor, leverage, execution kernels
crates/medulla-handler-compute/src/finance/, numeric.rs                     existing and new: stateless handlers
crates/medulla-handler-graph-gateway/src/graph_ops/finance_records.rs               new: record, factor and import handlers
crates/medulla-handler-graph-operations/src/graph_ops/finance_accounting.rs            new: projection handler
crates/medulla-handler-graph-operations/src/graph_ops/finance_alerts.rs                new: alert transaction handler
crates/medulla-handler-graph-gateway/src/graph_ops/finance_order_proposal.rs        new: stage and promote
crates/medulla-protocol-types/src/protocol/method/                    existing: Method variants
crates/medulla-server-router/src/dispatch/router.rs                   existing: dispatch
tests/                                                                existing and new: served tests
```

New files that rows add are marked `new` in their own `Shape:` sentence.

## Phase 0: Research

No unknowns; no research.md.

## Phase 1: Design

Design answers:

- **Owner.** Medulla. Typed finance facts and deterministic calculations live in `crates/medulla-handler-compute` (`src/finance.rs`, `crates/medulla-handler-compute/src/finance/routes.rs`); the evaluation registry in `crates/medulla-numeric`; served methods in `crates/medulla-server-router` and `crates/medulla-server-graph`; the `finance-v1` ontology in `crates/medulla-core`.
- **Cohesion.** One `finance-v1` vocabulary and one calculation pass, so every displayed number resolves to its source and as-of time through the same sealed-record guard and graph authorization.
- **Dependency direction.** The handler crates point down to `medulla-numeric`, `medulla-protocol-types` and `medulla-core`; bars stay in the time-series store and are never copied into graph nodes.
- **Interface depth.** Extend the existing `FinanceMarket` operations (resolve revisions, compute indicators, seal backtests and snapshots) rather than adding methods; each new primitive is one case in the existing operations.
- **Special cases.** The digest is canonical before hashing (serialization, floating point and timestamps normalized); the SuperTrend/ATR companion in Pine produces the same signal transitions from the same checked-in bar fixture and parameter version; duplicate finance classes fold into `finance-v1` and are removed.
- **State.** The graph holds account, strategy and sealed records; bars live in the time-series store; calculations keep no state between calls.
- **Environment.** No environment reads: parameter versions and knob defaults are data; comparative builds are checked in as fixtures, not configuration.


The rules below bind every row.

1. **One money rule.** Money, quantities, rates and FX use checked fixed-point with explicit scale and rounding. No binary float enters a persisted monetary result. Statistical kernels may use controlled numeric code, but monetary inputs and outputs stay fixed-point.
2. **Append-only source facts.** An activity or reference revision carries an effective time and a `known_at` time. A correction supersedes a prior version; replay at an earlier `known_at` sees the prior one. The activity journal is authoritative for holdings and a `Position` is a discardable projection.
3. **One kernel authority.** `crates/medulla-numeric` holds each generic kernel once. Callers reach it through `NumericEvaluate`, UQL `DERIVE`, `SKILL` and `EVALUATE`, or a derived series. A finance wrapper over a kernel is deleted.
4. **Served proof.** A behaviour row is VERIFIED only by a test that enters through signed dispatch with a tenant and principal context. A unit test alone proves a shape, not a row.
5. **Gateway route for records.** `FinanceRecordPut`, `FinanceRecordGet`, `FinanceFactorRecord`, the tracker import and the alert, receipt and proposal methods are gateway-routed through the `FinanceRecords` route into the handler modules of `crates/medulla-handler-graph/src/graph_ops/`; the stateless `crates/medulla-handler-compute/src/finance/routes.rs` has no graph core and takes none of them.
6. **Sealed evidence.** `BacktestRun`, `AnalysisSnapshot` and `OrderProposalSnapshot` are sealed classes; a generic node write cannot overwrite them.
7. **Trust boundary.** A recommendation and a `ProposedAction` are data. The protocol has no generic execute conversion, no broker credential and no write-back to an external source. Live leveraged orders need a per-instrument policy and designated approvers.
8. **Wire changes.** The Rust serde types are the only wire source. A wire change names the changed type and its served test. An unknown version fails closed.
9. **Owners.** A medulla row keeps the fact, record and calculation side. Served, client and connector parts live in the owner's spec and link by ID.

Data entities are in [data-model.md](data-model.md). The shortest served proof is in [quickstart.md](quickstart.md). Each seam to another repository has a document in `contracts/`.

## Phase 2: Task approach

`tasks.md` holds one task per leaf row in table order, producer first. A record or kernel type precedes the rows that wire it. A row lands in one slice with its caller, so no type lands without a production caller. Tasks of different crates run in parallel; tasks that edit the same `Method` enum file serialize.

## Complexity Tracking

none

## Build contract

- `cargo clippy --workspace --all-targets -- -D warnings` and `cargo fmt --check` pass for every touched crate.
- The architecture, complexity and duplication gates of `.config/pre-commit.yaml` pass with no baseline entry and no suppression.
- Each hot-path row measures its latency budget on the reference host.
- A public item in a finance crate has a non-test caller under a handler or server crate. `MEDULLA-CONTRACT-R055` gates this.
- Spec rows pass `spec-standard`, `plan-conformance` and `spec-decomposition` with zero findings.
- Dispatch stays in `crates/medulla-server-router`; a handler crate never calls a sibling handler crate.

## Production caller chain

- `Method::FinanceMarket` (signed dispatch, `crates/medulla-server-router/src/dispatch/router.rs::dispatch_request_method_inner`) to `dispatch_graph_op` (`crates/medulla-server-graph/src/dispatch/graph_pipeline.rs`) to `crates/medulla-handler-compute/src/finance.rs::try_handle` to `finance/routes.rs::try_handle` to `finance/market.rs::handle_market` to `crates/medulla-finance-market/src/market/backtest_run.rs::seal` and the indicator, strategy and snapshot code.
- `Method::NumericEvaluate` to `crates/medulla-handler-compute/src/numeric.rs` (new) to `crates/medulla-numeric/src/evaluation/registry.rs::evaluate` (new).
- `Method::FinanceRecordPut`, `FinanceRecordGet` and `FinanceFactorRecord` to `crates/medulla-server-mutation/src/mutation/plan.rs::is_gateway_routed` to `crates/medulla-handler-graph-gateway/src/graph_ops/gateway.rs::try_handle_gateway` to `gateway_graph_routes.rs` (`Route::FinanceRecords`, new) to `crates/medulla-handler-graph-gateway/src/graph_ops/finance_records.rs` (new).
- Position and regime reads to `crates/medulla-handler-graph/src/graph_ops/terminal.rs` (`try_handle_finance` arm, new) to `finance_accounting.rs::handle_project` and `finance_regime.rs::handle_regime_forecast` (new) to `crates/medulla-finance/src/lot_accounting.rs::apply_activities` and `crates/medulla-numeric/src/series/hmm.rs`.
- `FinanceAlertRaise` to the gateway route to `finance_alerts.rs::raise` (new) to the owner transaction and outbox.
- `FinanceOrderStage` and `FinanceOrderPromote` to the gateway route to `finance_order_proposal.rs` (new) to the sealed-record guard in `crates/medulla-mutation-types/src/sealed_record.rs`.
- `TsAppend` to `crates/medulla-handler-txn/src/timeseries/derived.rs::maintain_one` to `crates/medulla-tsdb/src/derive/maintain.rs::DerivedState::advance` for the state-space models.
- Obsolete paths to delete: the 14 `Finance<Kernel>` methods, their route arms, capability lines and the wrappers in `crates/medulla-finance-market`, once `NumericEvaluate` lands.

### Withdrawn verification evidence

- `MEDULLA-FINANCE-PRIMITIVES-R002.1`: The row was named by a commit that filed or progressed it without landing the proof its tests name; acceptance stays open until those planned tests are written and bound.
- `MEDULLA-FINANCE-PRIMITIVES-R009.2`: The row was named by a commit that filed or progressed it without landing the proof its tests name; acceptance stays open until those planned tests are written and bound.

### Amendments 2026-12-18 (3.3.7 hardening of the numeric, margin and proof rows)

Each decision below was taken in the row; the rejected alternative is stated once.

- `NUMERIC_EVALUATE_OPS` becomes a slice and each op row appends its own name at a fixed index (garch_fit 17 to sqrt_impact 31). Rejected: a fixed-length array of 32 names that lands once, because it names ops no row has built yet.
- The Ledoit-Wolf intensity uses the divisor-T sample covariance in its moments and the divisor-(T-1) covariance in the result, as the R002.1.16 row states. Rejected: one covariance for both, because the published intensity formulas assume the divisor-T moments.
- Cointegration critical values come from the MacKinnon (1991) two-variable response surface, not the one-variable table of the plain ADF kernel. Rejected: reusing the one-variable values, which over-reject on regression residuals.
- Sharpe significance reports the p-value of the plain t-statistic and the Bartlett-adjusted standard error separately. Rejected: one adjusted p-value, because it hides which correction moved the answer.
- The simulation kernel returns a digest (SHA 256) of the path bytes so that cross-host determinism is checked by one string. Rejected: comparing every float in the test, which gives a failure no cause.
- Continuous Kelly is the new method `FinancePositionSizeContinuous`, not a flag on `FinancePositionSize`. Rejected: a flag, because it changes a released request shape.
- The option add-ons ride the R907 method as optional request fields and always-present `rho`, because R907 and the add-ons ship in one release. Rejected: a separate method, which would repeat the price path.
- Margin wire types live in `crates/medulla-result-types/src/compute_result/margin.rs` because the protocol crate cannot depend on `medulla-finance-quant` and request enums already live in the result-types crate. Rejected: `leverage.rs`, which would put the wire types behind the engine crate.
- The track-record verdict takes kernel numbers from its handler instead of calling kernels itself. Rejected: calling `medulla-finance-quant` from `medulla-finance-market`, which creates a dependency cycle.
- The propose-only invariant is enforced by a read method a venue connector calls before it places (`FinanceOrderPlacementCheck`) and a census test of served method names. Rejected: a placement method in the engine, which would put execution inside the engine.
- The survivorship record moves its digest domain to v2. Rejected: keeping v1 with an optional field, because a record sealed before the change would verify under a rule it never met.

## Cross-repo seams

- Market operations over finance records, positions and strategies: `MEDULLA-FINANCE-PRIMITIVES-R004.3.2` provides, `ARBORA-DATA-MARKET-R003` consumes. Contract: [arbora-market-operations.md](contracts/arbora-market-operations.md).
- Numeric kernel evaluation for connector analyses: `MEDULLA-FINANCE-PRIMITIVES-R002.2.5` provides, `SCION-FINANCE-SOURCES-R902` and `EMERALD-OPS-R007` consume. Contract: [numeric-evaluate-clients.md](contracts/numeric-evaluate-clients.md).
- Order proposal staging and promotion: `MEDULLA-FINANCE-PRIMITIVES-R015.1` provides, `ARBORA-DATA-MARKET-R007` and `SCION-GOVERNED-WRITEBACK-R001` consume. Contract: [order-proposal-admission.md](contracts/order-proposal-admission.md).
- Banking risk calculations: `MEDULLA-FINANCE-PRIMITIVES-R901` provides, `ARBORA-DATA-MARKET-R003.14`, `SCION-FINANCE-SOURCES-R904` and `EMERALD-OPS-R013` consume. Contract: [banking-risk-operations.md](contracts/banking-risk-operations.md).

- Forecast samples (`MEDULLA-FINANCE-PRIMITIVES-R902`): `ForecastSample` is ingested through `SourceIngest` and stored with `probabilistic = true`. `FinancePositionSize.series_revision` and a backtest draft's data revisions are checked by `finance_forecast_gate::refuse_probabilistic_input` before the pure kernels; a forecast revision is refused with `PROBABILISTIC_INPUT_REFUSED`. Contract: [forecast-sample-ingest.md](contracts/forecast-sample-ingest.md).
