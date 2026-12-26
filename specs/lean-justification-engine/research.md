# MEDULLA-LEAN-JUSTIFICATION research

## Decisions

- D-1: This spec keeps the door adapter that the code builds. The engine calls the door as an HTTP client at a deployment-configured URL and has no build dependency on arbora. A worker-job design has no rows and no code. In it, the engine enqueues the check and a registered worker pulls it. It is not part of this spec. The owner files it as new rows if wanted.
- D-2: Sorry travels as a failing receipt. A sorry-bearing proof records as a receipt with standing unproven, never as a digest mismatch.
- D-3: The checker vocabulary is pinned to `lean4`, and the connector is the sole axiom source.
- D-4: This pass adds no budget numbers, because no benchmark measures them yet. The meter charges one step per call, and the door call has a fixed 900 second deadline. The next change to these rows adds budgets and names a benchmark.
- D-5: The door call carries no credential (`crates/medulla-prover/src/lean_adapter.rs:155`). The deployment admits it at the configured URL. Adding a credential is a follow-up for the owner.
- D-6: The R006 mapping stays a library function. Its first production caller is the research fact import of `MEDULLA-CQ-RESEARCH-R001.1`.

## Grounding

- Entry point: `crates/medulla-handler-sparql/src/rdf/justification.rs:46` (`handle_justify_claim`).
- Caller: `crates/medulla-prover/src/dispatch.rs:154` (`dispatch`).
- Caller: `crates/medulla-prover/src/proof_payload.rs:183` (`verify_proof_payloads`) on the pack import path.
- Data store: `crates/medulla-epistemic/src/evidence.rs:132` (`verdict_evidence_class`) over `ResearchVerdict` at `:90`.
- Config: `crates/medulla-work-types/src/scheduler_config.rs:887` (`reasoning.prover_max_steps`).
- Existing rows: `MEDULLA-FEDERATED-QUERY-R006`, `MEDULLA-FEDERATED-QUERY-R068`, `MEDULLA-DECISION-ENGINE-R652.3`, `MEDULLA-DECISION-ENGINE-R652.10`, `MEDULLA-DECISION-ENGINE-R652.11`, `MEDULLA-DECISION-ENGINE-R034`.
- Cross-repo row: `CONN-LEAN-MCP-R001` (the check tool and the receipt fields).
- Adapter: `crates/medulla-prover/src/lean_adapter.rs:155`. The network adapter reuses its transport (R009.1).
- Types: `crates/medulla-types/src/proof.rs:92` (`ProofReceipt`).
- Cross-repo row: CONN-LEAN-MCP-R033 (the network check tool).

## Assumptions

- A-1: The connector returns the receipt fields the engine records. Status: resolved-by-fact `crates/medulla-prover/src/lean_adapter.rs:155`. Decision: the receipt rides the result unchanged.
- A-2: The engine depends on the door only at run time, through one configured URL. Status: resolved-by-fact `crates/medulla-prover/src/lean_adapter.rs:216`. Decision: with the URL or the pin absent, every check refuses `PROVER_UNAVAILABLE`.
- A-3: One predicate decides whether a receipt proves a claim. Status: resolved-by-fact `crates/medulla-epistemic/src/claims.rs:39`. Decision: `proof_standing` is the only predicate.
- A-9: The connector states the level of each claim. Status: decided D-9. Decision: the engine validates the level against the receipt and refuses a proved claim with no passing receipt.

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
- crud: MEDULLA-LEAN-JUSTIFICATION-R011.2
- consumers: MEDULLA-LEAN-JUSTIFICATION-R011.2
- config: n/a: no knob beyond R004
- docs: n/a: the spec documents the change
- observability: n/a: no new trace event beyond the rows
- security-privacy: MEDULLA-LEAN-JUSTIFICATION-R011.2
- performance: MEDULLA-LEAN-JUSTIFICATION-R011.2
- deploy: n/a: no deployment change
- non-goals: n/a: other owners file their parts

## Contradictions

