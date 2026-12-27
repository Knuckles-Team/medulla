macro_rules! __eg_method_chunk_4 {
    (@acc [$($variants:tt)*]) => {
        __eg_method_step! {
        next = __eg_method_chunk_5, mirror = MethodSchemaChunk4, acc = [$($variants)*], own = [

    FinanceStressTest {
        weights: Vec<f64>,
        expected_returns: Vec<f64>,
        cov_matrix: Vec<Vec<f64>>,
        shock_factors: Vec<f64>,
    },


    // ── Extended Finance: Regime detection (HMM) ──────────────────────


    // ── Extended Finance: Signals / alpha ─────────────────────────────
    // (The rolling z-score and EWMA array Methods were retired by EH-530: the one
    // series kernel is served as UQL `DERIVE zscore(v0, w)` / `ewma(v0, span)` and SQL
    // `medulla_zscore(v, w)` / `medulla_ewma(v, span)`.)
    FinanceSignalDecay {
        signal: Vec<f64>,
        half_life: f64,
    },

    FinanceCombineAlphas {
        signals: Vec<Vec<f64>>,
        weights: Vec<f64>,
    },

    FinanceCrossSectionalRank {
        cross_section: Vec<Vec<f64>>,
    },

    FinanceMomentum {
        prices: Vec<f64>,
        lookback: usize,
    },

    FinanceMeanReversion {
        values: Vec<f64>,
        window: usize,
    },


    // ── Extended Finance: Execution / microstructure ──────────────────
    FinanceTwap {
        total_quantity: f64,
        n_slices: usize,
        start_time: u64,
        interval_secs: u64,
    },

    FinanceVwap {
        total_quantity: f64,
        volume_profile: Vec<f64>,
        start_time: u64,
        interval_secs: u64,
    },

    FinanceMarketImpact {
        daily_volatility: f64,
        order_quantity: f64,
        average_daily_volume: f64,
        impact_coefficient: f64,
    },

    FinancePairsTrading {
        prices_a: Vec<f64>,
        prices_b: Vec<f64>,
        lookback: usize,
    },

    // Embeds a `finance` domain type → gated with the feature.
    #[cfg(feature = "finance")]
    FinanceMatchOrders {
        orders: Vec<medulla_finance_types::wire_finance::Order>,
    },


    // ── Market Making / Microstructure (CONCEPT:MEDULLA-KG.domains.market-microstructure-sizing-backtest) ─────────────
    FinanceAvellanedaStoikov {
        mid: f64,
        inventory: f64,
        sigma: f64,
        gamma: f64,
        kappa: f64,
        tau: f64,
    },

    FinanceGltQuotes {
        mid: f64,
        inventory: f64,
        sigma: f64,
        gamma: f64,
        kappa: f64,
        a: f64,
    },

    FinanceLogitQuotes {
        p_mid: f64,
        inventory: f64,
        sigma: f64,
        gamma: f64,
        kappa: f64,
        tau: f64,
        boundary_m: f64,
    },

    FinanceGlostenMilgromSpread {
        alpha: f64,
        p: f64,
    },

    FinanceExpectedPnlRate {
        delta: f64,
        a: f64,
        kappa: f64,
        alpha: f64,
        p: f64,
        v_h: f64,
        v_l: f64,
    },

    FinanceBreakevenAlpha {
        delta: f64,
        p: f64,
        v_h: f64,
        v_l: f64,
    },

    FinanceOfiSeries {
        ts: Vec<f64>,
        bid_px: Vec<f64>,
        bid_sz: Vec<f64>,
        ask_px: Vec<f64>,
        ask_sz: Vec<f64>,
        window_secs: f64,
    },

    FinanceMicropriceSeries {
        bid_px: Vec<f64>,
        bid_sz: Vec<f64>,
        ask_px: Vec<f64>,
        ask_sz: Vec<f64>,
    },

    FinanceVpinPm {
        buy_vol: Vec<f64>,
        sell_vol: Vec<f64>,
        p_mean: Vec<f64>,
    },

    FinanceHawkesMle {
        times: Vec<f64>,
        t_horizon: f64,
        max_iter: usize,
    },

    FinanceHardimanBouchaud {
        times: Vec<f64>,
        t_horizon: f64,
        n_windows: usize,
    },


    // ── Kyle insider/stealth surveillance (CONCEPT:MEDULLA-KG.domains.concept-2) ──────────
    FinanceKyleLambda {
        price_changes: Vec<f64>,
        signed_order_flow: Vec<f64>,
    },

    FinanceSurveillanceRisk {
        buy_vol: Vec<f64>,
        sell_vol: Vec<f64>,
        p_mean: Vec<f64>,
        signed_flow: Vec<f64>,
        price_changes: Vec<f64>,
        baseline_sigma: f64,
    },


    // ── Position Sizing (CONCEPT:MEDULLA-KG.domains.market-microstructure-sizing-backtest) ────────────────────────────
    FinanceKellyFraction {
        q: f64,
        c: f64,
        fraction: f64,
    },

    /// Fractional-Kelly stake from accuracy and win/loss ratio, clamped to `[0, max_risk]`
    /// (MEDULLA-FINANCE-PRIMITIVES-R900.3). `fraction` defaults to one half, `max_risk` to 0.02.
    /// `series_revision` names the stored series revision the inputs came from; a revision
    /// stored as a probabilistic forecast sample is refused with `PROBABILISTIC_INPUT_REFUSED`
    /// (MEDULLA-FINANCE-PRIMITIVES-R902).
    FinancePositionSize {
        accuracy: f64,
        win_loss_ratio: f64,
        #[serde(default)]
        fraction: Option<f64>,
        #[serde(default)]
        max_risk: Option<f64>,
        #[serde(default)]
        series_revision: Option<String>,
    },

    /// Two-sample Kolmogorov-Smirnov shift test between a reference and a current sample
    /// (MEDULLA-FINANCE-PRIMITIVES-R900.3); `shifted` when the statistic exceeds `threshold`.
    FinanceDistributionShift {
        reference: Vec<f64>,
        current: Vec<f64>,
        threshold: f64,
    },

    /// Classify price-action patterns over parallel `open`, `high`, `low`, `close` bars
    /// (MEDULLA-FINANCE-PRIMITIVES-R750.754); the thresholds are the `pattern.*` server knobs.
    FinancePatternClassify {
        open: Vec<f64>,
        high: Vec<f64>,
        low: Vec<f64>,
        close: Vec<f64>,
    },

    /// Brinson-Fachler profit attribution over per-group weights and returns
    /// (MEDULLA-FINANCE-PRIMITIVES-R750.754).
    // Embeds a `finance` result type → gated with the feature.
    #[cfg(feature = "finance")]
    FinanceProfitAttribution {
        groups: Vec<medulla_result_types::compute_result::finance::GroupInput>,
    },

    // ── Banking risk / execution / factor kernels (MEDULLA-FINANCE-PRIMITIVES-R901/R613/R018 .3) ──
    FinanceAmlScreen {
        rule_id: String,
        version: u32,
        threshold_minor: i64,
        amount_minor: i64,
    },

    FinanceCapitalRatios {
        cet1: i64,
        at1: i64,
        tier2: i64,
        risk_weighted_assets: i64,
        total_exposure: i64,
    },

    FinanceExpectedLoss {
        pd: f64,
        lgd: f64,
        ead_minor: i64,
    },

    FinanceSettlementChain {
        origin: String,
        correspondents: Vec<String>,
        beneficiary: String,
        amount_minor: i64,
    },

    FinanceRegimeChain {
        returns: Vec<f64>,
        threshold: f64,
        horizon: usize,
    },

    FinanceExecutionSchedule {
        symbol: String,
        total_shares: f64,
        horizon: f64,
        slices: usize,
        volatility: f64,
        risk_aversion: f64,
        temporary_impact: f64,
        permanent_impact: f64,
        continuous: bool,
    },

    FinanceMarketMakingQuote {
        symbol: String,
        mid: f64,
        inventory: f64,
        risk_aversion: f64,
        volatility: f64,
        time_remaining: f64,
        order_arrival_decay: f64,
    },

    FinancePairsSignal {
        y_name: String,
        x_name: String,
        y: Vec<f64>,
        x: Vec<f64>,
        hedge_ratio: f64,
        entry_z: f64,
    },

    /// Rank factors by absolute information ratio; `factor_ids`, `signals` and
    /// `provenance_keys` are parallel, one entry per factor.
    FinanceFactorRank {
        factor_ids: Vec<String>,
        signals: Vec<Vec<f64>>,
        provenance_keys: Vec<Vec<String>>,
        forward_returns: Vec<f64>,
    },

    /// MEDULLA-FINANCE-PRIMITIVES-R904: read the current wallet key trust record
    /// of one `(account, wallet, network)` binding under the caller's tenant.
    WalletKeyTrustGet {
        account_id: String,
        wallet_id: String,
        network_id: String,
    },

    FinanceBayesianKelly {
        alpha: f64,
        beta: f64,
        c: f64,
        n_quadrature: usize,
    },

    FinancePosteriorCredibleInterval {
        alpha: f64,
        beta: f64,
        level: f64,
    },


    // ── Backtest Validation (CONCEPT:MEDULLA-KG.domains.market-microstructure-sizing-backtest) ────────────────────────


    // ── Forensic Accounting (CONCEPT:MEDULLA-KG.domains.forensic-accounting-kernels) ────────────────────────
    // Embeds `finance` domain types → gated with the feature.
    #[cfg(feature = "finance")]
    FinanceForensicReport {
        this_year: medulla_finance_types::wire_finance::YearData,
        prior_year: medulla_finance_types::wire_finance::YearData,
    },


    // ── State-Space / Stat-Arb (CONCEPT:MEDULLA-KG.domains.state-space-statistical-arbitrage) ─────────────────────

    FinanceMarkovTransitionMatrix {
        states: Vec<usize>,
        n_states: usize,
    },


    // ── Signal Combination / Sizing / Calibration (CONCEPT:MEDULLA-KG.domains.quant-finance) ──
    FinanceOrderBookImbalance {
        v_bid: Vec<f64>,
        v_ask: Vec<f64>,
    },

    FinanceQueueImbalance {
        bid_q: Vec<f64>,
        ask_q: Vec<f64>,
        bid_rate: Vec<f64>,
        ask_rate: Vec<f64>,
    },

    FinanceRealizedVolTick {
        mid: Vec<f64>,
        window: usize,
    },

    FinanceSpreadReversion {
        bid_px: Vec<f64>,
        ask_px: Vec<f64>,
        window: usize,
    },

    FinanceAlphaCombinationEngine {
        returns_matrix: Vec<Vec<f64>>,
        lookback: usize,
    },

    FinanceConvergenceGate {
        strengths: Vec<f64>,
        strong_threshold: f64,
        min_agree: usize,
    },

    FinanceEmpiricalKelly {
        p: f64,
        b: f64,
        historical_returns: Vec<f64>,
        n_simulations: usize,
        seed: u64,
    },


    // ── Derivatives: SABR volatility surface (CONCEPT:AU-KG.domains.derivatives) ────────
    FinanceSabrImpliedVol {
        f: f64,
        k: f64,
        t: f64,
        alpha: f64,
        beta: f64,
        rho: f64,
        nu: f64,
    },

    FinanceSabrSmile {
        f: f64,
        strikes: Vec<f64>,
        t: f64,
        alpha: f64,
        beta: f64,
        rho: f64,
        nu: f64,
    },

    FinanceSabrCalibrate {
        f: f64,
        t: f64,
        strikes: Vec<f64>,
        market_vols: Vec<f64>,
        beta: f64,
    },


    // ── Zero-Trust Consensus ─────────────────────────────────────────
    RegisterIdentity {
        agent_id: String,
        role: medulla_identity_core_types::acl::AgentRole,
        teams: Vec<String>,
        signature: String,
        /// RBAC role names this agent holds (CONCEPT:MEDULLA-KG.compute.feature).
        roles: Vec<String>,
    },

    /// Read back one principal's currently-registered identity (CONCEPT:MEDULLA-KG.compute.feature).
    /// `RegisterIdentity` REPLACES an agent's whole role set on every call -- there is no
    /// merge -- so a caller that wants to ADD a role without silently dropping one already
    /// granted by a prior admission pass must read the current set back first; this closes
    /// that gap. The handler returns `Option<AgentIdentity>` (`medulla_identity_types::acl::AgentIdentity`):
    /// `None` means "no identity registered for `agent_id`" (unknown), which callers MUST
    /// keep distinct from `Some(identity)` carrying an empty `roles` Vec (registered,
    /// CONFIRMED to hold no roles) -- conflating the two would reintroduce the exact
    /// blind-upsert ambiguity this RPC exists to eliminate. Gated `security:admin`, the same
    /// scope `RegisterIdentity` already requires, so this grants no new privilege to anyone
    /// who could not already call `RegisterIdentity`.
    GetIdentity {
        agent_id: String,
    },

    /// Read one graph's deterministic ownership plan (MEDULLA-IDENTITY-R700.3): the signals
    /// from the write ledger, their digest, the plan and its digest, and the newest applied
    /// record. Read-only; gated `identity:admin`.
    GraphOwnershipPlan {
        graph: String,
    },

    /// Read one WorkItem's delegation record (MEDULLA-IDENTITY-R701): its
    /// current standing, and whether the principal is active and holds the tool
    /// scope. Resolves under the verified request tenant; an unknown id and a
    /// foreign-tenant id both refuse `DELEGATION_UNKNOWN`. Gated `identity:read`.
    GetDelegationRecord {
        work_item_id: String,
    },

    /// Would `agent_id`'s own request of `access` on the REQUEST graph be
    /// admitted right now? Answers from the same isolation/RBAC decision the
    /// engine applies to that principal's requests, so a service that acts on
    /// a person's behalf (a confused-deputy-safe executor, e.g. graph-os
    /// delivering an alert) can re-check the person's CURRENT authority --
    /// revocation takes effect at the next check. Gated `security:check`: a
    /// yes/no about one principal on one graph the caller can itself read,
    /// never the identity or policy. See [`crate::acl::AccessDecision`].
    CheckAccess {
        agent_id: String,
        access: medulla_identity_core_types::acl::AccessCheck,
    },

    /// May `agent_id` call `operation` of the protocol resource `resource_ref` right now
    /// (MEDULLA-IDENTITY-R704.2)? The engine answers from its resource grant ledger: the
    /// reply carries the allowing grant, its scope ceiling and expiry, and the policy
    /// revision the decision was made at, or the reason the call is refused. A refusal is
    /// a reply, not an error. Gated `security:check`, the action of `CheckAccess`.
    CheckResourceAccess {
        agent_id: String,
        resource_ref: String,
        protocol: medulla_identity_core_types::acl::ResourceProtocol,
        operation: String,
    },

    /// Administer the RBAC role/grant policy (CONCEPT:MEDULLA-KG.compute.feature). Unconditional in the
    /// enum; the handler is gated behind the `security` feature (a non-security build
    /// falls to the dispatch "not available in this build" catch-all, like MEDULLA-090's
    /// backup/restore on a non-redb build).
    RbacAdmin {
        op: medulla_identity_core_types::acl::RbacAdminOp,
    },

    /// Just-in-time RBAC elevation (EH-404): request, approve (two-person),
    /// revoke, or list the `rbac.elevation` leases the graph-access chokepoint
    /// consults. `actor` is SERVER-STAMPED from the verified request context
    /// at the request boundary -- any caller-supplied value is overwritten --
    /// so the replicated command carries who acted without trusting the body.
    RbacElevation {
        op: medulla_identity_types::rbac_elevation::RbacElevationOp,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        actor: Option<medulla_identity_types::rbac_elevation::ElevationActor>,
    },

    /// Governed changes (EH-560): propose, approve (two-person, exact scope,
    /// exact digest), revoke, get or list a reserved `governed.*` change.
    /// `actor` is SERVER-STAMPED from the verified request context at the
    /// request boundary; a caller-supplied value is overwritten.
    GovernedChange {
        op: medulla_mutation_types_harness_metrics::governed_change::GovernedChangeOp,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        actor: Option<medulla_mutation_types_harness_metrics::governed_change::GovernedActor>,
    },

    /// The engine-owned identity store: principals, credentials,
    /// sessions, second factors, roles, groups, identity providers and the
    /// auth-mode singleton. `stamp` is SERVER-DERIVED at the request boundary
    /// (the verified actor plus every hash, verdict and sealed value the op
    /// needs) and every plaintext secret in `op` is cleared there, so neither
    /// the replicated command nor a log ever carries one; a caller-supplied
    /// stamp is always overwritten.
    Identity {
        op: medulla_identity_core_types::identity::IdentityOp,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stamp: Option<Box<medulla_identity_core_types::identity::IdentityStamp>>,
    },

    ApplyMultisigMutation {
        signatures: Vec<String>,
        threshold: usize,
        mutation_type: String,
        query: String,
    },


    /// The durable analytics-job plane (CONCEPT:INT-P2-1): async caller control
    /// plus verified remote-worker claim/renew/checkpoint/stage/publish/cancel over
    /// a coordinator-owned `AnalyticsJob` state machine (`medulla-jobs`),
    /// whose eventual success commits a provenance'd `:Claim`/`:Evidence` pair (the
    /// SAME typed-node convention `medulla-epistemic` reads). ONE variant wrapping an
    /// internal op enum — mirrors `RbacAdmin { op }` above — so the whole
    /// full surface costs exactly one `Method` arm. Gated `jobs`; the handler
    /// (`src/server/handlers/jobs.rs`)
    /// self-routes in `dispatch.rs` before the per-graph chain (jobs are keyed by
    /// `job_id` in their own `jobs.redb`, not a graph — like `TsAppend`/`Kv*`).
    #[cfg(feature = "jobs")]
    AnalyticsJob {
        op: medulla_work_types::jobs::JobOp,
    },


    /// The native finite-state-machine / statechart engine (CONCEPT:INT-P2-2):
    /// define/instantiate/send_event/get_state/list over a durable, rehydratable
    /// `MachineInstance` `(state, context)` record in `statecharts.redb` (`medulla-statechart`).
    /// ONE variant wrapping an internal op enum — mirrors `AnalyticsJob { op }` above —
    /// so the whole engine surface costs exactly one `Method` arm. Gated `statechart`;
    /// the handler (`src/server/handlers/statechart.rs`) self-routes in `dispatch.rs`
    /// before the per-graph chain (instances are keyed by `instance_id` in their own
    /// `statecharts.redb`, not a graph — like `AnalyticsJob`/`TsAppend`/`Kv*`).
    #[cfg(feature = "statechart")]
    Statechart {
        op: medulla_work_types::statechart::StatechartOp,
    },


    /// The agent-facing quantum control-plane surface (Q8, CONCEPT:MEDULLA-KG.compute.quantum-agent-api):
    /// `quantum_rank`/`optimize_with_qaoa`/`quantum_expectation` over a registered
    /// `medulla_quantum_core::backend::QuantumBackend` (today: `medulla-quantum-sim`'s
    /// `sv-cpu`/`stabilizer`). ONE variant wrapping an internal op enum — mirrors
    /// `AnalyticsJob { op }`/`Statechart { op }` above — so the whole surface costs
    /// exactly one `Method` arm. Gated `quantum`; the handler
    /// (`src/server/handlers/quantum.rs`) self-routes in `dispatch.rs` before the
    /// per-graph chain (a quantum run reads no persisted graph state and writes
    /// nothing durable — every result is returned to the caller as a proposal,
    /// never committed — like `AnalyticsJob`/`Statechart`/`TsAppend`/`Kv*`).
    #[cfg(feature = "quantum")]
    Quantum {
        op: medulla_query_types::quantum::QuantumOp,
    },


    /// Native ASR provider surface (GOC-33, `OWNER-VOICE-ASR`): a direct,
    /// non-durable batch-file transcription call over the whisper-rs/
    /// whisper.cpp provider in `medulla-asr-whisper` — the wire surface
    /// `audio-transcriber`'s pluggable `TranscriptionProvider` seam reaches
    /// over the existing `medulla.client` transport (no second
    /// transport). ONE variant wrapping an internal op enum, mirroring
    /// `Quantum { op }`/`Statechart { op }` above. Gated `asr-native`; the
    /// handler (`src/server/handlers/asr.rs`) self-routes in `dispatch.rs`
    /// before the per-graph chain (a transcription reads no persisted graph
    /// state and commits no durable `asr.result.v1` — see
    /// `crates/medulla-audio/src/asr.rs`'s module doc for that authority
    /// boundary, owned by future worker/AU-orchestration work).
    #[cfg(feature = "asr-native")]
    Asr {
        op: medulla_query_types::asr_wire::AsrOp,
    },


    // ── Served finance records (MEDULLA-FINANCE-PRIMITIVES-R004.3.2) ─────────
    /// Put one finance-v1 record of a client-writable kind: the schema version is
    /// admitted first, the record is validated against its SHACL shape and
    /// upserted as one graph node under the verified tenant. `expected_head` is
    /// the head the writer last read (`None` for a new record); a mismatch
    /// refuses with `RECORD_HEAD_CONFLICT`. A derived kind refuses with
    /// `RECORD_DERIVED_READONLY` and writes nothing.
    #[cfg(feature = "finance")]
    FinanceRecordPut {
        kind: medulla_finance_types::wire_finance::FinanceRecordKind,
        schema_version: String,
        record: medulla_finance_types::wire_finance::FinanceRecord,
        #[serde(default)]
        expected_head: Option<u64>,
    },

    /// Read one finance-v1 record of any kind under the verified tenant.
    #[cfg(feature = "finance")]
    FinanceRecordGet {
        kind: medulla_finance_types::wire_finance::FinanceRecordKind,
        record_id: String,
    },

    // ── Served finance receipts (MEDULLA-FINANCE-PRIMITIVES-R011.5) ─────────
    /// Fire one event of `FinanceReceiptMachine` on the receipt `receipt_id` of the
    /// verified tenant. Answers the receipt after the step; a `Retry` raises its
    /// `attempt` by one in the same write. An absent or foreign receipt refuses
    /// `RECEIPT_NOT_FOUND`; an event no edge accepts refuses `TRANSITION_REFUSED`.
    #[cfg(feature = "finance")]
    FinanceReceiptTransition {
        receipt_id: String,
        event: medulla_finance_types::finance_receipt::FinanceReceiptEvent,
    },

    /// List the receipts of the verified tenant under `tenant_key`, oldest `recorded_at`
    /// first, optionally narrowed to one `state` or one `kind`; at most `limit` (default
    /// 100, largest 1000). Writes nothing.
    #[cfg(feature = "finance")]
    FinanceReceiptList {
        tenant_key: String,
        #[serde(default)]
        state: Option<medulla_finance_types::finance_receipt::FinanceReceiptState>,
        #[serde(default)]
        kind: Option<String>,
        #[serde(default)]
        limit: Option<u32>,
    },

    // ── Served accounting projection (MEDULLA-FINANCE-PRIMITIVES-R013.2.6) ───
    /// Project one account's lots, corporate actions and valuation at
    /// `(as_of, known_at)` under `basis_policy` (`fifo`, `lifo` or
    /// `average_cost`). Every returned figure carries source, as-of and session.
    /// Reads only; the projection is a discardable read model.
    #[cfg(feature = "finance")]
    FinanceAccountProject {
        account: String,
        as_of: String,
        known_at: String,
        basis_policy: String,
        base_currency: String,
    },

    // ── Served performance (MEDULLA-FINANCE-PRIMITIVES-R005.3.4) ─────────────
    /// One account's return over `range` (`1D`, `1M`, `YTD`, `1Y`, `5Y` or `ALL`) by `method`
    /// (`twr`, `mwr` or `xirr`) at `(as_of, known_at)`, with an optional benchmark over the same
    /// window. Every figure carries source, as-of and session; a missing figure is null with a
    /// reason, never zero. Reads only.
    #[cfg(feature = "finance")]
    FinancePerformance {
        account: String,
        as_of: String,
        known_at: String,
        base_currency: String,
        method: String,
        range: String,
        benchmark: Option<String>,
    },

    // ── Served regime forecast and sizing input (MEDULLA-FINANCE-PRIMITIVES-R002.11) ──
    /// Forecast `p_h = p0 * T^h` of a pinned regime model node at every requested
    /// horizon, and gate each horizon by its held-out categorical Brier score when
    /// the request carries calibration. `p0` and `T` come only from the pinned model;
    /// a caller that supplies either is refused. Reads only.
    #[cfg(feature = "finance")]
    RegimeForecast {
        request: medulla_types_contract::regime_forecast::RegimeForecastRequest,
    },

    /// Turn a passing regime forecast into an advisory target weight per horizon
    /// under a versioned sizing policy. `forecast_digest` must equal the digest of
    /// the forecast recomputed from `request`. Reads only; creates no order.
    #[cfg(feature = "finance")]
    RegimeSizingInput {
        request: medulla_types_contract::regime_forecast::RegimeForecastRequest,
        policy: medulla_types_contract::regime_forecast::RegimeSizingPolicy,
        forecast_digest: String,
    },

    // ── Served finance alerts (MEDULLA-FINANCE-PRIMITIVES-R011.2.3) ──────────
    /// Raise one finance alert: the envelope is validated, then its event node and
    /// its `finance.events.v1` outbox fact commit in one owner transaction. The
    /// door takes no decision; callers evaluate the alert conditions.
    #[cfg(feature = "finance")]
    FinanceAlertRaise {
        envelope: Box<medulla_finance_types::finance_event_envelope::FinanceAlertEnvelope>,
    },

    /// MEDULLA-FINANCE-PRIMITIVES-R018.5: rank factors like `FinanceFactorRank` (same
    /// four fields) and record each as a `Factor` node with a `derivedFrom` edge to
    /// every input in its `provenance_keys`, in one batch. `FinanceFactorRank` stays
    /// the read-only form; gateway routing keys on this variant.
    #[cfg(feature = "finance")]
    FinanceFactorRecord {
        factor_ids: Vec<String>,
        signals: Vec<Vec<f64>>,
        provenance_keys: Vec<Vec<String>>,
        forward_returns: Vec<f64>,
    },

    // ── Served order proposals (MEDULLA-FINANCE-PRIMITIVES-R015.1, R010.2) ───
    /// Stage one sealed, content-addressed revision of an order proposal. The
    /// payload hash and canonical form, the cited evidence, the revision chain
    /// (`expected_head_revision` and `expected_head_digest` name the head the
    /// writer last read, `None` for revision 1) and the pinned policy limits are
    /// admitted first; a refusal writes nothing. Creates no order.
    #[cfg(feature = "finance")]
    FinanceOrderStage {
        snapshot: Box<medulla_finance_types::finance_order::OrderProposalSnapshot>,
        #[serde(default)]
        expected_head_revision: Option<u64>,
        #[serde(default)]
        expected_head_digest: Option<String>,
    },

    /// Promote one staged revision for host review: the staged digest, the gate
    /// receipts against the manifest digest, the decision and the tenant
    /// `TradingPolicy` are rechecked, then the promoted pointer, the `derivedFrom`
    /// history edge and the `OrderAdmissionReceipt` commit in one transaction.
    /// Admission is host review only; no order is submitted.
    /// `approver` is the verified caller, a person in a session of their own. The receipt is a
    /// record and no permission to trade: no connector carries out an order on it.
    #[cfg(feature = "finance")]
    FinanceOrderPromote {
        request: Box<medulla_finance_types::finance_order::OrderPromoteRequest>,
    },

    /// Read the admission receipt of the promoted revision of one proposal
    /// (MEDULLA-FINANCE-PRIMITIVES-R015.1.4): the answer of `FinanceOrderPromote` as stored,
    /// `{receipt_id, receipt_digest, receipt}`, where `receipt_digest` is the admission digest.
    /// A proposal that is unknown, never promoted or another tenant's refuses the one code
    /// `ORDER_RECEIPT_NOT_FOUND`. Reads only.
    #[cfg(feature = "finance")]
    FinanceOrderReceiptGet {
        request: Box<medulla_finance_types::finance_order::OrderReceiptGetRequest>,
    },

    /// Verify one proposal against the pinned `TradingPolicy` risk limits through
    /// the decision limit guard: `Passed`, or `Abstained` with one `LimitBreach`
    /// reason per breach. Reads only.
    #[cfg(feature = "finance")]
    FinanceOrderLimitCheck {
        proposal: Box<medulla_finance_types::finance_order::OrderProposalSnapshot>,
    },
        ] }
    };
}

pub(crate) use __eg_method_chunk_4;
