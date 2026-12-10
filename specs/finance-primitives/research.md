# Research and decisions: finance primitives

## Kernel locations (R002.1.11 to R002.1.14)

Decision: the Kalman, Ornstein-Uhlenbeck, ADF and regime kernels live where they already
are: `series/kalman.rs` (the filter), `evaluation/statarb.rs` (log-variance Kalman volatility,
ADF, OU) and `evaluation/regime_hmm.rs` (Baum-Welch and Viterbi). The row text named new
files (`series/ou.rs`, `evaluation/stationarity.rs`, `series/hmm.rs`); splitting working
code across new files adds churn and no behaviour, so the L1 tests bind to the real files.
The finance crate keeps no copy and no re-export: `medulla-finance-quant` calls
`medulla_numeric` directly, and the alias-removal rows (R002.2.2.x) retire the finance Methods.

## Refusal codes

- Kalman: a filter whose q, r and initial variance (or measurement coefficient) are all
  zero has no innovation variance and refuses `KERNEL_SINGULAR`; a negative q, r or p0
  refuses `KERNEL_PARAM_INVALID`. Zero q is a valid constant-state model, so "not positive"
  in the row means "negative".
- OU: a fitted AR(1) coefficient outside (0, 1) refuses `KERNEL_SINGULAR` instead of the
  old silent fallback to theta = 1/dt.
- ADF: `max_lag` above n/4 refuses `KERNEL_PARAM_INVALID`.
- Regime HMM: more than `MAX_REFIT_OBSERVATIONS` (100000) observations refuse
  `KERNEL_STATE_BUDGET`; the work budget still applies.

## Brier caller migration (R002.2.1.10)

Decision: the wrapper `quant::brier_score` (truncate to the shorter array, zero fallback) is
deleted. The retained `Method::FinanceBrierScore` arm calls the registry's `brier` op and
maps a kernel refusal to `INVALID_ARGUMENT` with the stable code first. Removing the Method
itself is R002.2.2.10 (a wire change with generated clients), which keeps its own test.

## Golden fixtures name published data (R013.2.2, R013.2.3, R013.2.5)

Decision (owner rule FIN-R013.2.6): a golden fixture is either computed in the test by an
independent oracle that implements the published formula, or typed from a published table
with its source cited here. Each family's `manifest.json` records the source identifier,
version, as-of time, session, currency, scale and rounding; its SHA-256 digest is computed
over `vectors.json` at test time.

- `corporate_action`: oracle of the split and dividend formulas (source id
  `urn:medulla:oracle:split-and-dividend-formula`, version 1). Quantity scales by `to/from`,
  basis is preserved, dividend cash is open quantity times the per-share amount; a corrected
  split is a higher revision known later, so the `known_at` filter picks the revision.
- `dst_session`: expected labels typed from the published regular hours (09:30 to 16:00
  local, pre-market from 04:00, post-market to 20:00) and the 2026 United States daylight-saving
  transition instants (source id `urn:medulla:published:us-equity-regular-hours`, version 1).
- `futures_roll`: oracle of the roll formula (source id
  `urn:medulla:oracle:futures-roll-formula`, version 1): roll cash is quantity times multiplier
  times the settlement difference; position value is quantity times multiplier times the
  successor settlement.

## Accounting projection (R013.2.6)

Decisions: the projection supports `fifo` and `lifo`; average cost and specific lot answer
`BASIS_POLICY_UNSUPPORTED` until a policy row defines their election input. Corporate actions
are `Activity` records of kind `split` or `dividend` resolved with `corporate_actions::resolve`
(identity is listing and effective time; a higher revision known later supersedes). At one
instant a corporate action applies before a trade. A futures roll is a `transfer_out`
`Activity` that names its successor contract and carries both contracts' settlement, expiry,
tick size and multiplier; it adds roll figures and does not alter the lot ledger.

## Regime forecast: pinned model, gate and sizing (R002.11)

