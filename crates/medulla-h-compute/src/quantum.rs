//! The agent-facing quantum control-plane surface (Q8, CONCEPT:MEDULLA-KG.compute.quantum-agent-api,
//! feature `quantum`): `Method::Quantum { op }` — `quantum_rank`/`optimize_with_qaoa`/
//! `quantum_expectation` over a registered `medulla_quantum_core::backend::QuantumBackend`
//! (`medulla-quantum-sim`'s `sv-cpu`/`stabilizer`, plus — with the `quantum-hardware`
//! feature on — each hardware provider whose credential environment set is complete,
//! registered by the once-per-process probe of MEDULLA-QUANTUM-WISDOM-R004), chosen by
//! the SAME R0-R5 planner `medulla-quantum-core` ships — this handler builds circuits and
//! calls the planner, it does not reimplement backend selection.
//!
//! This module is the thing that makes `plans/au-medulla-program/program/quantum-native.md`'s
//! 2026-08-07 status block stop being true: "no job-plane, no wire protocol Method, and
//! no KG concept mapping" — the wire protocol Method half of that gap closes here.
//!
//! NOT graph-row-scoped: a quantum run reads no persisted graph state and writes nothing
//! durable in the engine (every result returns to the caller as a
//! [`medulla_quantum_core::result::Proposal`], never committed here — see
//! `medulla-capabilities`' policy doc for `Method::Quantum` for the full reasoning), so this
//! module self-routes `dispatch.rs`'s top-level match, ahead of the per-graph
//! `dispatch_graph_op` chain — exactly like `handlers::jobs`/`handlers::statechart`. It
//! therefore takes no `state`/`GraphCore` at all. The verified request gate runs before
//! this arm; `QuantumOp` contains only caller-supplied candidates/edges/programs and no
//! server-side graph or result handle, so ranking cannot disclose a cross-tenant row.
//!
//! ## Agents never see qubits unless they opt in
//!
//! [`QuantumOp::Rank`]/[`QuantumOp::OptimizeQaoa`] are the default, high-level agent
//! experience: a caller supplies `(id, weight)` pairs or a Max-Cut instance in plain
//! classical terms, and this module builds the circuit. [`QuantumOp::Expectation`] is
//! the explicit opt-in: the caller authors and submits a real `QuantumProgram` (the
//! same IR `medulla-quantum-core`'s `qasm` module round-trips). No op requires a caller to
//! reason about circuits unless they choose `Expectation`.
//!
//! ## The exactness rule, preserved end to end
//!
//! [`QuantumResult::is_exact`] is surfaced verbatim as `"exact"` in every response,
//! but every op ALSO always sets `"proposal": true` — for `Rank`/`OptimizeQaoa`
//! because a ranking/partition DECISION is never a fact regardless of whether the
//! underlying amplitudes were computed exactly, and for `Expectation` because THIS
//! v0's `expectation_value` is always a sample-mean estimate over measured shot
//! counts (never a closed-form amplitude computation) — exactly the "sampled/noisy"
//! case Q0's exactness gate exists to catch, independent of the raw backend run's
//! own `is_exact()`. See `quantum.rs`'s crate-level doc in `medulla-types` for the full
//! rationale, including the future (unimplemented) analytic-expectation path that
//! WOULD be a genuine `exact: true` candidate. Nothing in this module ever calls
//! `QuantumResult::into_hard_constraint` — that call belongs solely to Q7's future
//! epistemic commit path, and only ever succeeds on an `exact: true` result.
//!
//! ## R5 escape hatch, audited
//!
//! Every op accepts an optional `backend_id`. It is threaded straight through to
//! `medulla_quantum_core::planner::PlannerOptions::backend_id_override` — ALWAYS honoured
//! when the named backend is registered (the two local simulators plus each hardware
//! provider R004 registered; R0 keeps hardware out of AUTOMATIC routing, so only an
//! explicit override can reach one, and naming an id that is not registered is refused
//! as `INVALID_ARGUMENT` naming the id). The full
//! `PlannerDecision.audit` trail (every rule considered, including what R0-R4 would
//! have picked and any override conflict) is ALWAYS returned in the response's
//! `"planner"` object — `medulla-quantum-core`'s own planner doc calls this exact field
//! "what Q9 observability persists" — so the agent-utilities caller can persist it
//! into the SAME `:ToolCall`/`RunTrace` provenance model as everything else (a
//! `:QuantumJob` node, per that repo's `observability/trace_ontology.py`), never a new
//! provenance system. See `medulla-capabilities`' `Method::Quantum` policy doc for why this
//! lives in response-payload provenance rather than the engine's own graph
//! tamper-evident audit chain.
//!
//! ## Quotas / cost budgets
//!
//! This engine handler enforces NO quota itself for the local simulators — they
//! are free and effectively unlimited. A hardware run is quota-guarded BEFORE
//! submit by the adapter's own rolling-window budget: the Q10 reserve-before-submit
//! path in `medulla-quantum-hardware`'s registry refuses with `ResourceLimit`
//! carrying the exhausted budget's numbers rather than discovering exhaustion after
//! a network round trip (R004/R006). The control-plane budget GATE (the IBM Open
//! Plan's ~10-minutes-per-28-days shared resource this program's addendum calls out)
//! also lives on the agent-utilities side, fail-closed, BEFORE a request with a
//! non-local `backend_id` override is ever sent over the wire — see that repo's
//! meristem harness. This handler's only quota-
//! adjacent behavior is the qubit-count ceilings below, which bound wall-time/memory
//! for the local simulator, not cost.

