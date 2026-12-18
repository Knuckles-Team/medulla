# MEDULLA-LEAN-JUSTIFICATION research

## Decisions

- D-1: This spec keeps the door adapter that the code builds. The engine calls the door as an HTTP client at a deployment-configured URL and has no build dependency on arbora. A worker-job design has no rows and no code. In it, the engine enqueues the check and a registered worker pulls it. It is not part of this spec. The owner files it as new rows if wanted.
- D-2: Sorry travels as a failing receipt. A sorry-bearing proof records as a receipt with standing unproven, never as a digest mismatch.
- D-3: The checker vocabulary is pinned to `lean4`, and the connector is the sole axiom source.
- D-4: This pass adds no budget numbers, because no benchmark measures them yet. The meter charges one step per call, and the door call has a fixed 900 second deadline. The next change to these rows adds budgets and names a benchmark.
- D-5: The door call carries no credential (`crates/medulla-prover/src/lean_adapter.rs:155`). The deployment admits it at the configured URL. Adding a credential is a follow-up for the owner.
- D-6: The R006 mapping stays a library function. Its first production caller is the research fact import of `MEDULLA-CQ-RESEARCH-R001.1`.

## Grounding

- Entry point: `crates/medulla-h-sparql/src/rdf/justification.rs:46` (`handle_justify_claim`).
- Caller: `crates/medulla-prover/src/dispatch.rs:154` (`dispatch`).
- Caller: `crates/medulla-prover/src/proof_payload.rs:183` (`verify_proof_payloads`) on the pack import path.
- Data store: `crates/medulla-epistemic/src/evidence.rs:132` (`verdict_evidence_class`) over `ResearchVerdict` at `:90`.
- Config: `crates/medulla-work-types/src/scheduler_config.rs:887` (`reasoning.prover_max_steps`).
- Existing rows: `MEDULLA-FEDERATED-QUERY-R006`, `MEDULLA-FEDERATED-QUERY-R068`, `MEDULLA-DECISION-ENGINE-R652.3`, `MEDULLA-DECISION-ENGINE-R652.10`, `MEDULLA-DECISION-ENGINE-R652.11`, `MEDULLA-DECISION-ENGINE-R034`.
- Cross-repo row: `CONN-LEAN-MCP-R001` (the check tool and the receipt fields).

## Assumptions

- A-1: The connector returns the receipt fields the engine records. Status: resolved-by-fact `crates/medulla-prover/src/lean_adapter.rs:155`. Decision: the receipt rides the result unchanged.
- A-2: The engine depends on the door only at run time, through one configured URL. Status: resolved-by-fact `crates/medulla-prover/src/lean_adapter.rs:216`. Decision: with the URL or the pin absent, every check refuses `PROVER_UNAVAILABLE`.
- A-3: One predicate decides whether a receipt proves a claim. Status: resolved-by-fact `crates/medulla-epistemic/src/claims.rs:39`. Decision: `proof_standing` is the only predicate.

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

- same-repo: C-2, C-4, C-5, C-6, C-7
- cross-repo-index: none found; every cited row ID resolves in the index
- constitution: C-3 below
- ecosystem-boundaries: C-1 below
- C-1: The engine posts to the arbora door, and arbora depends on medulla. Resolution: decided D-1; the dependency is run time only, with no import.
- C-2: The old text said three predicates decide whether a receipt proves a claim. Only `proof_standing` exists in the code. Resolution: resolved `crates/medulla-epistemic/src/claims.rs:39`.
- C-3: Constitution R-III asks each row for budgets and a benchmark, and these rows name none. The R004 knob bounds the meter but not the door wait. Resolution: decided D-4.
- C-4: `MEDULLA-LEAN-JUSTIFICATION-R004` said exhaustion returns a partial proof. The handler returns the refusal only (`crates/medulla-h-sparql/src/rdf/justification.rs:134`). Resolution: resolved; R004 and the related text now say so.
- C-5: R001 and the spec said a second registration is a build-time refusal. `crates/medulla-prover/src/port.rs:327` refuses at run time with `PROVER_BACKEND_ALREADY_REGISTERED`. Resolution: resolved; the text now says so.
- C-6: R006 named a verdict import that calls the mapping. `verdict_evidence_class` has no production caller. Resolution: decided D-6.
- C-7: R002 and R003 omitted `PROVER_UNAVAILABLE` and the matrix named no scope for the served method. Resolution: resolved; the rows list the codes and the matrix names `reasoning:run` (`crates/medulla-capabilities/src/domains/query.rs:78`).

## Alternatives

- The engine runs the toolchain itself. Rejected: the engine never spawns a toolchain.
- The engine calls the connector through the arbora door. Rejected: it inverts the dependency direction (D-1).
- A second receipt type for the query wire. Rejected: one receipt type has one anchor.

## Review

- Author: the spec hygiene authoring agent
- Reviewer: spec-readiness reviewer agent LJE-R
- R-1: D-1 said the engine never calls the door, against R001, the contract and the code. Closed by: decided D-1
- R-2: R004 said exhaustion returns a partial proof, but the handler returns only the refusal. Closed by: MEDULLA-LEAN-JUSTIFICATION-R004
- R-3: A second registration was called a build-time refusal, but it refuses at run time. Closed by: MEDULLA-LEAN-JUSTIFICATION-R001
- R-4: R006 named an import path that does not call the mapping. Closed by: decided D-6
- R-5: R002 and R003 listed too few refusals, and the authz cells named no scope. Closed by: MEDULLA-LEAN-JUSTIFICATION-R002
- R-6: Two matrix cells of R005 named an import lock that the code does not show. Closed by: MEDULLA-LEAN-JUSTIFICATION-R005
- R-7: The door call has no credential, and R001 said authz was n/a. Closed by: decided D-5
