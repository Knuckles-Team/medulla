# MEDULLA-QUANTUM-WISDOM — Quickstart

Governing spec: [spec.md](spec.md). This lane files the spec; the commands
below are the proofs the implementation lanes run.

## Scenario: propose, verify, then know

1. Submit one quantum job and assert its run record (program hash,
   backend, shots and counts, planner audit, exactness) committed beside
   the job: `pytest tests/test_quantum_provenance.py -v`.
2. Offer one proposal whose SHACL verification passes and one whose
   verification is undecided: `pytest tests/test_quantum_verify.py -v`
   — the first is admitted with its verdict, the second stays a proposal.
3. Send one Lean certificate with a clean receipt, one with `sorry` and
   one with an unknown axiom: `pytest tests/test_quantum_lean.py -v`.

## Scenario: hardware stays inside its budgets

4. Register one backend with a credential and one without:
   `pytest tests/test_quantum_backends.py -v`.
5. Route a Clifford program above the statevector ceiling and a
   non-Clifford program with no backend: `pytest
   tests/test_quantum_planner.py -v`.
6. Submit one run over the cost budget and one over the queue budget:
   `pytest tests/test_quantum_budgets.py -v`.

## Scenario: workloads and exactness

7. Estimate one molecule with a reference and one without:
   `pytest tests/test_quantum_chemistry.py -v`.
8. Run one max-cut workload and read the comparison record:
   `pytest tests/test_quantum_workloads.py -v` — the quantum proposal
   and the classical baseline are both there.
9. Try to mark a sampled result exact: `pytest
   tests/test_quantum_exact.py -v` — it refuses; only the certified
   analytic path carries `exact: true`.

## Full family run

`pytest tests/test_quantum_provenance.py tests/test_quantum_verify.py tests/test_quantum_lean.py tests/test_quantum_backends.py tests/test_quantum_planner.py tests/test_quantum_budgets.py tests/test_quantum_chemistry.py tests/test_quantum_workloads.py tests/test_quantum_exact.py -v`
