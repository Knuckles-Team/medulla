# MEDULLA-FORMAL-VERIFICATION — Formal verification of engine models

Owner: medulla. Cross-repo IDs: cites `MEDULLA-LEAN-JUSTIFICATION` and `MEDULLA-DURABLE-KERNEL` by stable ID; those specs own the cited contracts.
Public provenance: spec-only change; no implementation lands with this spec.

## Delivery mapping

Component: Formal verification
Part: eg.formal — Formal verification

## User Scenarios & Testing

### User Story 1 - A change never lands with an unverified model (Priority: P1)

As an engine maintainer, I need every proof re-checked when a change touches the model or code it covers, and every proof bound to a content hash, so that a "verified" claim always describes the code that ships and a stale proof is never reported verified.

**Acceptance Scenarios**:

1. **Given** a change whose touched models are declared, **When** the pull-request gate runs, **Then** exactly those models are re-checked under the pinned toolchain, a failed touched proof fails the run with `FORMAL_CHECK_FAILED`, and a change touching no proof records the empty touch set and makes no check call.
2. **Given** a proof recorded against content hash H, **When** the covered content changes, **Then** the proof reads stale and no surface reports it verified until a clean re-check of the current content passes.
3. **Given** a recorded trace of a modelled subsystem, **When** the validator replays it against the compiled reference model, **Then** every event is model-admitted and the trace ends in a model-admitted state, and a planted illegal sequence is rejected with `FORMAL_TRACE_REJECTED`.
4. **Given** an explicit state machine whose definition passes the definition-time checks, **When** the generator runs over the declared machine set, **Then** the emitted model equals the statechart transition function on sampled (state, event) pairs and carries the three invariants (reachable, no dead state, total transitions).

### User Story 2 - A modelled kernel is proven against a compiled reference (Priority: P1)

As an engine maintainer, I need each modelled kernel to run a compiled reference as a differential oracle, so that the shipped code is measured against the model the theorems prove, exactly for discrete kernels and within the declared bound for float kernels.

**Acceptance Scenarios**:

1. **Given** a modelled discrete kernel, **When** the property test runs generated inputs, **Then** the engine answer equals the model answer exactly, and a planted error fails the test with `FORMAL_ORACLE_MISMATCH` naming the input.
2. **Given** a float kernel with a declared bound, **When** the oracle measures it against the exact-arithmetic model, **Then** every result stays within the declared bound, and a theorem statement claiming exactness for float code is refused with `FORMAL_EXACTNESS_CLAIMED_FOR_FLOAT`.

### User Story 3 - A stale proof is repaired, never fabricated (Priority: P2)

As a governance owner, I need a stale or failing proof to enter a bounded repair loop through the one prover connector, so that repair attempts are metered, terminate, and never fabricate a proof or a receipt.

**Acceptance Scenarios**:

1. **Given** the touched-proof gate finds a stale or failing proof, **When** the repair loop asks its proposer for candidates and checks each with the one runner, **Then** each attempt records one outcome, the loop stops after the bounded attempt count, and exhaustion refuses `FORMAL_REPAIR_EXHAUSTED` with the proof left stale.

### Edge Cases

- An unpinned, missing or drifted prover toolchain refuses the run (`FORMAL_TOOLCHAIN_MISMATCH`, `FORMAL_TOOLCHAIN_MISSING`) before any build.
- A statechart machine whose definition fails the definition-time checks is refused (`FORMAL_MACHINE_UNTOTAL`, `FORMAL_MACHINE_DEAD_STATE`) and never exported.
- A change touching no proof makes no check call and records the empty touch set.
- A quantum or geometry model run outside its stated assumptions is refused by the model, not silently passed.
- The repair loop never loops forever, never fabricates a proof or a receipt, and leaves the proof stale on exhaustion.
- A registry record whose hash does not verify reads stale, never verified, by any surface.

## Requirements

