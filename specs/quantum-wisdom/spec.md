# MEDULLA-QUANTUM-WISDOM — Quantum wisdom layer: propose, verify, then know

Owner: medulla. Cross-repo IDs (seams, filed in this repo's
[contracts/](contracts/)): CONN-LEAN-MCP-R001 (the proof-checking surface
that verifies Lean certificates) and SCION-SOURCE-INGEST-R001 (the
source-adapter lifecycle that carries molecule descriptors).
Public provenance: the owner direction of 2026-12-11 that the quantum
capability grows into a "wisdom" layer over the OWL/RDF/SHACL/Lean
reasoning — every quantum answer enters the graph only after a verifier
passes, with its provenance recorded, and the honest limits (sampling,
not an oracle; the classical simulation ceiling) stated, never hidden.

## Delivery mapping

Component: Quantum wisdom.
Part: eg.quantum — Quantum wisdom

Depends-on: the quantum feature surface (default-off `quantum` features:
`quantum-sim`, `quantum-agent-api`; the jobs and hardware crates are built on their own),
the served quantum method (`Method::Quantum`,
`crates/medulla-protocol-types/src/protocol/method/method_04.rs:578`),
the epistemic edge spine, the write guard, and the ontology catalog.
Extends: nothing in the ontology — the family adds verdict and provenance
records, not new vocabulary classes.
Code: the implementation lanes follow this spec; this lane files the rows.
The family is grounded in the code as it stands: results are always
proposals today (`into_proposal`), `into_hard_constraint` is reserved for
exact results, the hardware adapters exist but are unregistered, and the
statevector ceiling is 24 qubits.

## User Scenarios & Testing

### User Story 1 - A proposal becomes knowledge only when verified (Priority: P1)

As an agent or an analyst admitting a quantum or heuristic result into
the graph, I need every proposal to pass a named verifier before it
becomes knowledge, and I need the verdict and the provenance recorded
beside it, so that the graph never holds an unverified answer and every
admitted answer can be traced to the run and the verifier that produced
it.

**Acceptance Scenarios**:

1. **Given** a quantum run has completed, **When** its result is offered for admission, **Then** the run record (program hash, backend, shots and counts, planner audit, exactness) is already a graph record, and the result traces to it.
2. **Given** a proposal with a SHACL, OWL or Lean certificate, **When** the verifier passes, **Then** the verdict, the verifier id and the proposal's provenance are recorded and the result is admitted; when the verifier refuses or times out, the result stays a proposal.
3. **Given** a Lean certificate, **When** the proof-checking surface answers, **Then** the receipt (checker id, toolchain version, declaration, artifact digest, axioms, has_sorry, verdict) is recorded with the proposal, and a receipt with `sorry` or an unknown axiom is refused.

### User Story 2 - Hardware and chemistry runs stay inside their budgets (Priority: P1)

As an operator sending runs to hardware or to a chemistry workload, I
need the planner to route above the simulation ceiling by rule, every
hardware run to carry cost and queue budgets, and chemistry estimates to
arrive with their reference comparison, so that no run escapes its bound
and no estimate is read without its reference.

**Acceptance Scenarios**:

1. **Given** a program above the statevector ceiling, **When** the planner routes it, **Then** a Clifford program goes to the stabilizer simulator, a non-Clifford program goes to registered hardware within budget, and neither route available is a refusal recorded in the audit.
2. **Given** a hardware run with cost and queue budgets, **When** a budget is exceeded, **Then** the submission is refused before the backend sees it, and the spent cost and waited time are recorded with the run.
3. **Given** a molecule descriptor from the certified source path, **When** the chemistry workload estimates its ground state, **Then** the estimate is recorded as a proposal with its reference-energy comparison, and a missing reference or an over-ceiling molecule is refused.

### User Story 3 - Combinatorial answers never win by default (Priority: P2)

As a planner consumer reading a scheduling or routing answer, I need the
quantum proposal and the classical baseline both recorded with their
costs and qualities, so that I can see what the quantum run actually
bought, and the graph never admits a quantum answer over a better
baseline silently.

**Acceptance Scenarios**:

1. **Given** a max-cut workload over a medulla subgraph, **When** it runs, **Then** the quantum proposal and the classical baseline are both recorded with costs and qualities, and admission of the quantum side needs the verification gate plus a recorded quality advantage.
2. **Given** a candidate subgraph, **When** any workload runs over it, **Then** the subgraph is never mutated — the existing rule holds.

### Edge Cases

- A run whose provenance is incomplete is not committed at all — a partial run record is worse than none.
- A verifier that times out refuses admission; it never falls back to "probably fine".
- A sampled result can never be exact: exactness comes only from the analytic path, and sampling noise is not a certificate.
- A backend whose credential leaves the secret store is unregistered at the next start; runs naming it refuse rather than fall back silently.
- A molecule whose reference energy is absent refuses; the estimate is never published without its comparison.

## Competency questions

The records of this family are designed to answer:

1. Which candidate cut did the quantum run propose for this subgraph,
   what did the classical baseline say, and was the quantum side
   admitted? (provenance + baseline comparison)
2. Is this ground-state estimate verified, against which reference, and
   within which ceiling? (chemistry workload)
