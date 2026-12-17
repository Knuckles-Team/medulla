# MEDULLA-LEAN-JUSTIFICATION — Lean-backed machine-checked justification for claims

Owner: Medulla. Cross-repo IDs: cites `MEDULLA-FEDERATED-QUERY`, `MEDULLA-DECISION-ENGINE`, `MEDULLA-TYPED-PACKS` and `CONN-LEAN-MCP` by stable ID; those specs own the cited contracts.
Public provenance: spec-only change; no implementation lands with this spec.

## Delivery mapping

Component: query and reasoning subsystem (epistemic layer + reasoner + served proof surfaces).
Part: eg.query.prove — Proof justification

- Depends-on: `MEDULLA-FEDERATED-QUERY` (R006 proof contract, R068 `WITH PROOF`, R001/R003 derivation-step budget, R608 reasoning-method recipe), `MEDULLA-DECISION-ENGINE` (R034 proposal-only retraction authority, R652.3 single-writer claim state, R652.10/R652.11 receipt validation and standing), `MEDULLA-TYPED-PACKS` (`ConnectorPack.Import`), `CONN-LEAN-MCP` (R001 `lean_check` and the receipt fields).
- Extends: the epistemic layer (`crates/medulla-epistemic`: claims, evidence, truth-maintenance, justification) with one new justification source.
- References: the lean-mcp connector and its Lean workspace (the pinned Lean 4 toolchain the connector runs) as the external proof backend; the engine spawns nothing.
- Code: new adapter crate beside `crates/medulla-reasoner`; reuse of `crates/medulla-types/src/proof.rs`, `crates/medulla-epistemic/src/{claims,evidence,tms}.rs`, `crates/medulla-reasoner/src/owl/budget.rs`.

## Outcome and scope

A claim in the epistemic layer whose content is decidable in a theorem-prover backend can carry **machine-checked justification**: the engine dispatches the claim natively under the existing derivation-budget discipline, executes the check through the arbora door to the lean-mcp connector's `lean_check` tool, receives the connector's proof receipt, lands the receipt through the existing evidence path, and serves the derived `Proof` view through the existing proof contract and surfaces. OWL/RDF gives claims their typed meaning (claim IRIs, evidence classes, premises); the connector gives claims machine-checked evidence. Claims that are not decidable (empirical measurements, testimony, contested readings) keep their evidence class and are never upgraded to `PROVEN`; absence of a proof never downgrades a claim to false.

This contract covers the prover backend port and its one client adapter, the decidability dispatch, the receipt-to-Proof seam, budget and failure discipline, proof payloads in pack import, and the verdict-to-evidence-class mapping. It does not own the query languages (`MEDULLA-FEDERATED-QUERY`), the retraction authority (`MEDULLA-DECISION-ENGINE`), the receipt validation and standing (`MEDULLA-DECISION-ENGINE` R652.10/R652.11), the pack format (`MEDULLA-TYPED-PACKS`), or the connector's tools (`CONN-LEAN-MCP`); it consumes them.

## User Scenarios & Testing

### User Story 1 - A research pack's decidable claims come back proven (Priority: P1)

As a knowledge curator, I import a typed pack whose claims include finite arithmetic facts (residue audits, unit-conversion bounds, integer refutations). The engine justifies them through the connector, every receipt lands through the evidence path, and every served read shows a machine-checked justification bound to its premises and generation, so a consumer can tell a proven claim from a merely asserted one.

**Acceptance Scenarios**:

1. **Given** a pack with decidable claims imported through `ConnectorPack.Import`, **When** the justification pass runs, **Then** each decidable claim's receipt lands through `Claims::RecordEvidence`, the derived `Proof` binds the theorem-statement digest, the record-normative toolchain-version string and the serving generation, and `WITH PROOF` returns it unchanged.
2. **Given** a proven claim and a served standing read, **When** the caller asks what would change the belief, **Then** the answer names the proof's premises and the generation, no unproven claim is reported proven, and `proven` standing holds only when the connector's real axioms are the standard ones (R652.11).
3. **Given** the same pack imported into a second tenant, **When** either tenant reads, **Then** tenant isolation holds and neither sees the other's justification state.