- **FR-001**: the family proves the engine's explicit state machines and pure kernels under one pinned prover toolchain and gates them by content hash. Rows: `MEDULLA-FORMAL-VERIFICATION-R001`.
- **FR-002**: the prover toolchain and its library cache are pinned by digest; a drifted or absent pin refuses before any build. Rows: `MEDULLA-FORMAL-VERIFICATION-R001.1`.
- **FR-003**: the CI gate re-checks exactly the proofs a change touches and never silently skips a touched proof. Rows: `MEDULLA-FORMAL-VERIFICATION-R001.2`.
- **FR-004**: every proof is bound to a content hash; a stale proof reports stale and is never reported verified. Rows: `MEDULLA-FORMAL-VERIFICATION-R001.3`.
- **FR-005**: recorded engine traces validate against the compiled reference model; a model-rejected trace fails the run. Rows: `MEDULLA-FORMAL-VERIFICATION-R001.4`.
- **FR-006**: each modelled kernel runs a compiled reference as a differential oracle; a mismatch fails the test and names the input. Rows: `MEDULLA-FORMAL-VERIFICATION-R001.5`.
- **FR-007**: float code carries declared error bounds and never an exactness claim. Rows: `MEDULLA-FORMAL-VERIFICATION-R001.6`.
- **FR-008**: a stale or failing proof enters a bounded repair loop through one proposer command and the one runner; the loop terminates and never fabricates. Rows: `MEDULLA-FORMAL-VERIFICATION-R001.7`.
- **FR-009**: the statechart generator emits one model per explicit state machine, carrying the three invariants. Rows: `MEDULLA-FORMAL-VERIFICATION-R001.8`.
- **FR-010**: the quantum simulator model proves unitarity, matrix semantics and stabilizer correctness. Rows: `MEDULLA-FORMAL-VERIFICATION-R001.9`.
- **FR-011**: the geometry kernels are proven deterministic and within their stated bounds. Rows: `MEDULLA-FORMAL-VERIFICATION-R001.10`.
- **FR-012**: the time-series aggregate merge equals a single-pass computation within the declared bound. Rows: `MEDULLA-FORMAL-VERIFICATION-R001.11`.
- **FR-013**: The first theorem the engine proves about itself is the merge-law theorem, re-checked independently. Rows: `MEDULLA-FORMAL-VERIFICATION-R001.12`.

## Success Criteria

- **SC-001**: the touched-proof gate re-checks exactly the changed models and fails on any failed touched proof; a proof-free change records the empty touch set. Rows: `MEDULLA-FORMAL-VERIFICATION-R001.1`, `MEDULLA-FORMAL-VERIFICATION-R001.2`, `MEDULLA-FORMAL-VERIFICATION-R001.3`.
- **SC-002**: no stale proof is ever reported verified by the spec-status gate, the architecture export or any served read. Rows: `MEDULLA-FORMAL-VERIFICATION-R001.3`.
- **SC-003**: every modelled kernel's differential oracle agrees with the compiled reference within the declared bound, and no float kernel carries an exactness claim. Rows: `MEDULLA-FORMAL-VERIFICATION-R001.5`, `MEDULLA-FORMAL-VERIFICATION-R001.6`.
- **SC-004**: the repair loop terminates with one recorded outcome per attempt and never fabricates a proof or a receipt. Rows: `MEDULLA-FORMAL-VERIFICATION-R001.7`.
- **SC-005**: The merge-law claim goes stale when the merge code changes. Rows: `MEDULLA-FORMAL-VERIFICATION-R001.12`.

## Assumptions

- The pinned prover toolchain and its library cache are external prerequisites fetched out-of-band by CI; a check verdict is a function of the model content and the pin alone.
- The engine's production code stays Rust; a proof proves a model of the Rust and never replaces it.
- The quantum, statistical-geometry and time-series capability families land on the default branch through their own lanes; this family states their proof obligations now and links when they land.
- The proof-check job (`MEDULLA-LEAN-JUSTIFICATION-R001`) and the budget counter family (`MEDULLA-LEAN-JUSTIFICATION-R004`) are stable at landing time; if either changes, this family's rows change with it.
- The recorded trace ring of `MEDULLA-DURABLE-KERNEL-R013` and the scalar reference of `MEDULLA-DURABLE-KERNEL-R053` are stable at landing time.
