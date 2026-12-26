# MEDULLA-QUANTUM-WISDOM research

Governing spec: [spec.md](spec.md). Questions asked before writing the
rows, and the evidence found in the repositories at the revision this
spec lands on (2026-12-11).

## What does the quantum surface do today?

The served quantum method carries three operations (rank, optimize-QAOA
and expectation) over a registered backend, gated by default-off
features. Results are always proposals: the result contract offers
`into_proposal` and reserves `into_hard_constraint` for exact results
(it returns `NotExactError` for an inexact result and succeeds for the
backend-exact statevector result, no production caller calls it, and the
h-compute handler always marks an expectation as a proposal). The planner selects a backend by rule (PlannerRule
R0-R5); the statevector simulator carries a hard ceiling of 24 qubits
with a memory model of 16·2^n bytes; the stabilizer simulator covers
Clifford circuits. The hardware crate carries three adapter modules, a
credential path, a quota ledger, a job machine and a registration macro
— but nothing outside the crate registers a backend, so hardware is
present but unreachable. The workload path already writes `:QuantumJob`,
`:Claim` and `:Evidence` nodes for its max-cut proposals with the
unvalidated claim state, and never mutates the candidate subgraph.

## Where do the run's facts live today?

In the caller's trace and the workload's write-back — not as a general
run record. The program hash, the backend, the shots and counts, the
planner audit and the exactness live on the `QuantumResult` value and in
the job payload; nothing persists them as graph records for every run.
That is the gap R001 closes.

## Which surface verifies a Lean certificate?

The proof-checking connector (lean-mcp) already checks a project, file
or declaration against a pinned toolchain and answers a receipt with
checker id, toolchain version, declaration, artifact digest, axioms,
has_sorry and verdict, failing on `sorry` by its own rule. The engine
adds no checker and pins no toolchain of its own.

## Where do molecule descriptors come from?

The direction names a periodic-table connector sourcing molecules from
public chemistry databases; that repo does not exist in the
organization (checked 2026-12-11 against the organization's repository
list). The descriptor contract therefore rides the source-adapter
lifecycle the connector SDK governs (stages, checkpoints, bounded pages,
idempotent submission), and the gap is recorded below. The databases
themselves (public chemistry compounds and nomenclature) are data
sources, named here as the intended provenance of the descriptors.

## Is the ceiling 24 or 40 qubits?

The code says 24 (`STATEVECTOR_MAX_QUBITS`); the owner direction says
">40". The routing rule must fire above the ceiling that exists, so the
code constant governs and the direction's figure is recorded as owner
intent (D-1). If the ceiling is raised, the rule follows the constant —
the row never hard-codes either number.

## Honest limits

These limits are part of the spec's honesty contract, not caveats:

- Sampling is not an oracle. A quantum run on hardware or simulator
  returns samples from a distribution; its statistical error grows with
  circuit depth and noise. Only the analytic path (R009) can be certified exact, and
  a sampled expectation is never certified, although the statevector backend
  flags its own result `is_exact` (D-5).
- The classical simulation ceiling is real. Statevector simulation is
  bounded by 16·2^n bytes of memory (24 qubits today); the stabilizer
  simulator covers Clifford circuits. Above the ceiling the engine
  routes to hardware or refuses — it never simulates what it cannot.
- A VQE ground-state estimate inherits ansatz and shot noise. The
  reference-energy comparison is recorded precisely so the estimate is
  judged, never believed.
- QAOA on near-term hardware is a heuristic optimizer, not an exact
  solver. The recorded classical-baseline comparison is the honesty
  mechanism: a quantum result never wins by default.

## Grounding