use std::collections::{BTreeMap, HashMap};

use medulla_protocol_types_result_contract::result_contract::ingestion as results;
use medulla_quantum_core::backend::{BackendDescriptor, BackendId, QuantumBackend, RunOptions};
use medulla_quantum_core::estimate::{estimate, EstimateOptions};
use medulla_quantum_core::ir::{
    ClassicalBitRef, ClassicalRegister, ControlPolarity, ControlQubit, GateInstruction, GateKind,
    Instruction, ParamValue, ProgramMetadata, QuantumProgram, IR_VERSION,
};
use medulla_quantum_core::planner::{
    select_backend, PlannerDecision, PlannerError, PlannerOptions, PlannerRule,
};
use medulla_quantum_core::result::{Outcome, QuantumResult};
use medulla_quantum_sim::stabilizer::StabilizerSimulator;
use medulla_quantum_sim::statevector::StateVectorSimulator;
use medulla_query_types::quantum::{
    QuantumBackendEntry, QuantumBackendListResult, QuantumExpectationResult, QuantumOp,
    QuantumOperationKind, QuantumPlannerAuditEntry, QuantumPlannerReport, QuantumQaoaEdge,
    QuantumQaoaResult, QuantumQuotaRemaining, QuantumRankCandidate, QuantumRankResult,
    QuantumRankedCandidate, QuantumRunMetadata,
};

use medulla_protocol_types_result_contract::support_04::Response;
use medulla_protocol_types_result_contract::support_04::ResultPayload;

#[cfg(test)]
#[path = "quantum/tests.rs"]
mod tests;

/// The credential-gated hardware registration (MEDULLA-QUANTUM-WISDOM-R004):
/// probed ONCE per process at the first quantum call served with the
/// `quantum-hardware` feature on; the result — including a partial-credential
/// refusal — is cached, and every later quantum call reuses it without
/// re-reading the environment.
#[cfg(feature = "quantum-hardware")]
mod hardware {
    use std::sync::{Arc, OnceLock};

    use medulla_quantum_core::backend::QuantumBackend;
    use medulla_quantum_hardware::credentials::EnvCredentials;
    use medulla_quantum_hardware::registration::{
        self, PartialCredentials, QuotaSnapshot, RegisteredBackend,
    };
    use medulla_query_types::quantum::{QuantumBackendEntry, QuantumQuotaRemaining};

    static CACHED: OnceLock<Result<Vec<RegisteredBackend>, PartialCredentials>> = OnceLock::new();