- same-repo: C-2, C-4, C-5, C-6, C-7
- cross-repo-index: none found; every cited row ID resolves in the index
- constitution: C-3 below
- ecosystem-boundaries: C-1 below
- C-1: The engine posts to the arbora door, and arbora depends on medulla. Resolution: decided D-1; the dependency is run time only, with no import.
- C-2: The old text said three predicates decide whether a receipt proves a claim. Only `proof_standing` exists in the code. Resolution: resolved `crates/medulla-epistemic/src/claims.rs:39`.
- C-3: Constitution R-III asks each row for budgets and a benchmark, and these rows name none. The R004 knob bounds the meter but not the door wait. Resolution: decided D-4.
- C-4: `MEDULLA-LEAN-JUSTIFICATION-R004` said exhaustion returns a partial proof. The handler returns the refusal only (`crates/medulla-handler-sparql/src/rdf/justification.rs:134`). Resolution: resolved; R004 and the related text now say so.
- C-5: R001 and the spec said a second registration is a build-time refusal. `crates/medulla-prover/src/port.rs:327` refuses at run time with `PROVER_BACKEND_ALREADY_REGISTERED`. Resolution: resolved; the text now says so.
- C-6: R006 named a verdict import that calls the mapping. `verdict_evidence_class` has no production caller. Resolution: decided D-6.
- C-7: R002 and R003 omitted `PROVER_UNAVAILABLE` and the matrix named no scope for the served method. Resolution: resolved; the rows list the codes and the matrix names `reasoning:run` (`crates/medulla-capabilities/src/domains/query.rs:78`).
- same-repo: none found
- cross-repo-index: none found
- constitution: none found
- ecosystem-boundaries: none found. The connector proves and the engine records
- C-9: R001 says one adapter, and R009 adds a second tool call. Resolution: decided D-9. One adapter, one transport, two tool calls.

## Alternatives

- The engine runs the toolchain itself. Rejected: the engine never spawns a toolchain.
- The engine calls the connector through the arbora door. Rejected: it inverts the dependency direction (D-1).
- A second receipt type for the query wire. Rejected: one receipt type has one anchor.
- A second backend adapter for network checks. Rejected: R001 requires one adapter.
- Store a claim level inside `ProofReceipt`. Rejected: the receipt has seven pinned fields.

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
# MEDULLA-LEAN-JUSTIFICATION — Research

Governing spec: [spec.md](spec.md). Rows: [requirements.md](requirements.md).

## Grounding

