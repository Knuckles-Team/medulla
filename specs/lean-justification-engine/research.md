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

## Eval oracles (R008 to R011)

The owner direction of 2026-12-13 extends this family with eval rows where a formal model is the
deterministic grader: (a) a verified state machine grades recorded trajectories, so a run fails with
an illegal transition even when the final answer is right; (b) the model's preconditions become the
expected-refusal oracle for fuzzed and adversarial tool calls; (c) machine-checkable tasks form the
ground-truth slice that measures each model-as-judge's agreement and bias; (d) agents producing Lean
statements and proofs are graded by the kernel — pass@k over samples, no sorry, standard axioms
only, statement faithfulness against a reference. The three public guides below drove the eval
design (datasets from production traces, checks on final response AND intermediate actions, judges
validated against human labels, the same cases before and after a change); the addendum routes the
proofs and models to this family and the replay harness to the meristem repository.

Sources:
- https://developers.openai.com/api/docs/guides/evaluation-best-practices
- https://developers.openai.com/api/docs/guides/agent-evals
- https://developers.openai.com/blog/eval-skills

## Grounding

- Entry point: the served justification dispatch beside `handle_justify_claim` in `crates/medulla-h-sparql/src/rdf/justification.rs` for R008 to R011.
- Existing code: `crates/medulla-prover/src/port.rs` (the one backend port, R001), `crates/medulla-prover/src/dispatch.rs` (R002), the receipt seam of R007 and `crates/medulla-types/src/proof.rs` (the anchored `ProofReceipt`).
- Existing rows: R001 (the backend and the door discipline), R003 (the receipt rides the result), R004 (the budget family), R005 (payload import), R006 (the verdict mapping), R007 (the receipt-to-Proof seam), MEDULLA-ORCH-VOCAB-R009/R013 (the trace vocabulary), MEDULLA-DECISION-ENGINE-R904.2/R904.3 (the sample facts and the disagreement records).
- Cross-repo consumers (named in prose, never depended on here): the meristem in-run harness replays trajectories through R008; the arbora served eval operations expose the facts; the pipelines CI eval gate reads the run receipts.

## Assumptions

- A-1: the process models R008 replays arrive as R005 proof payloads from the connector workspace; the engine holds no generator. Status: open.
- A-2: the anchor slice of R010 reuses the R005 payload corpus plus the R006 contract; no new corpus exists. Status: open.
- A-3: the CI eval gate that consumes the receipts lives in the pipelines repository and owns its own thresholds. Status: open.

## Gap sweep

- crud: R008 to R011 (models ride the R005 import; verdicts and facts ride the R007 receipt and the R904 fact paths)
- consumers: the meristem harness (trajectory replay), the arbora served operations (the review queue), the pipelines CI gate (the release receipts)
- config: R010 names `eval.anchor.min_cases` with default, bounds and unit; the budget stays `reasoning.prover_max_steps` (R004)
- docs: n/a: the seam is the served justification surface and the generated client
- observability: the run receipts name the vector/model digests (R007 rule 2)
- security-privacy: R008/R009 read traces and admission decisions under the caller's scopes; stored facts carry digests, never prompt text
- performance: R004 meters every oracle call through the one StepMeter family
- deploy: n/a: engine code only; the toolchain stays behind the connector (R001, the Lean toolchain boundary)
- non-goals: n/a: the harness runs the agent; the gate sets the thresholds; this family supplies the oracles

## Contradictions

- same-repo: none found for R008 to R011; the oracles reuse the R001 backend, the R004 budget and the R007 receipt rules instead of adding a second prover path.
- cross-repo-index: none found; the meristem and pipelines rows reference these oracles and never re-check a proof themselves.
- constitution: none found; the engine stays native Rust and the toolchain stays outside it (R-I, the Lean toolchain boundary).
- ecosystem-boundaries: none found; proofs and oracles stay in this family, the replay harness is meristem's, the CI gate is pipelines'.

## Alternatives

- A heuristic trajectory grader inside the harness. Rejected: an unproven grader is a second judge; the addendum asks for the verified state machine as the oracle, and the model check already rides the R001 backend.
- Re-running the judge on the anchor slice at read time. Rejected: the agreement and bias facts are stored (R904.3) so calibration is a read and the report is reproducible.
- Grading agent proofs with a model judge. Rejected: the kernel receipt is the deterministic grader (R007 rules 3 to 5); a judge would reintroduce the bias the slice measures.

## Review

- Author: the eval-specs lane
- Reviewer: pending