    fn cached() -> &'static Result<Vec<RegisteredBackend>, PartialCredentials> {
        CACHED.get_or_init(|| registration::probe(&EnvCredentials))
    }

    /// The refusal detail the wire sees: the declared `INVALID_ARGUMENT` code
    /// plus the probe's message naming the missing credential variables —
    /// never their values.
    fn wire_error(partial: &PartialCredentials) -> String {
        format!("INVALID_ARGUMENT: {partial}")
    }

    /// The runnable registered hardware backends, or the wire-facing refusal
    /// detail when a provider's credential environment set is PARTIAL: the
    /// probe's refusal is cached like its success, so every quantum call
    /// surfaces the same `INVALID_ARGUMENT` naming the missing credential
    /// variables — never their values.
    pub fn backends() -> Result<Vec<Arc<dyn QuantumBackend>>, String> {
        match cached() {
            Ok(registrations) => Ok(registrations
                .iter()
                .map(|registered| Arc::clone(&registered.backend))
                .collect()),
            Err(partial) => Err(wire_error(partial)),
        }
    }

    /// The `list_backends` entries for the registered hardware backends (R011):
    /// id, family, provider, exactness and the registration-time quota
    /// snapshot — no credential value. A cached refusal surfaces unchanged.
    pub fn entries() -> Result<Vec<QuantumBackendEntry>, String> {
        match cached() {
            Ok(registrations) => Ok(registrations
                .iter()
                .map(|registered| QuantumBackendEntry {
                    backend_id: registered.backend_id.clone(),
                    family: super::serde_name(registered.family)
                        .expect("a backend family serializes to a string"),
                    provider: registered.provider.to_string(),
                    exact_capable: registered.exact_capable,
                    remaining_quota: registered.quota.map(|quota| quota_remaining(&quota)),
                })
                .collect()),
            Err(partial) => Err(wire_error(partial)),
        }
    }

    fn quota_remaining(quota: &QuotaSnapshot) -> QuantumQuotaRemaining {
        QuantumQuotaRemaining {
            tracker: quota.tracker.to_string(),
            unit: quota.unit.to_string(),
            used: quota.used,
            limit: quota.limit,
            remaining: quota.remaining,
            window_seconds: quota.window_seconds,
        }
    }
}

/// No `quantum-hardware` feature: no provider can ever register, so there is no
/// probe, no cached refusal, and no hardware backend to run or list.
#[cfg(not(feature = "quantum-hardware"))]
mod hardware {
    use std::sync::Arc;

    use medulla_quantum_core::backend::QuantumBackend;
    use medulla_query_types::quantum::QuantumBackendEntry;

    pub fn backends() -> Result<Vec<Arc<dyn QuantumBackend>>, String> {
        Ok(Vec::new())
    }

    pub fn entries() -> Result<Vec<QuantumBackendEntry>, String> {
        Ok(Vec::new())
    }
}

/// One qubit per candidate/node for `Rank`/`OptimizeQaoa` (the "agent never sees
/// qubits" default path). 16 keeps a dense statevector run (`2^16` = 65536
/// amplitudes) comfortably sub-second on any host this engine runs on, well inside
/// `StateVectorSimulator`'s own 24-qubit ceiling — a caller that genuinely needs
/// more submits a hand-built `Expectation` program instead (the explicit opt-in
/// path), where THIS ceiling does not apply (the backend's own resource limit does).
const MAX_HIGH_LEVEL_QUBITS: usize = 16;
/// Default shot count when a caller omits `shots` — enough for a stable empirical
/// distribution on a `<=16`-qubit circuit without an unbounded default.
const DEFAULT_SHOTS: u64 = 256;
/// A conservative statevector memory ceiling for `estimate()`'s `forbidden` bucket —
/// matches `StateVectorSimulator::new()`'s own 24-qubit (`256MiB`) safety comment.
const DEFAULT_MEMORY_BOUND_BYTES: u64 = 256 * 1024 * 1024;

/// Handle `Method::Quantum { op }` (Q8). Self-contained: builds its own backend
/// registry per call (both backends are cheap, stateless-besides-an-in-memory-job-
/// store), so the dispatch shell can call this directly with no per-graph routing
/// and no `state`.
pub async fn handle(req_id: u64, op: QuantumOp) -> Response {
    match op {
        QuantumOp::Rank {
            candidates,
            shots,
            seed,
            backend_id,
        } => Response::ok(
            req_id,
            handle_rank(candidates, shots, seed, backend_id)
                .and_then(ResultPayload::of::<results::QuantumRank>),
        ),
        QuantumOp::OptimizeQaoa {
            nodes,
            edges,
            p_layers,
            shots,
            seed,
            backend_id,
        } => Response::ok(
            req_id,
            handle_qaoa(nodes, edges, p_layers, shots, seed, backend_id)
                .and_then(ResultPayload::of::<results::QuantumOptimizeQaoa>),
        ),
        QuantumOp::Expectation {
            program,
            observable_qubits,
            shots,
            seed,
            backend_id,
        } => Response::ok(
            req_id,
            handle_expectation(program, observable_qubits, shots, seed, backend_id)
                .and_then(ResultPayload::of::<results::QuantumExpectation>),
        ),
        QuantumOp::ListBackends {} => Response::ok(
            req_id,
            handle_list_backends().and_then(ResultPayload::of::<results::QuantumBackendList>),
        ),
    }
}