3. May this expectation become a hard constraint, and what is its
   exactness certificate? (exact path)
4. Which backend ran this program, at what cost, and was it inside the
   queue budget? (hardware budgets)
5. Which verifier admitted this proposal, and what did it check?
   (propose-then-verify loop)

## Requirements

- **FR-001** (row `MEDULLA-QUANTUM-WISDOM-R001`): every quantum run
  persists as a graph record with program hash, backend, shots and
  counts, planner audit and exactness.
- **FR-002** (rows `MEDULLA-QUANTUM-WISDOM-R002`,
  `MEDULLA-QUANTUM-WISDOM-R003`): a proposal becomes knowledge only
  after a named verifier passes, with verdict and provenance recorded;
  Lean certificates verify through the proof-checking surface.
- **FR-003** (rows `MEDULLA-QUANTUM-WISDOM-R004`,
  `MEDULLA-QUANTUM-WISDOM-R005`, `MEDULLA-QUANTUM-WISDOM-R006`):
  hardware backends register behind secret-store credentials, the planner
  routes above the simulation ceiling by rule, and every hardware run
  carries cost and queue budgets.
- **FR-004** (rows `MEDULLA-QUANTUM-WISDOM-R007`,
  `MEDULLA-QUANTUM-WISDOM-R008`): the chemistry workload records its
  estimate with the reference comparison, and combinatorial workloads
  record the classical baseline beside the quantum proposal.
- **FR-005** (row `MEDULLA-QUANTUM-WISDOM-R009`): the exact analytic
  expectation path is the only route to `exact: true` and to a hard
  constraint, with its certificate recorded.

## Success Criteria

- **SC-001** (rows `MEDULLA-QUANTUM-WISDOM-R001` ..
  `MEDULLA-QUANTUM-WISDOM-R009`): the bound tests of
  [test-spec.md](test-spec.md) pass for every row, and each row's named
  benchmark key carries a recorded baseline before its implementation
  lane lands.
- **SC-002** (rows `MEDULLA-QUANTUM-WISDOM-R002`,
  `MEDULLA-QUANTUM-WISDOM-R008`): no proposal reaches knowledge without
  a recorded verdict, and no quantum result reaches admission over a
  recorded better baseline — both provable from the graph records alone.

## Assumptions

- The quantum feature surface is default-off; this family specifies what
  happens when it is on, and adds no feature that is on by default.
- The existing simulators (statevector up to the ceiling, stabilizer for
  Clifford circuits) are the classical reference; the family adds no
  simulator.
- The engine adds no verifier of its own beyond SHACL (the write guard),
  OWL consistency (the reasoner) and Lean certificates (the
  proof-checking surface).
- Sampling is never an oracle: a sampled result is a proposal by
  construction, and the honest limits live in research.md.

## Why a new spec

Searched the existing specs: the quantum crates are code-only today (no
spec family owns them); the public-engine-contract family owns the wire
shape of served methods but not the wisdom layer over them; no spec owns
propose-then-verify admission, quantum run provenance, hardware backend
registration, the chemistry workload, the combinatorial baseline
comparison, or the exact-expectation certificate. No existing spec owns
this capability; this spec is the owner.

## Scope and interfaces

Owned: the verify dispatch and verdict records, the run provenance
records, backend registration and the planner routing rules, the cost
and queue budget gates, the chemistry and combinatorial workload
records, and the exactness certificate path. Cited, not re-specified:
the served quantum method (`Method::Quantum`), the epistemic edge spine,
the write guard, the proof-checking surface (CONN-LEAN-MCP-R001) and the
source-adapter lifecycle (SCION-SOURCE-INGEST-R001). Non-goals: new
simulators, new verifiers, new hardware adapters, the quantum
control-loop hardware itself, and the molecule-source connector repo the
direction names but which does not exist yet (research.md, Gap sweep).

## Traceability

| Label | Rows | Design section | Test file |
|---|---|---|---|
| FR-001 | `MEDULLA-QUANTUM-WISDOM-R001` | plan.md Phase 1: Design | `tests/test_quantum_provenance.py` |
| FR-002 | `MEDULLA-QUANTUM-WISDOM-R002`, `MEDULLA-QUANTUM-WISDOM-R003` | plan.md Phase 1: Design | `tests/test_quantum_verify.py`, `tests/test_quantum_lean.py` |
| FR-003 | `MEDULLA-QUANTUM-WISDOM-R004`, `MEDULLA-QUANTUM-WISDOM-R005`, `MEDULLA-QUANTUM-WISDOM-R006` | plan.md Phase 1: Design | `tests/test_quantum_backends.py`, `tests/test_quantum_planner.py`, `tests/test_quantum_budgets.py` |
| FR-004 | `MEDULLA-QUANTUM-WISDOM-R007`, `MEDULLA-QUANTUM-WISDOM-R008` | plan.md Phase 1: Design | `tests/test_quantum_chemistry.py`, `tests/test_quantum_workloads.py` |
| FR-005 | `MEDULLA-QUANTUM-WISDOM-R009` | plan.md Phase 1: Design | `tests/test_quantum_exact.py` |
