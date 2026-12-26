# MEDULLA-QUANTUM-WISDOM — Implementation plan

Governing spec: [spec.md](spec.md). Rows: [requirements.md](requirements.md).

## Summary

The quantum wisdom layer makes the quantum capability honest: every
quantum run persists as a graph record (program hash, backend, shots and
counts, planner audit, exactness); every proposal becomes knowledge only
after a named verifier (SHACL, OWL consistency, or a Lean certificate)
passes, with the verdict and provenance recorded; hardware backends
register behind secret-store credentials; the planner routes above the
statevector simulation ceiling by rule (Clifford to the stabilizer
simulator, non-Clifford to registered hardware, refusal otherwise) with
cost and queue budgets on every hardware run; the chemistry workload
records its VQE estimate with the reference comparison; combinatorial
workloads record the classical baseline beside the quantum proposal and
never admit the quantum side by default; and the exact analytic
expectation path is the only route to `exact: true` and to a hard
constraint.

## Technical Context

- **Language/Version**: Rust (the engine's stable toolchain line); the
  quantum features are default-off and stay so.
- **Primary Dependencies**: the workspace's own crates only —
  `medulla-quantum-core`, `medulla-quantum-sim`, `medulla-quantum-hardware`,
  `medulla-quantum-jobs`, `medulla-quantum-workloads`, `medulla-handler-compute`,
  the epistemic and jobs crates, the write guard. No new external
  dependency: the engine adds no simulator, no verifier and no adapter.
- **Storage**: the existing graph (run records, verdict records,
  comparison records) and the secret store (backend credentials). No
  second store.
- **Testing**: pytest bound tests per row (planned names in
  [test-spec.md](test-spec.md)); benchmark baselines recorded in
  `crates/medulla-plan/benches/thresholds.json`.
- **Target Platform**: single-node engine; the hardware path runs only
  where the features and credentials exist.
- **Project Type**: a library-plus-server extension of the existing
  quantum crates; additive modules only.
- **Performance Goals**: every row names its budgets (the constitution's
  budget rule); the binding goals are the verify gate (30 s), the
  planner (10 ms p99) and the provenance write (5 ms p99 added to job
  completion).
- **Constraints**: specs only in this lane — no code, no benchmark run,
  no quantum feature enabled. Cargo is not run on the authoring host.
- **Scale/Scope**: programs up to the statevector ceiling (24 qubits)
  for simulation, hardware routing above it; molecules within the
  simulator ceiling; subgraphs within the encoding ceiling — the scales
  the budgets name.

## Constitution Check

- R-I (native Rust, crate limits): every module lands inside an existing
  quantum crate; the family adds no crate.
- R-II (deadlines): every run path names its budget and refusal; no row
  waits on an unbounded backend call.
- R-III (budgets and benchmark per row): every row carries `Budget:` and
  `Benchmark:` clauses naming a `thresholds.json` key.
- Honesty: sampling is never an oracle, the classical simulation ceiling
  is stated, and no quantum result is admitted over a recorded better
  baseline by default.

## Project Structure

This family's layout (all paths inside existing crates):

```text
crates/medulla-quantum-core/src/verify.rs      # R002, R009: verify dispatch, verdict, exactness gate
crates/medulla-quantum-core/src/provenance.rs  # R001: run record writer
crates/medulla-quantum-workloads/src/baseline.rs # R008: classical baseline solver
crates/medulla-quantum-workloads/src/chemistry.rs # R007: VQE workload
crates/medulla-quantum-hardware/src/registry.rs   # R004: registration wiring (existing file)
crates/medulla-quantum-hardware/src/quota.rs      # R006: budget ledger (existing file)
specs/quantum-wisdom/contracts/                 # the two cross-repo seams
```

## Phase 0: Research

Unknowns resolved before writing the rows (each answer is in
[research.md](research.md)):

- What the quantum surface does today and where its honesty gaps are
  (answered — Grounding: results are always proposals, `into_hard_constraint`
  is reserved, adapters unregistered, ceiling at 24 qubits).
- Where a run's facts live today (answered — the caller's trace and the
  `:QuantumJob` write-back of the workload path; the family generalizes
  it into run records).