// ── shared backend registry + run plumbing ──────────────────────────────────

fn descriptor_of(backend: &dyn QuantumBackend) -> BackendDescriptor {
    BackendDescriptor {
        id: backend.backend_id(),
        family: backend.family(),
        capabilities: backend.capabilities(),
    }
}

/// Run `program` through the SAME planner (`medulla_quantum_core::planner::select_backend`)
/// every other quantum caller in this workspace goes through — this function never
/// makes its own routing decision, only executes the planner's.
fn run_program(
    program: &QuantumProgram,
    shots: Option<u64>,
    seed: Option<u64>,
    backend_id_override: Option<String>,
) -> Result<(QuantumResult, PlannerDecision), String> {
    program
        .validate()
        .map_err(|e| format!("invalid circuit: {e}"))?;

    let sv = StateVectorSimulator::new();
    let stab = StabilizerSimulator::new();
    // R004: the credential-gated hardware backends join the available list —
    // probed once per process and cached, refusal included. `want_hardware`
    // stays false, so planner rule R0 keeps hardware out of AUTOMATIC routing
    // and only an explicit `backend_id` override (R5) can reach one.
    let hardware = hardware::backends()?;
    let mut available: Vec<BackendDescriptor> = vec![descriptor_of(&sv), descriptor_of(&stab)];
    for backend in &hardware {
        available.push(descriptor_of(backend.as_ref()));
    }

    let est = estimate(
        program,
        &EstimateOptions {
            shots,
            memory_bound_bytes: Some(DEFAULT_MEMORY_BOUND_BYTES),
            ..Default::default()
        },
    );
    let override_id = backend_id_override.as_deref().map(BackendId::from);
    let planner_opts = PlannerOptions {
        want_hardware: false,
        backend_id_override: override_id,
    };
    let decision = select_backend(&est, &available, &planner_opts).map_err(|e| match &e {
        // R004: a run may target a hardware backend ONLY through its registered
        // id; an id that is not registered is a caller-side INVALID_ARGUMENT
        // naming the id, never an uncoded INTERNAL.
        PlannerError::UnknownOverrideBackend(id) => format!(
            "INVALID_ARGUMENT: backend '{}' is not registered in this build; the \
             list_backends operation lists every registered backend",
            id.0
        ),
        _ => e.to_string(),
    })?;

    let run_opts = RunOptions {
        shots: Some(shots.unwrap_or(DEFAULT_SHOTS)),
        seed,
        noise_model_id: None,
        parameter_bindings: BTreeMap::new(),
        timeout_ms: None,
    };
    let result = if decision.chosen == sv.backend_id() {
        sv.run(program, &run_opts)
    } else if decision.chosen == stab.backend_id() {
        stab.run(program, &run_opts)
    } else if let Some(backend) = hardware
        .iter()
        .find(|backend| backend.backend_id() == decision.chosen)
    {
        backend.run(program, &run_opts)
    } else {
        return Err(format!(
            "planner selected backend '{}' but it is not registered in this build",
            decision.chosen
        ));
    }
    .map_err(|e| e.to_string())?;

    Ok((result, decision))
}

fn rule_name(rule: PlannerRule) -> &'static str {
    match rule {
        PlannerRule::R0HardConstraint => "r0_hard_constraint",
        PlannerRule::R1CliffordStabilizer => "r1_clifford_stabilizer",
        PlannerRule::R2Noise => "r2_noise",
        PlannerRule::R3Structure => "r3_structure",
        PlannerRule::R4Placement => "r4_placement",
        PlannerRule::R5Override => "r5_override",
    }
}

/// The serde name of a unit-variant vocabulary value (these enums are `snake_case`).
fn serde_name<T: serde::Serialize>(value: T) -> Option<String> {
    match serde_json::to_value(value) {
        Ok(serde_json::Value::String(name)) => Some(name),
        _ => None,
    }
}

fn planner_report(
    decision: &PlannerDecision,
    override_requested: &Option<String>,
) -> QuantumPlannerReport {
    QuantumPlannerReport {
        chosen_backend: decision.chosen.0.clone(),
        chosen_family: serde_name(decision.family),
        rule: rule_name(decision.rule).to_string(),
        audit_trail: decision
            .audit
            .iter()
            .map(|e| QuantumPlannerAuditEntry {
                rule: rule_name(e.rule).to_string(),
                note: e.note.clone(),
            })
            .collect(),
        backend_override_requested: override_requested.clone(),
    }
}