- Decision: the pinned model is a finance-v1 record kind `RegimeModel` written through `FinanceRecordPut`, because the served record path already owns tenant scope, shape validation, record heads and the audit trail; a second store or a new write method would duplicate it (R002.11.0). A put replaces the node, so the stored revision is the single pin and an older revision is stale.
- Decision: `forecast` lives in `crates/medulla-numeric/src/evaluation/regime_forecast.rs` beside the HMM fit in `evaluation/regime_hmm.rs`, which is where R002.1.14 placed the fit; it is the single owner of the multi-step transition powers. The wire types live in `crates/medulla-types-contract/src/regime_forecast.rs` so `numeric_kernel.rs` stays under the file-size limit.
- Decision: the held-out samples and the calibration policy travel on the forecast request, because the handler is a stateless read of the pinned model and the gate must be reproducible from the request alone; the result carries a dataset digest and the policy digest.
- Decision: a failed threshold is a result (`passed: false`), a malformed input is a refusal, and the sizing input abstains (`SIZING_ABSTAIN`, reason first in the detail) when any horizon failed, the digest differs from the recomputed forecast, a state has no weight, or the capped figure exceeds the risk cap. No sizing value is returned on abstention.
- Decision: `finance.regime_forecast.max_brier` is the ceiling of a policy threshold (the largest possible Brier score); the threshold is never defaulted from it.

## State-space filter home (decided 2026-11-13)
The matrix recurrence, the four profile constructors, the innovation-shift detector and the robust update live on `StateSpaceFilter` (`crates/medulla-numeric/src/series/state_space.rs`, re-exported from `series/kalman.rs`). The scalar `Kalman` keeps its fields and serialised form, so `Spec::KalmanLevel` and `Spec::KalmanBeta` checkpoints stay bit-identical; one recurrence, no second state store. Each operation computes into locals and commits at the end, so every refusal leaves the filter unchanged. The detector phase is the explicit machine `innovation_shift` (Seeding, Armed, Cooldown) with one transition function. Retunes scale `R` uniformly, so the eigenvalue bounds of the model revision are bounds on the cumulative scale (1/16 to 16 by default; `Fixed` in this release). Parameter digests are FNV-1a 64 fingerprints over the bit patterns of `R`.

## State-space series storage and refusals (R002.4, R002.9)
A state-space series keeps its model, checkpoint, last observation and cursor in the series metadata as one `StateSpaceState` blob behind the magic `MSS1`; ordinary derived states keep their layout, so no stored layout changes. Source fields carry the measurement then, for every profile but volatility, the design row. A late or changed point before the cursor is refused `STATE_RETRY_CONFLICT`; a different model over a held checkpoint is `STATE_CHECKPOINT_STALE`; a source too narrow or missing is `STATE_SCHEMA_UNAVAILABLE`. An append that would consume more than the retained window refuses whole (`KERNEL_STATE_BUDGET`) and keeps the prior checkpoint; re-defining the series catches up one window per call.

## Forecast samples are never kernel input (R902)
- Decision: the revision check runs router-side, before the pure finance arm, because the stateless handler has no graph. It lives in `medulla-h-graph` beside the other finance graph handlers and reads through the caller's read authority: a revision the caller cannot see is treated as absent, so the refusal never confirms a node's class to a caller who cannot read it.
- Decision: the check keys on the stored `type` property, the one field every source-ingested node carries, so no second flag or registry exists. Admission writes `probabilistic = true` from the typed sample, never from the mapped payload, so a source cannot store a forecast as deterministic.
- Decision: the sizing request names its revision with `series_revision`; a backtest names its revisions in the draft it already carries (`data_revisions[].source_revision`), so no backtest field is added.
- Decision: a forecast enters decisions only through `ForecastSample::decision_evidence`, which is evidence class `Claim` with the premise `forecast:seed=<n>`.

## Grounding

