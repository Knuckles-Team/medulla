# MEDULLA-QUANTUM-WISDOM tasks

Governing spec: [spec.md](spec.md). Design: [plan.md](plan.md). Rows: [requirements.md](requirements.md).

Producer first: provenance (R001) lands before the verify gate (R002);
the gate lands before the certificate seam (R003) and the workloads
(R007, R008); registration (R004) lands before routing (R005) and
budgets (R006); the exact path (R009) lands last.

- [ ] T001 [US1] MEDULLA-QUANTUM-WISDOM-R001 Land the run provenance writer: every submitted, claimed and completed quantum run commits a graph record with program hash, backend, shots and counts, planner audit and exactness, and an incomplete record commits nothing.
- [ ] T002 [US1] MEDULLA-QUANTUM-WISDOM-R002 Land the verify dispatch: a proposal is admitted only after a named verifier passes, with verdict, verifier id and provenance recorded; rejection, indecision and timeout all leave the result a proposal.
- [ ] T003 [US1] MEDULLA-QUANTUM-WISDOM-R003 Land the Lean certificate seam: the certificate goes to the proof-checking surface, its receipt is recorded with the verdict, and `sorry` or an unknown axiom refuses admission.
- [ ] T004 [US2] MEDULLA-QUANTUM-WISDOM-R004 Land the hardware backend registration: the probe registers each provider whose complete credential environment set is present, a provider with no credentials stays unregistered, and a partial set refuses naming the missing variables (never values), bound to the Rust unit tests over `StaticCredentials`.
- [ ] T005 [US2] MEDULLA-QUANTUM-WISDOM-R005 Land the planner routing rules: above the statevector ceiling a Clifford program routes to the stabilizer, a non-Clifford program routes to registered hardware within budget, and neither route available refuses with the decision recorded in the audit.
- [ ] T006 [US2] MEDULLA-QUANTUM-WISDOM-R006 Land the cost and queue budget gates: a hardware run states both budgets before submission, an over-budget submission refuses before the backend sees it, and the spend is recorded with the run.
- [ ] T007 [US2] MEDULLA-QUANTUM-WISDOM-R007 Land the chemistry workload: a molecule descriptor from the certified source path yields a ground-state estimate recorded as a proposal with its reference comparison, and a missing reference or an over-ceiling molecule refuses.
- [ ] T008 [US3] MEDULLA-QUANTUM-WISDOM-R008 Land the combinatorial baseline comparison: the quantum proposal and the classical baseline are both recorded with costs and qualities, admission needs the verify gate plus a recorded quality advantage, and the candidate subgraph is never mutated.
- [ ] T009 [US3] MEDULLA-QUANTUM-WISDOM-R009 Land the exact analytic expectation path: `exact: true` comes only from the certified analytic path with its certificate and proof obligations recorded, and only a certified result creates a hard constraint — lifting the h-compute reservation when the row lands.
- [ ] T010 [US1] MEDULLA-QUANTUM-WISDOM-R010 Land the release carry: add `quantum-sim`, `quantum-jobs`, `quantum-agent-api` and `quantum-hardware` to the root `full` feature, correct the stale exclusion comments, and bind the packaging tests that read `Cargo.toml` and the release build script.
- [ ] T011 [US1] MEDULLA-QUANTUM-WISDOM-R011 Land the backend-listing read: the fieldless `list_backends` op on the existing `QuantumOp` enum, its result types and result-contract arm, the handler listing arm over the cached registration, the Python model mirror, the corrected `QuantumClient` facades, and the served-handler plus facade-shape tests.