/// The full Q0 result metadata, unconditionally present in every response — this is
/// the Q9 observability contract. `proposal` is passed in by the caller: `Rank`/
/// `OptimizeQaoa` always pass `true`; `Expectation` passes through the backend's own
/// `is_exact()` unchanged (an expectation value is the kind of quantity Q0's
/// `HardConstraint` gate exists for, unlike a ranking/partition decision).
fn run_metadata(result: &QuantumResult, proposal: bool) -> QuantumRunMetadata {
    QuantumRunMetadata {
        backend_id: result.backend_id.0.clone(),
        formalism: serde_name(result.formalism),
        seed: result.seed,
        shots: result.shots,
        circuit_hash: result.circuit_hash.to_hex(),
        exact: result.is_exact(),
        proposal,
        noise_model_id: result.noise_model_id.clone(),
        fidelity_hint: result.fidelity_hint,
        wall_time_ms: result.wall_time_ms,
        peak_memory_bytes: result.peak_memory_bytes,
    }
}

fn counts_of(outcome: &Outcome) -> Result<&BTreeMap<String, u64>, String> {
    match outcome {
        Outcome::Counts(counts) => Ok(counts),
        Outcome::ExpectationValue { .. } => Err(
            "backend returned an expectation-value outcome where shot counts were expected \
                 (this build's registered backends never produce that shape directly — this is a \
                 defensive check, not an expected path)"
                .to_string(),
        ),
    }
}

fn gate(kind: GateKind, qubits: &[u32]) -> Instruction {
    Instruction::Gate(GateInstruction {
        gate: kind,
        qubits: qubits.to_vec(),
        controls: vec![],
        params: vec![],
    })
}

fn rotation(kind: GateKind, qubits: &[u32], angle: f64) -> Instruction {
    Instruction::Gate(GateInstruction {
        gate: kind,
        qubits: qubits.to_vec(),
        controls: vec![],
        params: vec![ParamValue::Literal(angle)],
    })
}

fn cz(control: u32, target: u32) -> Instruction {
    Instruction::Gate(GateInstruction {
        gate: GateKind::Z,
        qubits: vec![target],
        controls: vec![ControlQubit {
            qubit: control,
            polarity: ControlPolarity::One,
        }],
        params: vec![],
    })
}

fn measure_all(n_qubits: u32, register: &str) -> Vec<Instruction> {
    (0..n_qubits)
        .map(|i| Instruction::Measure {
            qubit: i,
            classical_bit: ClassicalBitRef {
                register: register.to_string(),
                index: i,
            },
        })
        .collect()
}

// ── Rank ─────────────────────────────────────────────────────────────────

/// One qubit per candidate, an amplitude encoding proportional to its normalized
/// weight (`Ry`), one ring of controlled-`Z` entangling gates for interference, and a
/// final `H` layer that moves the entangling layer's relative phase into measurable
/// Z-basis probability (a bare `Ry` + `CZ` + measure circuit would leave Z-basis
/// measurement probabilities UNCHANGED by the CZ layer, since CZ is diagonal in the
/// computational basis — the closing `H` is what makes the interference actually
/// visible in the sampled distribution this ranking is built from).
fn build_rank_program(candidates: &[QuantumRankCandidate]) -> Result<QuantumProgram, String> {
    if candidates.is_empty() {
        return Err("quantum_rank requires at least one candidate".to_string());
    }
    if candidates.len() > MAX_HIGH_LEVEL_QUBITS {
        return Err(format!(
            "quantum_rank supports at most {MAX_HIGH_LEVEL_QUBITS} candidates per call \
             (one qubit each); pre-filter candidates client-side and call again"
        ));
    }
    let n_qubits = candidates.len() as u32;
    let max_w = candidates
        .iter()
        .map(|c| c.weight)
        .fold(f64::NEG_INFINITY, f64::max);
    let min_w = candidates
        .iter()
        .map(|c| c.weight)
        .fold(f64::INFINITY, f64::min);
    let range = max_w - min_w;

    let mut instructions = Vec::new();
    for (i, c) in candidates.iter().enumerate() {
        let normalized = if range > 1e-12 {
            (c.weight - min_w) / range
        } else {
            0.5
        };
        instructions.push(rotation(
            GateKind::Ry,
            &[i as u32],
            normalized * std::f64::consts::PI,
        ));
    }
    if n_qubits >= 2 {
        for i in 0..n_qubits {
            let j = (i + 1) % n_qubits;
            instructions.push(cz(i, j));
        }
    }
    for i in 0..n_qubits {
        instructions.push(gate(GateKind::H, &[i]));
    }
    instructions.extend(measure_all(n_qubits, "c"));

    Ok(QuantumProgram {
        ir_version: IR_VERSION,
        n_qubits,
        classical_registers: vec![ClassicalRegister {
            name: "c".to_string(),
            n_bits: n_qubits,
        }],
        parameters: vec![],
        instructions,
        metadata: ProgramMetadata {
            name: Some("q8-quantum-rank".to_string()),
            source: Some("meristem-q8".to_string()),
        },
    })
}