- Served chain: `crates/medulla-server-router/src/dispatch/router.rs:371` (`dispatch_request_method_inner`) reaches `crates/medulla-server-graph/src/dispatch/graph_pipeline.rs:91` (`dispatch_graph_op`).
- Stateless finance arm: `crates/medulla-server-graph/src/dispatch/graph_pipeline/pipeline.rs:41` (`route_gateway_and_stateless_domains`) calls `crates/medulla-h-compute/src/finance.rs:25` (`try_handle`).
- Finance routes: `crates/medulla-h-compute/src/finance/routes.rs:124` (`try_handle`) and `crates/medulla-h-compute/src/finance/market.rs:106` (`handle_market`).
- Numeric door: `crates/medulla-h-compute/src/numeric.rs:86` (`handle_numeric_evaluate`) calls `crates/medulla-numeric/src/evaluation/registry.rs:151` (`evaluate`), owned by MEDULLA-FINANCE-PRIMITIVES-R002.2.5.
- Sealed runs: `crates/medulla-finance-market/src/market/backtest_run.rs:187` (`seal`) hashes with `crates/medulla-finance-market/src/market/digest.rs:23` (`of_json`), owned by MEDULLA-FINANCE-PRIMITIVES-R001.
- Pinned digest: `crates/medulla-finance-market/src/market/record_tests.rs:405` (`PINNED_RUN_DIGEST`).
- State-space home: `crates/medulla-numeric/src/series/state_space.rs:505` (`StateSpaceFilter`).
- Regime forecast: `crates/medulla-numeric/src/evaluation/regime_forecast.rs:104` (`forecast`) and `crates/medulla-types-contract/src/regime_forecast.rs` (`SIZING_ABSTAIN`).
- Forecast evidence: `crates/medulla-types/src/finance_forecast.rs:175` (`decision_evidence`), owned by MEDULLA-FINANCE-PRIMITIVES-R902.
- Record authorization: `crates/medulla-server-router-arms-request-boundary/src/dispatch/request_boundary/authorization.rs` gates `FinanceRecordPut` for `TradingPolicy`.
- Ontology: `crates/medulla-core/ontology/finance-v1.ttl:1` holds the finance classes once.
- Cross-repo callers: `ARBORA-DATA-MARKET-R003`, `ARBORA-DATA-MARKET-R003.9` and `ARBORA-DATA-MARKET-R007.3` exist in the cross-repo row index.

## Assumptions

- A-1: The numeric kernels have one home in `medulla-numeric`. Status: resolved-by-fact `crates/medulla-numeric/src/evaluation/registry.rs:151`. Decision: every finance caller reaches a kernel through the registry.
- A-2: The finance crates keep no re-export of a numeric kernel. Status: resolved-by-fact `crates/medulla-finance-quant/src/quant.rs:36`. Decision: the crate re-exports only its own modules.
- A-3: The engine never places an order and never writes back to a portfolio source. Status: decided D-1. Decision: an order stays a proposal record, and an import is one-way.
- A-4: Rows without a stated latency budget are bounded pure functions. Status: decided D-2. Decision: the budget rows named in D-2 hold the measured and fixed budgets.

## Gap sweep

- crud: MEDULLA-FINANCE-PRIMITIVES-R004.1
- consumers: MEDULLA-FINANCE-PRIMITIVES-R002.3
- config: MEDULLA-FINANCE-PRIMITIVES-R002.11.3
- docs: MEDULLA-FINANCE-PRIMITIVES-R002.3
- observability: MEDULLA-FINANCE-PRIMITIVES-R011.1
- security-privacy: MEDULLA-FINANCE-PRIMITIVES-R904
- performance: MEDULLA-FINANCE-PRIMITIVES-R002.10
- deploy: n/a: the rows ship inside the engine binary and add no deployable unit
- non-goals: MEDULLA-FINANCE-PRIMITIVES-R012.1

## Contradictions