- Which surface verifies a Lean certificate (answered — the
  proof-checking connector, CONN-LEAN-MCP-R001).
- Which repo owns the molecule sources the direction names (answered —
  the named connector repo does not exist; the source-ingest lifecycle
  carries the descriptors; research.md, Gap sweep).
- Whether the owner's ">40 qubits" figure or the code ceiling governs
  (answered — the code ceiling governs; research.md, D-1).

## Phase 1: Design

- **Owner.** medulla owns every row: the provenance records, the verify
  dispatch, the registration wiring, the routing rules, the budget gates,
  the workload records and the exactness certificate. The proof-checking
  surface stays lean-mcp's; the source lifecycle stays the connector
  SDK's.
- **Cohesion.** One family, one rule: nothing quantum enters the graph as
  knowledge without a recorded verdict and provenance. The rows are that
  rule's mechanisms.
- **Dependency direction.** Provenance (R001) first; the verify gate
  (R002) on provenance; the certificate seam (R003) on the gate;
  registration (R004) on provenance; routing (R005) on registration;
  budgets (R006) on registration; the workloads (R007, R008) on the
  gate; the exact path (R009) on provenance and the gate. No cycle.
- **Interface depth.** None new — every module sits inside an existing
  crate and implements an existing seam (the result contract, the job
  store, the write guard, the epistemic spine); the family adds no public
  trait.
- **Special cases.** Refusal is the default: an undecided verification,
  a missing certificate, an over-budget submission, an unroutable program
  and an uncertified exactness all refuse, and a refused quantum result
  never becomes knowledge.
- **State.** Durable state lives in the graph (run, verdict and
  comparison records) and the secret store (credentials); no row adds a
  state file.
- **Environment.** Budgets and bounds are named settings, never
  literals; the quantum features stay default-off.

## Phase 2: Task approach

Tasks land producer-first: provenance (R001) before the verify gate
(R002); the gate before the certificate seam (R003) and the workloads
(R007, R008); registration (R004) before routing (R005) and budgets
(R006); the exact path (R009) last, lifting the h-compute reservation
only when it lands. Each task lands its row's bound tests from
[test-spec.md](test-spec.md) with the row.

## Complexity Tracking

No row bypasses a constitution principle. The family adds no crate, no
store, no simulator, no verifier and no suppression.

## Build contract

- Spec gates on every commit that touches this suite: the pipelines
  `spec` hook (spec-standard, plan-conformance, contract-coverage) with
  `PIPELINES_SPEC_ID_INDEX` set.
- Bound tests for the landed rows (static tier — no engine build):
  `pytest tests/test_quantum_provenance.py tests/test_quantum_verify.py tests/test_quantum_lean.py tests/test_quantum_backends.py tests/test_quantum_planner.py tests/test_quantum_budgets.py tests/test_quantum_chemistry.py tests/test_quantum_workloads.py tests/test_quantum_exact.py -v`.
- Rust is never compiled in the spec lane; the CI jobs judge the build.

## Production caller chain

The served quantum method (`Method::Quantum`: rank, optimize-QAOA and
expectation over a registered backend) is the production entry point: a
client call reaches the h-compute handler, the workload or simulator
runs, and the provenance writer commits the run record before the result
returns. The chain per row is named in its `Caller chain:` clause; the
family adds no background worker and no scheduled path.

### Withdrawn verification evidence

- `MEDULLA-QUANTUM-WISDOM-R001`: The row was named by a commit that filed or progressed it without landing the proof its tests name; acceptance stays open until those planned tests are written and bound.

### Amendments 2026-12-18 (3.3.7 hardening)

