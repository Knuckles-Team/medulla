# MEDULLA-LEAN-JUSTIFICATION — Lean-backed machine-checked justification for claims

Owner: Medulla. Cross-repo IDs: none (cites `MEDULLA-FEDERATED-QUERY`, `MEDULLA-DECISION-ENGINE`, and `MEDULLA-TYPED-PACKS` by stable ID; those specs own the cited contracts).
Public provenance: spec-only change; no implementation lands with this spec.

## Delivery mapping

Component: query and reasoning subsystem (epistemic layer + reasoner + served proof surfaces).

- Depends-on: `MEDULLA-FEDERATED-QUERY` (R006 proof contract, R068 `WITH PROOF`, R001/R003 derivation-step budget, R608 reasoning-method recipe), `MEDULLA-DECISION-ENGINE` (R034 proposal-only retraction authority), `MEDULLA-TYPED-PACKS` (`ConnectorPack.Import`).
- Extends: the epistemic layer (`crates/medulla-epistemic`: claims, evidence, truth-maintenance, justification) with one new justification source.
- References: the Lean 4 prover toolchain (elan, `leanprover/lean4:stable`) as an external proof backend.
- Code: new adapter crate beside `crates/medulla-reasoner`; reuse of `crates/medulla-types/src/proof.rs`, `crates/medulla-epistemic/src/{claims,evidence,tms}.rs`, `crates/medulla-reasoner/src/owl/budget.rs`.

## Outcome and scope

A claim in the epistemic layer whose content is decidable in a theorem-prover backend can carry **machine-checked justification**: the engine dispatches the claim to the prover under the existing derivation-budget discipline, receives a checked proof, binds it to the claim through the existing proof contract, and records a `PROVEN` justification class in the truth-maintenance system. OWL/RDF gives claims their typed meaning (claim IRIs, evidence classes, premises); the prover gives claims machine-checked evidence. Claims that are not decidable (empirical measurements, testimony, contested readings) keep their evidence class and are never upgraded to `PROVEN`; absence of a proof never downgrades a claim to false.

This contract covers the prover backend port and its one adapter, the decidability dispatch, proof binding and served surfaces, budget and failure discipline, proof payloads in pack import, and the verdict-to-evidence-class mapping. It does not own the query languages (`MEDULLA-FEDERATED-QUERY`), the retraction authority (`MEDULLA-DECISION-ENGINE`), or the pack format (`MEDULLA-TYPED-PACKS`); it consumes them.

## User Scenarios & Testing

### User Story 1 - A research pack's decidable claims come back proven (Priority: P1)

As a knowledge curator, I import a typed pack whose claims include finite arithmetic facts (residue audits, unit-conversion bounds, integer refutations). The engine justifies them with the prover backend, and every served read shows a machine-checked justification bound to its premises and generation, so a consumer can tell a proven claim from a merely asserted one.

**Acceptance Scenarios**:

1. **Given** a pack with decidable claims imported through `ConnectorPack.Import`, **When** the justification pass runs, **Then** each decidable claim receives a `PROVEN` justification whose proof binds the theorem statement, the backend toolchain digest, and the serving generation, and `WITH PROOF` returns it unchanged.
2. **Given** a proven claim and a served `EpistemicStatus` read, **When** the caller asks what would change the belief, **Then** the answer names the proof's premises and the generation, and no unproven claim is reported proven.
3. **Given** the same pack imported into a second tenant, **When** either tenant reads, **Then** tenant isolation holds and neither sees the other's justification state.

### User Story 2 - Non-decidable claims refuse with a typed reason, never silently (Priority: P1)

As a governance owner, I need the prover path to refuse non-decidable claims with a typed reason so that testimony, empirical measurements, and contested readings are never laundered into machine-checked proofs, and proven claims never silently become unproven.

**Acceptance Scenarios**:

1. **Given** a claim whose content is an empirical measurement or a testimony record, **When** the justification pass dispatches it, **Then** the engine returns `CLAIM_NOT_DECIDABLE` and the claim keeps its prior evidence class unchanged.
2. **Given** a claim the backend cannot check within budget, **When** the budget is exhausted, **Then** the engine returns `PROVER_BUDGET_EXCEEDED` with a partial proof, never a silent full proof.
3. **Given** a proof whose digest does not verify against the recorded toolchain, **When** import or read runs, **Then** the engine returns `PROOF_DIGEST_MISMATCH` and serves no justification for that claim.

### User Story 3 - A proof that contradicts a recorded belief proposes, never retracts (Priority: P2)

As a governance owner, I need a machine-checked proof that contradicts a recorded belief to enter as a proposal through the existing retraction authority, so that the truth-maintenance system never auto-retracts on a prover result.

**Acceptance Scenarios**:

1. **Given** a `PROVEN` result contradicting a stored belief, **When** the contradiction is detected, **Then** the epistemic layer records the proof as evidence and the decision engine proposes the retraction; no automatic retraction occurs without the separate authorization step of `MEDULLA-DECISION-ENGINE-R034`.
2. **Given** a prover backend that is unavailable or crashing, **When** a justification pass runs, **Then** the engine returns `PROVER_UNAVAILABLE` and serves the prior justification state unchanged.

### Edge Cases

- A pack with zero decidable claims completes with an empty justification set, not an error.
- A theorem statement that parses but whose proof is `sorry`-marked is not a proof; the backend digest check fails closed (`PROOF_DIGEST_MISMATCH`).
- Two backends are never registered: the port has exactly one adapter, and a second registration is a build-time refusal.
- A claim upgraded to `PROVEN` in one generation keeps that status only while its premises and generation verify; a stale generation refuses with `PROOF_GENERATION_STALE` (the R006 refusal), it does not silently drop to unproven.

## Requirements