- same-repo: C-1, C-2, C-5, C-6, C-7, C-8, C-9, C-10, C-11, C-12
- cross-repo-index: none found; every `ARBORA-`, `SCION-` row this spec names exists in the cross-repo row index
- constitution: C-3, C-4
- ecosystem-boundaries: none found; medulla owns the records, kernels and decisions. Arbora owns the served operations, and connectors own source calls
- C-1: The Kernel locations note said `medulla-finance-quant` re-exports the numeric kernels, but the crate holds no such re-export. Resolution: resolved `crates/medulla-finance-quant/src/quant.rs:36`; the note now states the current code.
- C-2: The caller chains cite stale line numbers and names, for example `router.rs` (:208) for `dispatch_request_method_inner`. Resolution: resolved `crates/medulla-server-router/src/dispatch/router.rs:371`; the rows now cite current lines, `finance_factors.rs::record`, `handle_forecast`, `handle_sizing` and `commit_gateway`.
- C-3: Constitution article R-III asks every row for a latency budget, a memory budget and a benchmark. Most rows state none. Resolution: decided D-2.
- C-4: Constitution article R-IV forbids a re-export that keeps an old path, but `crates/medulla-numeric/src/series/kalman.rs:9` re-exports `state_space`. Resolution: decided D-3.
- C-5: Rows MEDULLA-FINANCE-PRIMITIVES-R002.2.1.3, R002.2.1.4 and R002.2.1.6 to R002.2.1.9 ask callers for the checked kernels. The callers call the lenient kernels, for example `crates/medulla-finance-quant/src/factor.rs:145`. Resolution: decided D-4.
- C-6: The UQL rows R002.2.3.1 to R002.2.3.14 name `UQL_E_SERIES_ARG` and kernel codes. The parser refuses `UQL_E_SERIES_ARG` or `UQL_INVALID_RANGE`, and `EVALUATE` refuses `UQL_E_EVALUATE_KERNEL` (`crates/medulla-exec-incremental/src/exec/evaluate.rs`). Resolution: decided D-5.
- C-7: Row MEDULLA-FINANCE-PRIMITIVES-R010.1 refuses a US retail CFD regardless of policy. `check_approver` passes `is_cfd=false` (`crates/medulla-h-graph-gateway/src/graph_ops/finance_order_proposal.rs:411`), and every refusal maps to `ORDER_PROMOTION_VETOED`. Resolution: decided D-4.
- C-8: Row MEDULLA-FINANCE-PRIMITIVES-R010.2 names `LIMIT_BREACH`. A breach returns an abstained result, and stage refuses `ORDER_LIMIT_BREACH` (`crates/medulla-h-graph-gateway/src/graph_ops/finance_order_proposal.rs:232`). Resolution: decided D-5.
- C-9: Rows MEDULLA-FINANCE-PRIMITIVES-R002.6.2 to R002.8 put the profiles and the shift detector on the served path. Only `crates/medulla-numeric/src/series/state_space.rs:505` holds them. The served series path calls only `StateSpaceFilter::new` and `update` (`crates/medulla-tsdb/src/derive/state_space.rs:259`). Resolution: decided D-4.
- C-10: Row MEDULLA-FINANCE-PRIMITIVES-R002.9 returns maintenance refusals. `TsAppend` only logs them (`crates/medulla-h-txn/src/timeseries/derived.rs:192`). Resolution: decided D-4.
- C-11: Row MEDULLA-FINANCE-PRIMITIVES-R002.11.3 applies the risk cap. The code abstains with `RISK_CAP_EXCEEDED` (`crates/medulla-h-graph/src/graph_ops/finance_regime_gate.rs:281`), as the regime decision in this file states. Resolution: resolved `crates/medulla-h-graph/src/graph_ops/finance_regime_gate.rs:281`.
- C-12: Rows MEDULLA-FINANCE-PRIMITIVES-R012.1 and R012.2 name a served import method. Only the import functions exist (`crates/medulla-finance/src/ghostfolio_import.rs:30`). Resolution: decided D-4.

## Decisions

- D-1: The engine stores order proposals and imported activity only. It never sends an order and never writes back to a source.
- D-2: The latency budget and its benchmark live on MEDULLA-FINANCE-PRIMITIVES-R613.6. The fixed input, state and work ceilings live on MEDULLA-FINANCE-PRIMITIVES-R002.2.5 and MEDULLA-FINANCE-PRIMITIVES-R002.4. The hot-path rows MEDULLA-FINANCE-PRIMITIVES-R002.10 and MEDULLA-FINANCE-PRIMITIVES-R018.6 prove behaviour and state no budget. The other rows are bounded pure kernels or record checks.
- D-3: `series/state_space.rs` is the one home of the state-space filter. The re-export in `series/kalman.rs` has no consumer and goes in the next change that touches the file.
- D-4: The row text keeps the specified behaviour, and its bound test proves it. The readiness clauses state what the code does today. The gap stays open work of that row.
- D-5: The code's refusal codes govern. The readiness clauses name the codes the code returns, and the row keeps its planned codes as specified.
- D-6: Public prose names the capability, a portfolio tracker, and not the product. The module, its types, functions and bound tests still carry the product name. The spec cites them as code identifiers, because a bound test must name the real path. The rename is open work of MEDULLA-FINANCE-PRIMITIVES-R012.1.
- D-7: A rollup lists its children or no dependency, and a leaf depends only on what it calls. So MEDULLA-FINANCE-PRIMITIVES-R002.1 depends on none, and MEDULLA-FINANCE-PRIMITIVES-R002.2.5 drops it: the kernels plug into the registry. MEDULLA-FINANCE-PRIMITIVES-R002.5 drops MEDULLA-FINANCE-PRIMITIVES-R002.4, because the carriers exist before their ceilings. MEDULLA-FINANCE-PRIMITIVES-R011.2.1 drops MEDULLA-FINANCE-PRIMITIVES-R011.2.3, because the door calls the compiler.
- D-8: A 2026-12-10 comparison of the finance kernels with an external teaching library of standard formulas found four model gaps: GARCH(1,1) conditional variance, shrinkage covariance, European option pricing with implied-volatility inversion on the forward, and implementation shortfall. They are filed as MEDULLA-FINANCE-PRIMITIVES-R002.1.15, MEDULLA-FINANCE-PRIMITIVES-R002.1.16, MEDULLA-FINANCE-PRIMITIVES-R907 and MEDULLA-FINANCE-PRIMITIVES-R613.7 and implemented from the standard published formulas, not from that library's code. Every other formula it holds is already an engine kernel (Kelly, Sharpe and deflated Sharpe, value at risk, drawdown, the market-making quotes, VWAP and TWAP, the square-root impact, Kalman, ADF, OU half-life, the regime HMM, mean-variance) or is teaching material with no served caller (coupon collector, gambler's ruin, Taylor expansions, classification metrics).