### User Story 2 - Non-decidable claims refuse with a typed reason, never silently (Priority: P1)

As a governance owner, I need the prover path to refuse non-decidable claims with a typed reason so that testimony, empirical measurements, and contested readings are never laundered into machine-checked proofs, and proven claims never silently become unproven.

**Acceptance Scenarios**:

1. **Given** a claim whose content is an empirical measurement or a testimony record, **When** the justification pass dispatches it, **Then** the engine returns `CLAIM_NOT_DECIDABLE` and the claim keeps its prior evidence class unchanged.
2. **Given** a claim the backend cannot check within budget, **When** the budget is exhausted, **Then** the engine refuses `PROVER_BUDGET_EXCEEDED`, never a silent full proof, and serves no partial proof.
3. **Given** a proof whose digest does not verify, **When** import or read runs, **Then** the engine returns `PROOF_DIGEST_MISMATCH` and serves no justification for that claim; a `sorry`-marked proof is not a digest mismatch — it travels as its failing receipt, recorded as-is with standing `unproven` (R007).
4. **Given** the connector refuses a check at tool level (an unknown file, a path outside its workspace, a malformed declaration name), **When** the justification pass runs, **Then** the connector's own typed error passes through to the caller unchanged — never a prover refusal code and never a result.

### User Story 3 - A proof that contradicts a recorded belief proposes, never retracts (Priority: P2)

As a governance owner, I need a machine-checked proof that contradicts a recorded belief to enter as a proposal through the existing retraction authority, so that the truth-maintenance system never auto-retracts on a prover result.

**Acceptance Scenarios**:

1. **Given** a `PROVEN` result contradicting a stored belief, **When** the contradiction is detected, **Then** the epistemic layer records the proof as evidence and the decision engine proposes the retraction; no automatic retraction occurs without the separate authorization step of `MEDULLA-DECISION-ENGINE-R034`.
2. **Given** the arbora door or the lean-mcp connector is unavailable, **When** a justification pass runs, **Then** the engine returns `PROVER_UNAVAILABLE` and serves the prior justification state unchanged.

### Edge Cases

- A pack with zero decidable claims completes with an empty justification set, not an error.
- A theorem statement that parses but whose proof is `sorry`-marked is not a proof: it travels as its receipt (`verdict: fail`, `has_sorry: true`), recorded as-is, standing `unproven` (R007). `PROOF_DIGEST_MISMATCH` stays reserved for actual digest mismatches.
- A receipt whose `checker_id` is outside the pinned vocabulary (e.g. `lean4-kernel`) refuses `PROOF_RECEIPT_INVALID` at the evidence write (R007).
- Two backends are never registered: the port has exactly one adapter, and a second registration refuses `PROVER_BACKEND_ALREADY_REGISTERED`.
- A claim upgraded to `PROVEN` in one generation keeps that status only while its premises and generation verify; a stale generation refuses with `PROOF_GENERATION_STALE` (the R006 refusal), it does not silently drop to unproven.
- The door endpoint or the toolchain pin is absent: every check refuses `PROVER_UNAVAILABLE` without a door call; the engine never proves without a pin.

## Requirements