- Wiring (R001, R004, R008, R010). Three new features carry the three crates that MEDULLA-CONTRACT-R085.7 names: `quantum-jobs` (`medulla-handler-jobs`, call site `jobs/executor_loop.rs`), `quantum-hardware` and `quantum-workloads` (`medulla-handler-compute`, call site `quantum.rs`). The root `full` carries them (R010 lists five features). Rejected: a single umbrella `quantum` feature that pulls all three, because the base `quantum` feature of the root package means "contracts only" and a build that wants simulators without network adapters must stay possible.
- R001 writes through the job worker, not through the synchronous `Quantum` handler, because that handler has no graph write and its policy row has no durability domain. Rejected: giving the handler a write path, which would change the policy row of a method the public contract owns.
- R002 puts the verifier trait in `medulla-quantum-core` and the three adapters in `medulla-handler-jobs`, because SHACL and OWL checks live in crates that `medulla-quantum-core` must not depend on.
- R005 adds rule R6 instead of widening R0, because R0 means "caller names hardware" and the overflow route is automatic.
- R007 adds a served op `ground_state` (wire change) instead of hiding VQE inside `expectation`, so the 600 s bound is enforced by the loop's owner.
- R009 certificate error bound is `8 * G * 2^-53`, a conservative per-gate bound; rejected: a data-dependent bound, which a test cannot state before the run.
- R009 and R008 add response fields (wire change, additive); rejected: new ops, which would duplicate the request shapes.

## Cross-repo seams

- Lean certificate verification — a proposal's Lean certificate is checked by the proof-checking surface and its receipt recorded with the verdict — provider lean-mcp `CONN-LEAN-MCP-R001`; consumer medulla `MEDULLA-QUANTUM-WISDOM-R003` — [contracts/lean-certificate-verification.md](contracts/lean-certificate-verification.md)
- Molecule sources — chemistry workloads source molecule descriptors through the certified source-ingest path — provider scion-sdk `SCION-SOURCE-INGEST-R001`; consumer medulla `MEDULLA-QUANTUM-WISDOM-R007` — [contracts/molecule-sources.md](contracts/molecule-sources.md)

Seam filing: the molecule-source connector repo the direction names does
not exist in the organization (research.md, Gap sweep), so the descriptor
contract rides the source-ingest lifecycle until an owner repo exists;
the consumption rows are cited here, never duplicated.

### Amendments

#### 2026-12-14: R004 delivers as a one-shot registration probe reading credential environment variables

`MEDULLA-QUANTUM-WISDOM-R004` amended from "register at
engine start behind secret-store credentials" to the delivered shape:
a one-shot registration probe per process (cached, refusal included)
reading named credential environment variables — the `*_ENV` constants
of the adapter modules, populated from the secret store at deploy time
under the existing `S3_SECRET_KEY_ENV`/`KVCACHE_TOKEN_ENV` convention.
None set → the provider stays unregistered; full set → registered with
identity, capabilities and quota; partial set → registration refused
naming the missing variable names, never values. The row's planned
`tests/test_quantum_backends.py` tests (which named a secret-store
surface and a start-time hook that the delivered code does not have)
are replaced by Rust unit tests over `credentials::StaticCredentials`
in `crates/medulla-quantum-hardware/tests/registration.rs` — no
network, no ambient environment. New rows `R010` (the release feature
set carries the four quantum features through the root `full`) and
`R011` (the served `list_backends` read over the existing
`Method::Quantum` op enum, listing id/family/provider/exactness/
remaining quota with no secrets) extend the family; `R011` also
corrects the three pre-existing `QuantumClient` facades, which sent
an externally tagged op shape the internally tagged wire enum never
read. Implementation correction (same day): R004's budget sentence
now reads "opens no connection" rather than "constructs no HTTP
client" — the row's own Shape reuses each adapter's `::new()`, which
constructs the provider's idle, never-connected transport once with
the registration; the probe itself performs no network I/O.
