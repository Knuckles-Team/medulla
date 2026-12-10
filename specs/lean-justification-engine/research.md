# MEDULLA-LEAN-JUSTIFICATION research

## Decisions

- D-1: Proof checking becomes a worker job. The engine enqueues the check, a registered checker worker pulls it, and the engine never calls out through the arbora door. A receipt is accepted only from an admitted checker-worker principal, binds the statement digest to the checked declaration, and is checked against the engine's own pinned toolchain record. The rows for this design are filed separately in this spec.
- D-2: Sorry travels as a failing receipt. A sorry-bearing proof records as a receipt with standing unproven, never as a digest mismatch.
- D-3: The checker vocabulary is pinned to `lean4`, and the connector is the sole axiom source.

## Grounding

- Entry point: `crates/medulla-h-sparql/src/rdf/justification.rs:46` (`handle_justify_claim`).
- Caller: `crates/medulla-prover/src/dispatch.rs:154` (`dispatch`).
- Caller: `crates/medulla-prover/src/proof_payload.rs:183` (`verify_proof_payloads`) on the pack import path.
- Data store: `crates/medulla-epistemic/src/evidence.rs:132` (`verdict_evidence_class`) over `ResearchVerdict` at `:90`.
- Config: `crates/medulla-work-types/src/scheduler_config.rs:887` (`reasoning.prover_max_steps`).
- Existing rows: `MEDULLA-FEDERATED-QUERY-R006`, `MEDULLA-FEDERATED-QUERY-R068`, `MEDULLA-DECISION-ENGINE-R652.3`, `MEDULLA-DECISION-ENGINE-R652.10`, `MEDULLA-DECISION-ENGINE-R652.11`, `MEDULLA-DECISION-ENGINE-R034`.
- Cross-repo row: `CONN-LEAN-MCP-R001` (the check tool and the receipt fields).

## Assumptions

- A-1: The connector returns the receipt fields the engine records. Status: resolved-by-fact `crates/medulla-prover/src/dispatch.rs:154`. Decision: the receipt rides the result unchanged.
- A-2: The engine must not depend on the arbora door. Status: decided D-1. Decision: proof checking is a worker job.

## Gap sweep

- crud: MEDULLA-LEAN-JUSTIFICATION-R007
- consumers: MEDULLA-LEAN-JUSTIFICATION-R003
- config: MEDULLA-LEAN-JUSTIFICATION-R004
- docs: n/a: the spec, plan and quickstart document the change
- observability: MEDULLA-LEAN-JUSTIFICATION-R007
- security-privacy: MEDULLA-LEAN-JUSTIFICATION-R007
- performance: MEDULLA-LEAN-JUSTIFICATION-R004
- deploy: MEDULLA-LEAN-JUSTIFICATION-R001
- non-goals: n/a: the engine never runs the toolchain and files no served justification operation

## Contradictions

- same-repo: C-2 below
- cross-repo-index: none found with `pipelines-hook spec-id-index`
- constitution: C-1 below
- ecosystem-boundaries: C-1 below
- C-1: `MEDULLA-LEAN-JUSTIFICATION-R001` has the engine call the connector through the arbora door, but arbora depends on medulla and never the reverse. Resolution: decided D-1.
- C-2: three predicates decide whether a receipt proves a claim, and they disagree on axioms. Resolution: decided D-1. The worker-job rows keep one predicate and delete the others.

## Alternatives

- The engine runs the toolchain itself. Rejected: the engine never spawns a toolchain.
- The engine calls the connector through the arbora door. Rejected: it inverts the dependency direction (D-1).
- A second receipt type for the query wire. Rejected: one receipt type has one anchor.

## Review

- Author: the spec hygiene authoring agent
- Reviewer: pending
