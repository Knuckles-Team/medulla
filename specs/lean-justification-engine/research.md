# MEDULLA-LEAN-JUSTIFICATION — Research

Governing spec: [spec.md](spec.md). Rows: [requirements.md](requirements.md).

## Grounding

- `Method::JustifyClaim` handler: `crates/medulla-h-sparql/src/rdf/justification.rs:46` (`handle_justify_claim`), routed from `crates/medulla-h-sparql/src/rdf/dispatch.rs:40`; capability row `crates/medulla-capabilities/src/domains/query.rs:78` (`reasoning:run`, non-mutating, `audited: false`).
- Outbound check path being removed: `crates/medulla-prover/src/lean_adapter.rs:123` (900 s door timeout), `:143` (`DoorTransport::new`), `:154` (unauthenticated POST), `:216` (`MEDULLA_LEAN_DOOR_URL` from the environment), `:304` (pin compared with a digest of the receipt's own string), `:313` (theorem digest taken from the request, never compared with the receipt).
- The three disagreeing proof predicates: `crates/medulla-epistemic/src/claims.rs:52` (`receipt_standing`, checks axioms), `crates/medulla-prover/src/port.rs:270` (`bind_proof`, no axioms, no `check()`), `crates/medulla-prover/src/proof_payload.rs:264` (`check()`, no axioms).
- The receipt type: `crates/medulla-types/src/proof.rs:92` (`ProofReceipt`), `:110` (`check`); re-exported by `crates/medulla-decision-statistical-types/src/claims.rs`.
- The job plane reused: `crates/medulla-work-types/src/jobs.rs:24` (`JobOp`, including `WorkerClaim`, `WorkerStage`, `WorkerPublish`, `WorkerFail`), `:278` (`JobKind`); `crates/medulla-jobs/src/store.rs:699` (`submit`) and `submit_batch`; `crates/medulla-h-jobs/src/jobs/worker_requests.rs:102` (`handle_worker_claim`); `crates/medulla-h-jobs/src/jobs/host_capabilities.rs:39` (`declared_for`) and `registered_host_declaration`; `crates/medulla-server-api/src/authority_context.rs:361` (`allows_analytics_worker`); `crates/medulla-decision-types/src/decision/statistical/placement.rs:443` (`HeavyCapability`).
- The audit writer: `crates/medulla-store/src/redb_store/operation_audit.rs:398` (`operation_audit_append`).
- Pack import: `crates/medulla-h-admin-schema/src/admin/connector_pack/import/validation.rs:886` (`verify_proof_payload_imports`), run on one blocking thread under the tenant pack lock (`crates/medulla-h-admin-schema/src/admin/connector_pack/import.rs:89`).
- Rows: MEDULLA-DECISION-ENGINE-R652.10, R652.11, R652.13; MEDULLA-PLACEMENT-R004.1, R004.3; MEDULLA-FEDERATED-QUERY-R006, R068; CONN-LEAN-MCP-R001; ARBORA-OPS-R897.7 (maps the engine's refusal codes).

## Assumptions

- A-1: The checker can digest the declaration's elaborated type in a canonical rendering that a claim's theorem statement reproduces. Status: decided D-1. Decision: the connector owns the rendering in a `CONN-LEAN-MCP` row; the engine compares digests only.
- A-2: The existing worker admission (the `analytics:worker` authority, a live worker-registry record owned by the caller, a host declaration) is sufficient to admit a checker. Status: decided D-1. Decision: reuse it with one new heavy capability, `proof_check`.
- A-3: Receipts recorded before the binding fields exist must stay readable. Status: decided D-2. Decision: the new fields default to empty and such a receipt reads unproven.

## Gap sweep

- crud: MEDULLA-LEAN-JUSTIFICATION-R001 (create a job), MEDULLA-LEAN-JUSTIFICATION-R008 (accept a receipt), MEDULLA-LEAN-JUSTIFICATION-R003 (read the result, record by reference).
- consumers: MEDULLA-LEAN-JUSTIFICATION-R003.
- config: MEDULLA-LEAN-JUSTIFICATION-R001 (the pin), MEDULLA-LEAN-JUSTIFICATION-R004 (the step knob).
- docs: n/a: the engine-internal method has no published operation (R007 rule 7).
- observability: MEDULLA-LEAN-JUSTIFICATION-R010.
- security-privacy: MEDULLA-LEAN-JUSTIFICATION-R008, MEDULLA-LEAN-JUSTIFICATION-R010.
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
- R-1 a proof bound to any statement the caller named. Closed by: MEDULLA-LEAN-JUSTIFICATION-R008.
- R-2 a receipt trusted on transport alone. Closed by: MEDULLA-LEAN-JUSTIFICATION-R008.
- R-3 three disagreeing predicates. Closed by: MEDULLA-LEAN-JUSTIFICATION-R009.
- R-4 a blocking outbound call inside the request path, unaudited. Closed by: MEDULLA-LEAN-JUSTIFICATION-R001.

Decisions: D-1 the owner's decision of 2026-12-09: proof checking is a worker job pulled by an admitted checker worker, and the engine never calls out. D-2 receipts recorded before the binding fields read unproven.