fn handle_rank(
    candidates: Vec<QuantumRankCandidate>,
    shots: Option<u64>,
    seed: Option<u64>,
    backend_id: Option<String>,
) -> Result<QuantumRankResult, String> {
    let program = build_rank_program(&candidates)?;
    let (result, decision) = run_program(&program, shots, seed, backend_id.clone())?;
    let counts = counts_of(&result.outcome)?;
    let total: u64 = counts.values().sum();

    // Marginal P(qubit_i == 1) across every sampled shot -- the ranking score.
    let mut scored: Vec<(usize, f64)> = (0..candidates.len())
        .map(|i| {
            let ones: u64 = counts
                .iter()
                .filter(|(key, _)| key.as_bytes().get(i) == Some(&b'1'))
                .map(|(_, count)| *count)
                .sum();
            let p = if total > 0 {
                ones as f64 / total as f64
            } else {
                0.0
            };
            (i, p)
        })
        .collect();
    scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));

    let ranked_candidates = scored
        .iter()
        .enumerate()
        .map(|(rank, (i, probability))| QuantumRankedCandidate {
            id: candidates[*i].id.clone(),
            weight: candidates[*i].weight,
            probability: *probability,
            rank,
        })
        .collect();

    Ok(QuantumRankResult {
        run: run_metadata(&result, true),
        operation: QuantumOperationKind::Rank,
        planner: planner_report(&decision, &backend_id),
        ranked_candidates,
    })
}

// ── OptimizeQaoa ─────────────────────────────────────────────────────────

/// One fixed-parameter QAOA layer set (H-init, then `p_layers` × (Rzz cost + Rx
/// mixer) at a canonical FIXED angle schedule — NOT a variational optimizer loop; a
/// classical outer loop tuning `(gamma, beta)` is explicitly out of Q8's scope, see
/// the module doc) over a caller-supplied weighted Max-Cut instance.
const QAOA_GAMMA: f64 = std::f64::consts::FRAC_PI_4;
const QAOA_BETA: f64 = std::f64::consts::FRAC_PI_8;

/// Resolved `(source_index, target_index, weight)` Max-Cut edges, indices
/// into the caller-supplied `nodes` slice.
type ResolvedQaoaEdges = Vec<(u32, u32, f64)>;

fn build_qaoa_program(
    nodes: &[String],
    edges: &[QuantumQaoaEdge],
    p_layers: u32,
) -> Result<(QuantumProgram, ResolvedQaoaEdges), String> {
    if nodes.is_empty() {
        return Err("optimize_with_qaoa requires at least one node".to_string());
    }
    if nodes.len() > MAX_HIGH_LEVEL_QUBITS {
        return Err(format!(
            "optimize_with_qaoa supports at most {MAX_HIGH_LEVEL_QUBITS} nodes per call \
             (one qubit each); pull a smaller candidate subgraph and call again"
        ));
    }
    if p_layers == 0 {
        return Err("p_layers must be at least 1".to_string());
    }
    let index_of: HashMap<&str, u32> = nodes
        .iter()
        .enumerate()
        .map(|(i, n)| (n.as_str(), i as u32))
        .collect();
    let mut resolved_edges = Vec::with_capacity(edges.len());
    for e in edges {
        let u = *index_of
            .get(e.source.as_str())
            .ok_or_else(|| format!("edge source '{}' is not in nodes", e.source))?;
        let v = *index_of
            .get(e.target.as_str())
            .ok_or_else(|| format!("edge target '{}' is not in nodes", e.target))?;
        if u == v {
            return Err(format!(
                "self-loop edge on node '{}' is not a valid Max-Cut edge",
                e.source
            ));
        }
        resolved_edges.push((u, v, e.weight));
    }

    let n_qubits = nodes.len() as u32;
    let mut instructions = Vec::new();
    for i in 0..n_qubits {
        instructions.push(gate(GateKind::H, &[i]));
    }
    for _layer in 0..p_layers {
        for (u, v, w) in &resolved_edges {
            instructions.push(rotation(GateKind::Rzz, &[*u, *v], 2.0 * QAOA_GAMMA * w));
        }
        for i in 0..n_qubits {
            instructions.push(rotation(GateKind::Rx, &[i], 2.0 * QAOA_BETA));
        }
    }
    instructions.extend(measure_all(n_qubits, "c"));

    let program = QuantumProgram {
        ir_version: IR_VERSION,
        n_qubits,
        classical_registers: vec![ClassicalRegister {
            name: "c".to_string(),
            n_bits: n_qubits,
        }],
        parameters: vec![],
        instructions,
        metadata: ProgramMetadata {
            name: Some("q8-optimize-with-qaoa".to_string()),
            source: Some("meristem-q8".to_string()),
        },
    };
    Ok((program, resolved_edges))
}