- **FR-001**: the engine gains one prover-backend port with exactly one adapter (Lean 4 via the elan toolchain), registered once; a second backend registration is refused. Rows: `MEDULLA-LEAN-JUSTIFICATION-R001`.
- **FR-002**: the justification pass dispatches decidable claims to the backend and refuses non-decidable claims with `CLAIM_NOT_DECIDABLE`, leaving the claim's evidence class unchanged. Rows: `MEDULLA-LEAN-JUSTIFICATION-R002`.
- **FR-003**: checked proofs bind to claims through the R006 proof shape (premises + generation) and are served unchanged through `WITH PROOF` and `EpistemicStatus`; no second proof surface exists. Rows: `MEDULLA-LEAN-JUSTIFICATION-R003`.
- **FR-004**: every backend call is bounded by the existing derivation-budget family (one counter family, no second counter); exhaustion and backend failure fail closed with typed refusals and partial proofs. Rows: `MEDULLA-LEAN-JUSTIFICATION-R004`.
- **FR-005**: pack import carries proof payloads as typed individuals and verifies their digests at import; a mismatch refuses the payload. Rows: `MEDULLA-LEAN-JUSTIFICATION-R005`.
- **FR-006**: the verdict-to-evidence-class mapping is total and additive: `PROVEN` is granted only by a verified proof; testimony, empirical, and contested classes are never upgraded by the prover, and a missing proof never downgrades a claim. Rows: `MEDULLA-LEAN-JUSTIFICATION-R006`.

## Success Criteria

- **SC-001**: the three bound tests pass: a decidable pack round-trips to `PROVEN` through the served surfaces; a testimony-only pack returns `CLAIM_NOT_DECIDABLE` with evidence classes unchanged; an exhausted budget returns a typed refusal with a partial proof. Rows: `MEDULLA-LEAN-JUSTIFICATION-R001`, `MEDULLA-LEAN-JUSTIFICATION-R002`, `MEDULLA-LEAN-JUSTIFICATION-R004`.
- **SC-002**: the no-duplicate-authority check stays green: one prover port, one adapter, one proof shape (R006), one budget counter family (R001/R003), one retraction authority (R034). Rows: `MEDULLA-LEAN-JUSTIFICATION-R001`, `MEDULLA-LEAN-JUSTIFICATION-R003`, `MEDULLA-LEAN-JUSTIFICATION-R004`.
- **SC-003**: a sorry-marked or digest-mismatched proof is refused at import and at read; no served surface reports it proven. Rows: `MEDULLA-LEAN-JUSTIFICATION-R003`, `MEDULLA-LEAN-JUSTIFICATION-R005`.

## Assumptions

- The Lean 4 toolchain is an external prerequisite installed out-of-band (elan + `leanprover/lean4:stable`); the engine pins the toolchain digest and fails closed when it is absent.
- Decidability is a property of the claim's formalized content, judged by the backend's admission, not by a heuristic over natural-language text.
- The epistemic layer's evidence classes and the R006 proof contract are stable at landing time; if either changes, this spec's rows change with it.

## Why a new spec

Searched the existing specs: `federated-query-and-reasoning` owns the reasoners, the proof contract (R006), `WITH PROOF` (R068), and the derivation budget (R001/R003), but its proofs are rule-derived from graph premises; no row there dispatches claim content to an external theorem prover for machine-checked justification. `decision-engine` owns the retraction authority (R034) and the epistemic reads but not a justification source. `typed-packs-and-catalog` owns pack import but not proof payloads. The epistemic crate already models claims, evidence, and truth-maintenance; nothing owns "a prover as a justification source." No existing spec owns this capability; this spec is the owner, and it cites rather than re-specifies the contracts it consumes.

## Scope and interfaces

Owned: the prover-backend port and its one adapter; the decidability dispatch and its typed refusals; proof binding to the R006 shape; the served-surface reuse (`WITH PROOF`, `EpistemicStatus`); budget and failure discipline; proof payloads in `ConnectorPack.Import`; the verdict-to-evidence-class mapping. Cited, not re-specified: the proof contract (`MEDULLA-FEDERATED-QUERY-R006`), `WITH PROOF` (`MEDULLA-FEDERATED-QUERY-R068`), the derivation budget (`MEDULLA-FEDERATED-QUERY-R001`, `MEDULLA-FEDERATED-QUERY-R003`), the reasoning-method recipe (`MEDULLA-FEDERATED-QUERY-R608`), retraction authority (`MEDULLA-DECISION-ENGINE-R034`), pack import (`MEDULLA-TYPED-PACKS`). Non-goals: new query languages; automatic retraction; a second prover; natural-language claim extraction (a natural-language statement produces a previewed formalization candidate, and only a reviewed, backend-admitted formalization is decided).

## Traceability

| Label | Rows | Design section | Test ID | Evidence |
|---|---|---|---|---|
| FR-001 | `MEDULLA-LEAN-JUSTIFICATION-R001` | plan.md Phase 1: backend port | T-001 | PENDING |
| FR-002 | `MEDULLA-LEAN-JUSTIFICATION-R002` | plan.md Phase 1: dispatch | T-002 | PENDING |
| FR-003 | `MEDULLA-LEAN-JUSTIFICATION-R003` | plan.md Phase 2: proof binding | T-003 | PENDING |
| FR-004 | `MEDULLA-LEAN-JUSTIFICATION-R004` | plan.md Phase 2: budget | T-004 | PENDING |
| FR-005 | `MEDULLA-LEAN-JUSTIFICATION-R005` | plan.md Phase 3: pack import | T-005 | PENDING |
| FR-006 | `MEDULLA-LEAN-JUSTIFICATION-R006` | plan.md Phase 3: verdict mapping | T-006 | PENDING |