- `Method::JustifyClaim` handler: `crates/medulla-handler-sparql/src/rdf/justification.rs:46` (`handle_justify_claim`), routed from `crates/medulla-handler-sparql/src/rdf/dispatch.rs:40`; capability row `crates/medulla-capabilities/src/domains/query.rs:78` (`reasoning:run`, non-mutating, `audited: false`).
- Outbound check path being removed: `crates/medulla-prover/src/lean_adapter.rs:123` (900 s door timeout), `:143` (`DoorTransport::new`), `:154` (unauthenticated POST), `:216` (`MEDULLA_LEAN_DOOR_URL` from the environment), `:304` (pin compared with a digest of the receipt's own string), `:313` (theorem digest taken from the request, never compared with the receipt).
- The three disagreeing proof predicates: `crates/medulla-epistemic/src/claims.rs:52` (`receipt_standing`, checks axioms), `crates/medulla-prover/src/port.rs:270` (`bind_proof`, no axioms, no `check()`), `crates/medulla-prover/src/proof_payload.rs:264` (`check()`, no axioms).
- The receipt type: `crates/medulla-types/src/proof.rs:92` (`ProofReceipt`), `:110` (`check`); re-exported by `crates/medulla-decision-memory-types/src/claims.rs`.
- The job plane reused: `crates/medulla-work-types/src/jobs.rs:24` (`JobOp`, including `WorkerClaim`, `WorkerStage`, `WorkerPublish`, `WorkerFail`), `:278` (`JobKind`); `crates/medulla-jobs/src/store.rs:699` (`submit`) and `submit_batch`; `crates/medulla-handler-jobs/src/jobs/worker_requests.rs:102` (`handle_worker_claim`); `crates/medulla-handler-jobs/src/jobs/host_capabilities.rs:39` (`declared_for`) and `registered_host_declaration`; `crates/medulla-server-api/src/authority_context.rs:361` (`allows_analytics_worker`); `crates/medulla-decision-types/src/decision/statistical/placement.rs:443` (`HeavyCapability`).
- The audit writer: `crates/medulla-store/src/redb_store/operation_audit.rs:398` (`operation_audit_append`).
- Pack import: `crates/medulla-handler-admin-pack-validation/src/admin/connector_pack/import/validation.rs:886` (`verify_proof_payload_imports`), run on one blocking thread under the tenant pack lock (`crates/medulla-handler-admin-schema/src/admin/connector_pack/import.rs:89`).
- Rows: MEDULLA-DECISION-ENGINE-R652.10, R652.11, R652.13; MEDULLA-PLACEMENT-R004.1, R004.3; MEDULLA-FEDERATED-QUERY-R006, R068; CONN-LEAN-MCP-R001; ARBORA-OPS-R897.7 (maps the engine's refusal codes).

## Assumptions

- A-1: The checker can digest the declaration's elaborated type in a canonical rendering that a claim's theorem statement reproduces. Status: decided D-1. Decision: the connector owns the rendering in a `CONN-LEAN-MCP` row; the engine compares digests only.
- A-2: The existing worker admission (the `analytics:worker` authority, a live worker-registry record owned by the caller, a host declaration) is sufficient to admit a checker. Status: decided D-1. Decision: reuse it with one new heavy capability, `proof_check`.
- A-3: Receipts recorded before the binding fields exist must stay readable. Status: decided D-2. Decision: the new fields default to empty and such a receipt reads unproven.

## Gap sweep

- crud: MEDULLA-LEAN-JUSTIFICATION-R001 (create a job), MEDULLA-LEAN-JUSTIFICATION-R012 (accept a receipt), MEDULLA-LEAN-JUSTIFICATION-R003 (read the result, record by reference).
- consumers: MEDULLA-LEAN-JUSTIFICATION-R003.
- config: MEDULLA-LEAN-JUSTIFICATION-R001 (the pin), MEDULLA-LEAN-JUSTIFICATION-R004 (the step knob).
- docs: n/a: the engine-internal method has no published operation (R007 rule 7).
- observability: MEDULLA-LEAN-JUSTIFICATION-R010.
- security-privacy: MEDULLA-LEAN-JUSTIFICATION-R012, MEDULLA-LEAN-JUSTIFICATION-R010.
- performance: MEDULLA-LEAN-JUSTIFICATION-R001 (no engine thread waits on a checker).
- deploy: MEDULLA-LEAN-JUSTIFICATION-R001 (the pin and a host declaring `proof_check`).
- non-goals: n/a: listed in spec.md Scope and interfaces.

## Contradictions

- same-repo: C-1 the earlier R003 let a consumer land a caller-supplied receipt through `RecordEvidence`, which contradicts receipt admission. Resolution: resolved MEDULLA-DECISION-ENGINE-R652.10 (landing by `proof_job` only).
- cross-repo-index: C-2 CONN-LEAN-MCP-R001 describes a tool call answered in-line; the engine now pulls through a worker. Resolution: decided D-1.
- constitution: none.
- ecosystem-boundaries: C-3 the engine called the fleet through the arbora door, but arbora depends on medulla. Resolution: decided D-1.

## Alternatives

- Keep the outbound door call and add a credential and an https requirement. Rejected: the engine would still call out through a service that depends on it, and a request would still hold an engine thread for the check.
- A second queue for proof checks. Rejected: the analytics job plane already leases, fences, retries and publishes remote work.
- A second receipt type for the worker submission. Rejected: one receipt type, one anchor (R007 rule 2).
- Keep three predicates and align their bodies. Rejected: they drifted once; one method cannot drift.

## Review

Author: lean-verify lane.
Reviewer: orchestrator (decision D5, 2026-12-09).
- R-1 a proof bound to any statement the caller named. Closed by: MEDULLA-LEAN-JUSTIFICATION-R012.
- R-2 a receipt trusted on transport alone. Closed by: MEDULLA-LEAN-JUSTIFICATION-R012.
- R-3 three disagreeing predicates. Closed by: MEDULLA-LEAN-JUSTIFICATION-R009.
- R-4 a blocking outbound call inside the request path, unaudited. Closed by: MEDULLA-LEAN-JUSTIFICATION-R001.

Decisions: D-1 the owner's decision of 2026-12-09: proof checking is a worker job pulled by an admitted checker worker, and the engine never calls out. D-2 receipts recorded before the binding fields read unproven.
- R-9: A weaker claim can read as proved. Closed by: MEDULLA-LEAN-JUSTIFICATION-R011.2

## Decision: network claims (R009)

- D-9: The claim level is data of a new evidence kind. The one standing predicate ignores every level except a passing receipt with standard axioms.