fn handle_qaoa(
    nodes: Vec<String>,
    edges: Vec<QuantumQaoaEdge>,
    p_layers: u32,
    shots: Option<u64>,
    seed: Option<u64>,
    backend_id: Option<String>,
) -> Result<QuantumQaoaResult, String> {
    let (program, resolved_edges) = build_qaoa_program(&nodes, &edges, p_layers)?;
    let (result, decision) = run_program(&program, shots, seed, backend_id.clone())?;
    let counts = counts_of(&result.outcome)?;

    let mut best_key: Option<&str> = None;
    let mut best_cut = f64::NEG_INFINITY;
    for key in counts.keys() {
        let bits: Vec<bool> = key.bytes().map(|b| b == b'1').collect();
        let cut: f64 = resolved_edges
            .iter()
            .filter(|(u, v, _)| bits.get(*u as usize) != bits.get(*v as usize))
            .map(|(_, _, w)| w)
            .sum();
        if cut > best_cut {
            best_cut = cut;
            best_key = Some(key.as_str());
        }
    }
    let best_key = best_key.ok_or("backend returned no measurement outcomes")?;
    let partition: BTreeMap<String, u8> = nodes
        .iter()
        .enumerate()
        .map(|(i, node_id)| {
            let bit = best_key.as_bytes().get(i).copied() == Some(b'1');
            (node_id.clone(), u8::from(bit))
        })
        .collect();

    Ok(QuantumQaoaResult {
        run: run_metadata(&result, true),
        operation: QuantumOperationKind::OptimizeQaoa,
        planner: planner_report(&decision, &backend_id),
        partition,
        cut_value: best_cut,
        p_layers,
        variational_optimizer: "fixed_params_v0".to_string(),
    })
}

// ── Expectation ──────────────────────────────────────────────────────────

/// Bit position of `(register, index)` within `ClassicalMemory::bitstring`'s
/// concatenated encoding (`medulla-quantum-sim`'s own doc: registers in declaration
/// order, MSB-first within each register) — every declared register contributes
/// its `n_bits` to the running offset regardless of whether this program's
/// instructions ever measure into it.
fn bit_offsets(registers: &[ClassicalRegister]) -> HashMap<&str, usize> {
    let mut offsets = HashMap::new();
    let mut running = 0usize;
    for reg in registers {
        offsets.insert(reg.name.as_str(), running);
        running += reg.n_bits as usize;
    }
    offsets
}

fn resolve_observable_positions(
    program: &QuantumProgram,
    observable_qubits: &[u32],
) -> Result<Vec<usize>, String> {
    if observable_qubits.is_empty() {
        return Err("quantum_expectation requires at least one observable qubit".to_string());
    }
    let offsets = bit_offsets(&program.classical_registers);
    let mut qubit_to_bit: HashMap<u32, (&str, u32)> = HashMap::new();
    for instr in &program.instructions {
        if let Instruction::Measure {
            qubit,
            classical_bit,
        } = instr
        {
            qubit_to_bit.insert(
                *qubit,
                (classical_bit.register.as_str(), classical_bit.index),
            );
        }
    }
    observable_qubits
        .iter()
        .map(|q| {
            let (register, index) = qubit_to_bit.get(q).ok_or_else(|| {
                format!(
                    "observable qubit {q} is not measured into a classical bit by the \
                     submitted program -- quantum_expectation never auto-appends a \
                     measurement to a caller's circuit"
                )
            })?;
            let base = offsets.get(register).ok_or_else(|| {
                format!(
                    "classical register '{register}' is referenced by a Measure but not declared"
                )
            })?;
            Ok(base + *index as usize)
        })
        .collect()
}