- Served method: `crates/medulla-protocol-types/src/protocol/method/method_04.rs:578` (`Method::Quantum`).
- Features: root `Cargo.toml:1353` (`quantum`, default-off), `:1356` (`quantum-hardware`), `:1362` (`quantum-sim`), `:1378` (`quantum-jobs`), `:1406` (`quantum-agent-api`).
- Result contract: `crates/medulla-quantum-core/src/result.rs:66` (`QuantumResult`), `:185` (`is_exact`), `:192` (`into_hard_constraint`, `NotExactError`), `:204` (`into_proposal`).
- Planner: `crates/medulla-quantum-core/src/planner.rs:55` (PlannerRule), `:116` (`select_backend`).
- Simulation ceiling: `crates/medulla-quantum-sim/src/statevector.rs:366` (`STATEVECTOR_MAX_QUBITS: u32 = 24`); memory model: `crates/medulla-quantum-core/src/estimate.rs:204`.
- Handler: `crates/medulla-handler-compute/src/quantum.rs:119` (`handle`: rank, optimize-QAOA, expectation; proposal-only today).
- Workload path: `crates/medulla-quantum-workloads/src/propose.rs:226` (`plan_maxcut_proposal`), `:338` (`commit_maxcut_proposal`: `:QuantumJob`, `:Claim`, `:Evidence` writes); `subgraph.rs:61` (`pull_candidate_subgraph`); `run.rs:99` (`run_qaoa_maxcut`).
- Job path: `crates/medulla-quantum-jobs/src/job.rs:94` (`QuantumJobPayload`), `:182` (`submit_quantum_job`), `:266` (`claim_and_run_quantum_job`); claim state: `crates/medulla-jobs/src/claim.rs:59` (`CLAIM_VALIDATION_STATE`).
- Epistemic edges: `crates/medulla-epistemic/src/model.rs:25` (`classify_relationship`).
- Hardware crate: `crates/medulla-quantum-hardware/src/registry.rs:611` (`impl_hardware_backend`), plus `ibm.rs`, `braket.rs`, `azure.rs`, `credentials.rs`, `quota.rs`, `job_machine.rs` — no registration outside the crate.
- Write guard (SHACL verification path): `crates/medulla-server-batch-compile/src/icv_guard.rs:286` (`CoreIcvGuard::check_graph`).
- Cross-repo rows: CONN-LEAN-MCP-R001 (the proof-checking surface), SCION-SOURCE-INGEST-R001 (the source-adapter lifecycle).

## Assumptions

- A-1: The quantum feature surface is default-off and stays so for the crate-level `default` of every quantum crate; the root `full` carries the features since MEDULLA-QUANTUM-WISDOM-R010 (this assumption is superseded for the root package). Status: resolved-by-fact `Cargo.toml:1353`. Decision: the family specifies behaviour when the features are on and enables nothing by default.
- A-2: Results are always proposals today. Status: resolved-by-fact `crates/medulla-quantum-core/src/result.rs:204`. Decision: R002 keeps the proposal as the default state; admission requires a recorded verdict.
- A-3: `into_hard_constraint` is reserved for exact results. Status: resolved-by-fact `crates/medulla-quantum-core/src/result.rs:192`. Decision: R009 is the only path that lifts the reservation, and only with a recorded certificate.
- A-4: The hardware adapters exist but nothing registers them. Status: resolved-by-fact `crates/medulla-quantum-hardware/src/registry.rs:611`. Decision: R004 wires registration behind secret-store credentials; no adapter code changes.
- A-5: The owner's ">40 qubits" figure and the code's 24-qubit ceiling disagree. Status: decided D-1. Decision: the code ceiling governs the routing rule; the rule fires above whatever the constant says.

## Gap sweep