- **FR-001**: the engine gains one prover-backend port with exactly one adapter — a lean-mcp client adapter: the engine never spawns the Lean toolchain; check execution is the connector's `lean_check` through the arbora door, and a second backend registration is refused. Rows: `MEDULLA-LEAN-JUSTIFICATION-R001`.
- **FR-002**: the justification pass dispatches decidable claims to the backend and refuses non-decidable claims with `CLAIM_NOT_DECIDABLE`, leaving the claim's evidence class unchanged. Rows: `MEDULLA-LEAN-JUSTIFICATION-R002`.
- **FR-003**: the receipt rides every justification result; a passing, `sorry`-free receipt binds the R006 proof shape (premises + generation) served unchanged through `WITH PROOF` and the claim-state standing surfaces; no second proof surface exists. Rows: `MEDULLA-LEAN-JUSTIFICATION-R003`.
- **FR-004**: every backend call is bounded by the existing derivation-budget family (one counter family, no second counter); exhaustion and backend failure fail closed with typed refusals; time bounds stay at their layers. Rows: `MEDULLA-LEAN-JUSTIFICATION-R004`.
- **FR-005**: pack import carries proof payloads as typed individuals with the connector check target and verifies their digests at import; a mismatch refuses the payload, and a non-passing receipt is never laundered into a justification. Rows: `MEDULLA-LEAN-JUSTIFICATION-R005`.
- **FR-006**: the verdict-to-evidence-class mapping is total and additive: `PROVEN` is granted only by a verified proof; testimony, empirical, and contested classes are never upgraded by the prover, and a missing proof never downgrades a claim. Rows: `MEDULLA-LEAN-JUSTIFICATION-R006`.
- **FR-007**: every justification lands as a `ProofReceipt` through `Claims::RecordEvidence` (one receipt type, one anchor, no mirror); the checker vocabulary is pinned; the connector is the sole axiom source; sorry travels as a receipt; `PROOF_DIGEST_MISMATCH` stays reserved for actual digest mismatches; `JustifyClaim` stays engine-internal. Rows: `MEDULLA-LEAN-JUSTIFICATION-R007`.
- **FR-008**: A network check returns typed claims with a level each. The engine records them on the one evidence path. Rows: `MEDULLA-LEAN-JUSTIFICATION-R009`, `MEDULLA-LEAN-JUSTIFICATION-R009.1`, `MEDULLA-LEAN-JUSTIFICATION-R009.2`.

## Success Criteria

- **SC-001**: the three bound tests pass: a decidable pack round-trips to `PROVEN` through the served surfaces; a testimony-only pack returns `CLAIM_NOT_DECIDABLE` with evidence classes unchanged; an exhausted budget returns a typed refusal and no proof. Rows: `MEDULLA-LEAN-JUSTIFICATION-R001`, `MEDULLA-LEAN-JUSTIFICATION-R002`, `MEDULLA-LEAN-JUSTIFICATION-R004`.
- **SC-002**: the no-duplicate-authority check stays green: one prover port, one client adapter, one receipt type, one proof shape (R006), one budget counter family (R001/R003), one retraction authority (R034), and the engine spawns no `lean` or `lake` process. Rows: `MEDULLA-LEAN-JUSTIFICATION-R001`, `MEDULLA-LEAN-JUSTIFICATION-R003`, `MEDULLA-LEAN-JUSTIFICATION-R004`, `MEDULLA-LEAN-JUSTIFICATION-R007`.
- **SC-003**: a digest-mismatched proof is refused at import and at read; no served surface reports it proven. A `sorry` receipt is never refused with `PROOF_DIGEST_MISMATCH`: it records as-is and reads `unproven`. Rows: `MEDULLA-LEAN-JUSTIFICATION-R003`, `MEDULLA-LEAN-JUSTIFICATION-R005`, `MEDULLA-LEAN-JUSTIFICATION-R007`.
- **SC-004**: the served journey consumes the connector-produced receipt end to end — no test-fabricated axioms, no `lean4-kernel` drift, and a failing receipt records with standing `unproven`. Rows: `MEDULLA-LEAN-JUSTIFICATION-R007`.
- **SC-005**: A claim of level checked, tested, assumed or trusted never grants PROVEN standing. Rows: `MEDULLA-LEAN-JUSTIFICATION-R009.2`.
- **SC-006**: A receipt from an accepted older toolchain counts and shows that it did not use the pin. Rows: `MEDULLA-LEAN-JUSTIFICATION-R009.3`.

## Assumptions