/// Sample-mean estimate of `<psi| Z_{q0} Z_{q1} ... |psi>` from measured shot counts:
/// each shot contributes `+1`/`-1` per the parity of the observable qubits' measured
/// bits, averaged over shots. Standard error uses the fact that every per-shot
/// contribution is `+-1`-valued, so `Var[X] = 1 - E[X]^2` exactly (no separate
/// second-moment accumulation needed). ALWAYS treated as a sampled (non-exact)
/// estimate at this layer -- see `handle_expectation`.
fn expectation_from_counts(counts: &BTreeMap<String, u64>, positions: &[usize]) -> (f64, f64) {
    let total: u64 = counts.values().sum();
    if total == 0 {
        return (0.0, 0.0);
    }
    let mut sum = 0.0f64;
    for (key, count) in counts {
        let bytes = key.as_bytes();
        let mut parity = 1.0f64;
        for &p in positions {
            if bytes.get(p).copied() == Some(b'1') {
                parity *= -1.0;
            }
        }
        sum += parity * (*count as f64);
    }
    let n = total as f64;
    let mean = sum / n;
    let variance = (1.0 - mean * mean).max(0.0);
    let stderr = if n > 1.0 { (variance / n).sqrt() } else { 0.0 };
    (mean, stderr)
}

fn handle_expectation(
    program_json: serde_json::Value,
    observable_qubits: Vec<u32>,
    shots: Option<u64>,
    seed: Option<u64>,
    backend_id: Option<String>,
) -> Result<QuantumExpectationResult, String> {
    let program: QuantumProgram = serde_json::from_value(program_json)
        .map_err(|e| format!("program does not decode as a QuantumProgram: {e}"))?;
    let positions = resolve_observable_positions(&program, &observable_qubits)?;
    let (result, decision) = run_program(&program, shots, seed, backend_id.clone())?;
    let counts = counts_of(&result.outcome)?;
    let (value, stderr) = expectation_from_counts(counts, &positions);

    // `expectation_value` is ALWAYS a sample-mean estimate over measured shot counts
    // in this implementation (never a closed-form amplitude computation), so it is
    // ALWAYS `proposal: true` here too -- an expectation value estimated this way is
    // exactly the "sampled/noisy" case Q0's `into_hard_constraint()` gate is built to
    // reject, independent of whatever `result.is_exact()` says about the raw backend
    // run underneath it (see the module doc's exactness section). A genuinely exact,
    // closed-form expectation path (no sampling, `stderr` structurally absent rather
    // than `0.0`) is a real future upgrade this response shape has room for -- it is
    // not implemented by this lane.
    Ok(QuantumExpectationResult {
        run: run_metadata(&result, true),
        operation: QuantumOperationKind::Expectation,
        planner: planner_report(&decision, &backend_id),
        observable_qubits,
        expectation_value: value,
        stderr,
    })
}

/// `list_backends` (MEDULLA-QUANTUM-WISDOM-R011): every backend registered for
/// quantum runs — the two local simulators first, then each hardware provider
/// R004's cached registration holds. A pure local read of the cached registry:
/// nothing runs, no planner decision is made, and no credential value appears —
/// each entry is id/family/provider/exactness/remaining-quota only. When the
/// registration cache holds a partial-credential refusal, this surfaces it
/// unchanged (the declared `INVALID_ARGUMENT` naming the missing variables).
fn handle_list_backends() -> Result<QuantumBackendListResult, String> {
    let sv = StateVectorSimulator::new();
    let stab = StabilizerSimulator::new();
    let mut backends = vec![local_entry(&sv), local_entry(&stab)];
    backends.extend(hardware::entries()?);
    Ok(QuantumBackendListResult {
        operation: QuantumOperationKind::ListBackends,
        backends,
    })
}

/// The listing entry for one local simulator: provider `local`, no quota budget
/// (the simulators are free and effectively unlimited — see the module doc).
fn local_entry(backend: &dyn QuantumBackend) -> QuantumBackendEntry {
    QuantumBackendEntry {
        backend_id: backend.backend_id().0.clone(),
        family: serde_name(backend.family()).expect("a backend family serializes to a string"),
        provider: "local".to_string(),
        exact_capable: backend.capabilities().is_exact_capable,
        remaining_quota: None,
    }
}