- crud: MEDULLA-QUANTUM-WISDOM-R001 owns create and read of run records; MEDULLA-QUANTUM-WISDOM-R002 owns the admission transition; deletion and retention of run records are out of this family — records are immutable graph facts.
- consumers: MEDULLA-QUANTUM-WISDOM-R002 (admitted knowledge is consumed by the graph's readers); the served quantum method's callers are the production consumers; a served door over these records is a later arbora lane.
- config: MEDULLA-QUANTUM-WISDOM-R006 names the cost and queue budgets; MEDULLA-QUANTUM-WISDOM-R009's certificate obligations and MEDULLA-QUANTUM-WISDOM-R002's verify bound are named settings.
- docs: n/a: spec.md, plan.md, data-model.md and quickstart.md document the family; the implementation lane's user docs follow the row.
- observability: MEDULLA-QUANTUM-WISDOM-R001 (the run records are the family's observability surface) and MEDULLA-QUANTUM-WISDOM-R006 (the spend ledger).
- security-privacy: MEDULLA-QUANTUM-WISDOM-R004 (credentials only from the secret store, never from a call argument).
- performance: MEDULLA-QUANTUM-WISDOM-R005 and MEDULLA-QUANTUM-WISDOM-R006 carry the family's binding budgets (planner p99, budget gates).
- deploy: n/a: the quantum features stay default-off; deployment shape does not change.
- non-goals: n/a: no new simulator, verifier, adapter or feature; the molecule-source connector repo the direction names does not exist yet and the exact hardware backends' commercial terms are out of scope — the engine's contract with them is the registry and the budgets, nothing more.

## Contradictions

- same-repo: none found; the public-engine-contract family owns the served quantum method's wire shape and the state-naming rows, and this family adds no method and renames nothing.
- cross-repo-index: none found; no row of another repository claims quantum run provenance, proposal admission or hardware registration.
- constitution: none found; every row names a budget and a benchmark, and no row adds a crate.
- ecosystem-boundaries: none found; medulla owns storage, query and reasoning, the proof-checking surface stays lean-mcp's, and the source lifecycle stays the connector SDK's.

## Decisions

- D-1: The code's statevector ceiling (`STATEVECTOR_MAX_QUBITS`, currently 24) governs the routing rule of R005; the direction's ">40 qubits" figure is recorded as owner intent, and the rule fires above whatever the constant says.
- D-2: The verify gate of R002 names exactly three verifiers — SHACL shapes (the write guard), OWL consistency (the reasoner), Lean certificates (the proof-checking surface); the engine builds no fourth.
- D-3: Molecule descriptors ride the source-adapter lifecycle until a periodic-table connector repo exists; the gap is recorded in the Gap sweep and no row waits on the missing repo.
- D-5: `QuantumResult::is_exact` stays the backend's own claim (the statevector backend builds its result with `new_exact`, `crates/medulla-quantum-sim/src/statevector.rs:99`) and the response keeps surfacing it verbatim; the hard-constraint gate of R009 is the added exactness certificate, not a redefinition of the flag. Rejected: forcing `exact: false` on every sampled result — that changes the served wire field the public-engine-contract family owns.
- D-6: R006 splits the budgets by what is knowable before submission. The cost check is the existing conservative shot-based reservation (`try_reserve`, `crates/medulla-quantum-hardware/src/quota.rs:235`; exact cost is unavailable before submission), the queue check at submission compares the stated queue-time budget to a per-backend cap, and QUEUE_TIME_EXPIRED cancels a job whose wait outlasts its budget. R004's BACKEND_QUOTA_EXHAUSTED is the backend's window quota, R006's COST_BUDGET_EXCEEDED is the per-run budget, both read the one ledger. Rejected: a pre-submission queue estimate, because no adapter exposes one.
- D-7: R004 reads credentials from the named environment variable the deployment fills from the secret store, the only credential path in `credentials.rs`; the engine has no direct secret-store client. Rejected: a new in-engine secret-store client.
- D-8: The molecule source supplies the qubit Hamiltonian as Pauli terms next to the descriptor (the source owns the fermion-to-qubit mapping, because it holds the chemistry); the engine owns the variational loop as a workload in `crates/medulla-quantum-workloads` with a derivative-free optimizer written there (planned), evaluating the expectation op of the served quantum method. Rejected: deriving the Hamiltonian in the engine (it would put chemistry data handling into a store-side crate the descriptor deliberately keeps free of it) and an optimizer owned by the caller (the 600 s budget could not be enforced).
- D-9: A run record is keyed by the job id and the claim lease epoch (`claim.lease.epoch`, `crates/medulla-quantum-jobs/src/job.rs:278`); a lease-expired claim that reruns appends a record under its own epoch, and a result cites the epoch of the claim that completed it, so trace-to-run is unambiguous. Rejected: replacing the earlier record (it erases the evidence of the expired attempt).
- D-4: Every benchmark is a new key in `crates/medulla-plan/benches/thresholds.json` with the baseline recorded on first run, the pattern the federated-query rows established.

## Alternatives

- Treating a high-shot sampled result as exact. Rejected: sampling is not an oracle; exactness comes only from the analytic path (Honest limits, R009).
- A fourth in-engine verifier for certificates. Rejected: the engine owns no toolchain; the proof-checking surface owns checking (D-2).
- Registering the hardware adapters unconditionally at build. Rejected: credentials must come from the secret store, and an uncredentialed backend must stay unreachable (R004).
- Auto-admitting a quantum result that beats its baseline. Rejected: a quantum result never wins by default; admission needs the verify gate plus a recorded advantage (R008).
- Hard-coding the 40-qubit figure from the direction. Rejected: the rule must follow the constant that exists (D-1).

## Review

- Author: the rq-specs lane authoring agent
- Reviewer: independent review agent (not the author), 2026-12-17
- R-1: The first draft routed programs "above 40 qubits" per the direction; the code ceiling is 24, so the rule would never fire between the two numbers. Closed by: decided D-1
- R-2: The first draft let a workload commit its result when the quantum side beat the baseline; the rule is never-by-default. Closed by: MEDULLA-QUANTUM-WISDOM-R008
- R-3: The first draft had the chemistry workload depend on rows of the nonexistent molecule-source repo, which cannot resolve. Closed by: decided D-3
- R-4: R009 and the research said `into_hard_constraint` returns `NotExactError` today and that a sampled result "can never carry `exact: true`". The code contradicts both: the statevector backend builds its result with `new_exact` (`statevector.rs:99`), so `into_hard_constraint` succeeds on it, and the h-compute handler surfaces `is_exact` verbatim next to an unconditional `proposal: true` (`quantum.rs:687`). The row now gates hard constraints on a recorded certificate and leaves the backend flag alone. Closed by: MEDULLA-QUANTUM-WISDOM-R009 and decided D-5
- R-5: R005 and Grounding cited `crates/medulla-quantum-sim/src/estimate.rs:213`, which does not exist; the estimator is `crates/medulla-quantum-core/src/estimate.rs`. R002 and Grounding cited `icv_guard.rs:273` as the SHACL path; that line is an unrelated constructor and `check_graph` is at line 286. Cites corrected. Closed by: MEDULLA-QUANTUM-WISDOM-R005
- R-6: R005 named the private constant `STATEVECTOR_MAX_QUBITS` as the planner's ceiling; the planner reads the descriptor capability `max_qubits_statevector` (`planner.rs:97`). The Clifford-to-stabilizer route and the no-backend refusal already exist (`R1CliffordStabilizer`, `NoBackendAvailable`), so the row overlapped existing behaviour without saying so. The row now names the real seam and the new part. Closed by: MEDULLA-QUANTUM-WISDOM-R005
- R-7: R005 routes to hardware "within budget" but did not depend on R006, which owns the budgets. Depends now lists R006; R006 depends only on R004, so no cycle forms. Closed by: MEDULLA-QUANTUM-WISDOM-R005
- R-8: R004 required a credential "in the secret store" and read "only from the secret store"; `credentials.rs` reads named environment variables the deployment fills from the secret store, and the engine cannot observe the store. Closed by: decided D-7
- R-9: R006 demanded refusal of a submission over the queue-time budget, but no adapter exposes a queue estimate before submission, and the exact cost is "unavailable before submission" (`registry.rs:521`). QUEUE_TIME_EXPIRED had no behaviour or test. The row now separates the pre-submission checks from the cancel-on-wait check and binds a test. Closed by: decided D-6
- R-10: R002 depends on R001's run record but its refusal list could not express a missing record; the matrix cell claimed a refusal no code carried. R002 now refuses with QUANTUM_PROVENANCE_INCOMPLETE. Closed by: MEDULLA-QUANTUM-WISDOM-R002
- R-11: The R007 failure-mode cell for a missing dependency said the workload "adds no dependency", yet the row depends on R002 and on a molecule source path that does not exist. The cell now says so. Closed by: MEDULLA-QUANTUM-WISDOM-R007
- R-12: R007 promises a VQE ground-state estimate, but the repository holds no variational loop, ansatz, optimizer or fermion-to-qubit mapping (no `vqe` or Jordan-Wigner code), and the descriptor carries "atoms, bonds, basis and nothing else", so no row says who builds the qubit Hamiltonian. The Outcome is unimplementable as written. Closed by: decided D-8
- R-13: R001 FM cells mark retry and idempotency `n/a` while stating that a lease-expired claim reruns and "appends its own record", so one job can hold two run records; R001's trace-to-run test cannot tell which one a result belongs to. Closed by: decided D-9