- The lean-mcp connector, its Lean workspace and the pinned Lean 4 toolchain are external prerequisites run out-of-band by the connector; the engine spawns nothing and the receipt is the only thing the engine sees (R652.10: a connector runs the checker and sends the receipt).
- The arbora-door endpoint is deployment configuration (`MEDULLA_LEAN_DOOR_URL`); the toolchain pin (`MEDULLA_LEAN_TOOLCHAIN_PIN`) is an operational control, not a stored field.
- Decidability is a property of the claim's formalized content, judged by the backend's admission, not by a heuristic over natural-language text.
- The epistemic layer's evidence classes, the R006 proof contract and the R652 receipt surface are stable at landing time; if any changes, this spec's rows change with it.

## Why a new spec

Searched the existing specs: `federated-query-and-reasoning` owns the reasoners, the proof contract (R006), `WITH PROOF` (R068), and the derivation budget (R001/R003), but its proofs are rule-derived from graph premises; no row there dispatches claim content to an external theorem prover for machine-checked justification. `decision-engine` owns the retraction authority (R034), the epistemic reads and the receipt surface (R652.10/R652.11) but not a justification source. `typed-packs-and-catalog` owns pack import but not proof payloads. `lean-mcp` owns the connector's check tool and receipt fields but not the engine side. The epistemic crate already models claims, evidence, and truth-maintenance; nothing owns "a prover as a justification source." No existing spec owns this capability; this spec is the owner, and it cites rather than re-specifies the contracts it consumes.

## Scope and interfaces

Owned: the prover-backend port and its one client adapter; the decidability dispatch and its typed refusals; the receipt-to-Proof seam; proof binding to the R006 shape; the served-surface reuse (`WITH PROOF`, the claim-state standing surfaces); budget and failure discipline; proof payloads in `ConnectorPack.Import`; the verdict-to-evidence-class mapping. Cited, not re-specified: the proof contract (`MEDULLA-FEDERATED-QUERY-R006`), `WITH PROOF` (`MEDULLA-FEDERATED-QUERY-R068`), the derivation budget (`MEDULLA-FEDERATED-QUERY-R001`, `MEDULLA-FEDERATED-QUERY-R003`), the reasoning-method recipe (`MEDULLA-FEDERATED-QUERY-R608`), retraction authority (`MEDULLA-DECISION-ENGINE-R034`), receipt validation and standing (`MEDULLA-DECISION-ENGINE-R652.10`, `MEDULLA-DECISION-ENGINE-R652.11`), single-writer claim state (`MEDULLA-DECISION-ENGINE-R652.3`), the connector's check tool and receipt (`CONN-LEAN-MCP-R001`), pack import (`MEDULLA-TYPED-PACKS`). Non-goals: new query languages; automatic retraction; a second prover; natural-language claim extraction (a natural-language statement produces a previewed formalization candidate, and only a reviewed, backend-admitted formalization is decided); the engine spawning `lean` or `lake` (the engine runs no Lean process — the connector does); the connector's bare statement-plus-artifact check (a separate `CONN-LEAN-MCP` row); an arbora operation row for `JustifyClaim` (filed only when a served consumer emerges).

## Traceability

| Label | Rows | Design section | Test ID | Evidence |
|---|---|---|---|---|
| FR-001 | `MEDULLA-LEAN-JUSTIFICATION-R001` | plan.md Phase 1: backend port | T-001 | PENDING |
| FR-002 | `MEDULLA-LEAN-JUSTIFICATION-R002` | plan.md Phase 1: dispatch | T-002 | PENDING |
| FR-003 | `MEDULLA-LEAN-JUSTIFICATION-R003` | plan.md Phase 2: proof binding | T-003 | PENDING |
| FR-004 | `MEDULLA-LEAN-JUSTIFICATION-R004` | plan.md Phase 2: budget | T-004 | PENDING |
| FR-005 | `MEDULLA-LEAN-JUSTIFICATION-R005` | plan.md Phase 3: pack import | T-005 | PENDING |
| FR-006 | `MEDULLA-LEAN-JUSTIFICATION-R006` | plan.md Phase 3: verdict mapping | T-006 | PENDING |
| FR-007 | `MEDULLA-LEAN-JUSTIFICATION-R007` | plan.md Phase 2: receipt seam | T-007 | PENDING |