## Alternatives

- Take that external library as a package dependency for the four gaps. Rejected: it is Python, the engine kernels are Rust, it is a one-day-old unpublished teaching repository, and each gap is a short closed-form or likelihood kernel that the registry serves once.
- New files `series/ou.rs`, `evaluation/stationarity.rs` and `series/hmm.rs` for the moved kernels. Rejected: the split adds churn and no behaviour.
- A second store or a new write method for the pinned regime model. Rejected: `FinanceRecordPut` already owns tenant scope, shape checks, record heads and audit.
- A per-kernel finance wrapper beside each numeric kernel. Rejected: a wrapper copies the maths and adds a second rounding convention.
- A second hasher for the sealed run digest. Rejected: `digest::of_json` already gives one canonical digest.

## Review

- Author: spec-readiness author agent FP
- Reviewer: spec-readiness reviewer agent FP-R
- R-1: Three dependency cycles hid behind relative IDs: R002.2.5 and R002.1, R002.4 and R002.5, and R011.2.1 to R011.2.3. Closed by: decided D-7
- R-2: The 64 stray `Depends:` lines folded into cells were compared with the base revision. No ID was lost or changed. Closed by: MEDULLA-FINANCE-PRIMITIVES-R002.6.1
- R-3: Row R012.1 named a third-party product in its prose. The prose now names the capability. Closed by: decided D-6
- R-4: Rows R002.1.2 and R750.751 held an escaped pipe, so a parser saw extra cells. Each row now has three cells. Closed by: MEDULLA-FINANCE-PRIMITIVES-R750.751
- R-5: R002.2.5 and the kernel rows called the served handler and registry new. Both exist at `numeric.rs:86` and `registry.rs:151`. Closed by: MEDULLA-FINANCE-PRIMITIVES-R002.2.5
- R-6: R011.2.1 to R011.2.3 called the alert door, the intent builder and the capability line new. All exist, and the capability line is in `domains/graph.rs:89`. Closed by: MEDULLA-FINANCE-PRIMITIVES-R011.2.3
- R-7: Caller chains cited drifted lines for `is_gateway_routed`, `ROUTE_MATCHERS`, `handle_append`, `try_handle_with_nonce` and the series arms. The rows now cite current lines. Closed by: MEDULLA-FINANCE-PRIMITIVES-R011.2.2
- R-8: C-8 cited the limit checker for `ORDER_LIMIT_BREACH`, but the stage code refuses it. Closed by: MEDULLA-FINANCE-PRIMITIVES-R010.2
- R-9: C-11 cited the sizing handler for the risk cap, but the gate module abstains. Closed by: MEDULLA-FINANCE-PRIMITIVES-R002.11.3
- R-10: C-9 said no served caller reaches the filter. The series path calls the filter but not the profiles or the detector. Closed by: decided D-4
- R-11: D-2 said R002.10 and R018.6 hold budgets, but neither states one. Closed by: decided D-2
- R-12: C-5, C-6, C-7, C-10, C-12, D-3, D-4 and D-5 were checked against the code and hold. Every `Refuses:` code exists in the code. Closed by: MEDULLA-FINANCE-PRIMITIVES-R002.2.1.6
