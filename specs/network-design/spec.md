# MEDULLA-NETWORK-DESIGN — Neural network design with proof levels for one device

Owner: Medulla. Cross-repo IDs: CONN-LEAN-MCP-R033, CONN-LEAN-MCP-R010, CONN-DATA-SCIENCE-MCP-NETWORK-TRAINING-R001, CONN-TUNNEL-MANAGER-DEVICE-DEPLOYMENT-R001, CONN-TUNNEL-MANAGER-DEVICE-DEPLOYMENT-R003, ARBORA-OPS-R943, ARBORA-BUILTIN-R085, OVERSTORY-DECIDE-R013.

## Delivery mapping

Component: Network design
Part: eg.network.design — Network design
Depends-on: [MEDULLA-MACHINE-R011](https://github.com/Knuckles-Team/medulla/blob/main/specs/machine/requirements.md), [MEDULLA-DECISION-ENGINE-R906](https://github.com/Knuckles-Team/medulla/blob/main/specs/decision-engine/requirements.md), [MEDULLA-LEAN-JUSTIFICATION-R011](https://github.com/Knuckles-Team/medulla/blob/main/specs/lean-justification-engine/requirements.md), [CONN-LEAN-MCP-R033](https://github.com/Knuckles-Team/lean-mcp/blob/main/specs/lean-mcp/requirements.md)
Extends: [Machine inventory vocabulary](../machine/spec.md)
References: [Lean justification](../lean-justification-engine/spec.md), [Decision engine](../decision-engine/spec.md)
Code: `../../crates/medulla-core/ontology/network-v1.ttl ../../crates/medulla-network/src/lib.rs ../../crates/medulla-handler-sparql/src/rdf/network_design.rs`

## Outcome and scope

A person states a task, a data set and a device with its limits. The engine returns the candidate networks that fit. It keeps the reason that each other candidate dropped out and ranks the rest with the decision engine. It records which limits are proved, checked, tested, assumed, trusted, measured or only estimated. The first slice is a small multilayer perceptron or one-dimensional convolution network for sensor data on a CPU-only device. Its proofs use plain Lean arithmetic and need no neural-network proof library. Out of reach today: large transformers, recurrent networks and dynamic shapes cannot be proved end to end. The design refuses to claim proofs for them (R005.4). Latency and energy are measured on the device and never proved.

## User Scenarios & Testing

### User Story 1 - A person gets the networks that fit a sensor board (Priority: P1)

A person owns a sensor board with 256 KiB for weights and a CPU. The person wants a network that fits and an account of why others do not.

**Acceptance Scenarios**:

1. **Given** a task and a device profile, **When** a person requests a design, **Then** the engine returns survivors. It gives one elimination reason per dropped candidate and a ranking.
2. **Given** a memory bound below every candidate, **When** the person requests a design, **Then** the request refuses `NO_CANDIDATE_FITS`. It names the limit that excludes all candidates.

### User Story 2 - A person sees what is proved and what is measured (Priority: P2)

A person reads a chosen network and needs to know how each limit is known.

**Acceptance Scenarios**:

1. **Given** a chosen network, **When** a person asks for evidence, **Then** each claim shows its basis, receipt and checker level. Latency shows as measured.
2. **Given** a latency claim recorded as proved, **When** the engine records it, **Then** the record refuses with `BASIS_NOT_ALLOWED`.

### User Story 3 - The device differs from its profile (Priority: P2)

A deployed design rests on a profile. The device later reports a different memory size.

**Acceptance Scenarios**:

1. **Given** a Deployed record and a new memory fact, **When** a new profile is written, **Then** the record is Superseded. It names the differing fact.

### Edge Cases

- No candidate fits: the refusal names the requirements that exclude all candidates (`NO_CANDIDATE_FITS`).
- The checker is missing or times out: the claim stays unchecked and the record state is unchanged (`CHECKER_UNAVAILABLE`, `CHECK_TIMED_OUT`).
- The trained network misses its accuracy bound: the candidate is eliminated with the measured value (`ACCURACY_BELOW_REQUIREMENT`).
- An operator is missing on the device or in the checker: the candidate drops with the side named (`OPERATOR_UNSUPPORTED`).
- A candidate beyond the checkable class is dropped from proof requirements (`NETWORK_CLASS_NOT_CHECKABLE`).
- A device that cannot be probed uses a declared profile and every limit shows the basis `declared`.

## Requirements

- **FR-001**: The engine holds one vocabulary and shapes for task, data set, network, device facts and requirement. Rows: `MEDULLA-NETWORK-DESIGN-R001.1`, `MEDULLA-NETWORK-DESIGN-R001.2`, `MEDULLA-NETWORK-DESIGN-R001.3`.
- **FR-002**: The engine generates candidates from declared blocks and eliminates them with a reason each. Rows: `MEDULLA-NETWORK-DESIGN-R001.4`, `MEDULLA-NETWORK-DESIGN-R001.5`, `MEDULLA-NETWORK-DESIGN-R001.6`.
- **FR-003**: The decision engine ranks the survivors. This spec holds no second ranker. Rows: `MEDULLA-NETWORK-DESIGN-R001.7`.
- **FR-004**: One record with an explicit lifecycle answers every later question. Rows: `MEDULLA-NETWORK-DESIGN-R001.8`, `MEDULLA-NETWORK-DESIGN-R001.9`, `MEDULLA-NETWORK-DESIGN-R001.10`.
- **FR-005**: Every limit keeps its basis and the wording never exceeds it. Rows: `MEDULLA-NETWORK-DESIGN-R002`, `MEDULLA-NETWORK-DESIGN-R002.1`, `MEDULLA-NETWORK-DESIGN-R002.2`, `MEDULLA-NETWORK-DESIGN-R002.3`.
- **FR-006**: A changed device profile supersedes the record. Rows: `MEDULLA-NETWORK-DESIGN-R003`, `MEDULLA-NETWORK-DESIGN-R003.1`, `MEDULLA-NETWORK-DESIGN-R003.2`.
- **FR-007**: Each failure has one code and one effect on the record. Rows: `MEDULLA-NETWORK-DESIGN-R004`, `MEDULLA-NETWORK-DESIGN-R004.1`, `MEDULLA-NETWORK-DESIGN-R004.2`, `MEDULLA-NETWORK-DESIGN-R004.3`.
- **FR-008**: Other device classes and the limits of proof are stated. Rows: `MEDULLA-NETWORK-DESIGN-R005`, `MEDULLA-NETWORK-DESIGN-R005.1`, `MEDULLA-NETWORK-DESIGN-R005.2`, `MEDULLA-NETWORK-DESIGN-R005.3`, `MEDULLA-NETWORK-DESIGN-R005.4`.

## Success Criteria

- **SC-001**: The first-slice journey returns survivors, reasons and a stored record. Rows: `MEDULLA-NETWORK-DESIGN-R001.10`.
- **SC-002**: An empty survivor set names the limits that exclude all candidates. Rows: `MEDULLA-NETWORK-DESIGN-R001.6`.
- **SC-003**: No latency or energy claim carries a proved basis. Rows: `MEDULLA-NETWORK-DESIGN-R002.1`.
- **SC-004**: Every illegal state and event pair refuses and writes nothing. Rows: `MEDULLA-NETWORK-DESIGN-R001.8`.
- **SC-005**: A changed used fact supersedes a deployed record. Rows: `MEDULLA-NETWORK-DESIGN-R003.2`.

## Assumptions

- The connector checks run through the arbora door. The engine never runs a prover.
- The device profile comes from a probe or from a declaration, and each fact keeps its basis.
- A proof is about the network description, not about the trained weights or the device.

## Why a new spec

The specs of this repository were searched. `git grep -n "network" -- specs`, `git grep -n "candidate" -- specs` and `git grep -n "device profile" -- specs` found no owner for network candidates, their elimination or the design record. `MEDULLA-MACHINE` owns the hardware facts and gains the profile rows (R011). `MEDULLA-DECISION-ENGINE` owns ranking (R906). `MEDULLA-LEAN-JUSTIFICATION` owns receipts (R009). This spec owns only the vocabulary, the generation, the elimination and the record.

## Scope and interfaces

In scope: the `network` vocabulary and shapes. The block catalogue, candidate generation, elimination with reasons. The design record and its lifecycle, evidence bases and wording, drift, failure codes. The device classes. Out of scope. Proving (the prover connector), training (the data-science connector), deployment and measurement (the tunnel connector), approvals (arbora) and views (overstory).

## Traceability

| Label | Rows | Design section | Test ID | Evidence |
|---|---|---|---|---|
| FR-001 | `MEDULLA-NETWORK-DESIGN-R001.1`, `MEDULLA-NETWORK-DESIGN-R001.2`, `MEDULLA-NETWORK-DESIGN-R001.3` | [plan.md](plan.md) | T-001 | [test-spec.md](test-spec.md) |
| FR-002 | `MEDULLA-NETWORK-DESIGN-R001.4`, `MEDULLA-NETWORK-DESIGN-R001.5`, `MEDULLA-NETWORK-DESIGN-R001.6` | [plan.md](plan.md) | T-002 | [test-spec.md](test-spec.md) |
| FR-003 | `MEDULLA-NETWORK-DESIGN-R001.7` | [plan.md](plan.md) | T-003 | [test-spec.md](test-spec.md) |
| FR-004 | `MEDULLA-NETWORK-DESIGN-R001.8`, `MEDULLA-NETWORK-DESIGN-R001.9`, `MEDULLA-NETWORK-DESIGN-R001.10` | [plan.md](plan.md) | T-004 | [test-spec.md](test-spec.md) |
| FR-005 | `MEDULLA-NETWORK-DESIGN-R002`, `MEDULLA-NETWORK-DESIGN-R002.1`, `MEDULLA-NETWORK-DESIGN-R002.2`, `MEDULLA-NETWORK-DESIGN-R002.3` | [plan.md](plan.md) | T-005 | [test-spec.md](test-spec.md) |
| FR-006 | `MEDULLA-NETWORK-DESIGN-R003`, `MEDULLA-NETWORK-DESIGN-R003.1`, `MEDULLA-NETWORK-DESIGN-R003.2` | [plan.md](plan.md) | T-006 | [test-spec.md](test-spec.md) |
| FR-007 | `MEDULLA-NETWORK-DESIGN-R004`, `MEDULLA-NETWORK-DESIGN-R004.1`, `MEDULLA-NETWORK-DESIGN-R004.2`, `MEDULLA-NETWORK-DESIGN-R004.3` | [plan.md](plan.md) | T-007 | [test-spec.md](test-spec.md) |
| FR-008 | `MEDULLA-NETWORK-DESIGN-R005`, `MEDULLA-NETWORK-DESIGN-R005.1`, `MEDULLA-NETWORK-DESIGN-R005.2`, `MEDULLA-NETWORK-DESIGN-R005.3`, `MEDULLA-NETWORK-DESIGN-R005.4` | [plan.md](plan.md) | T-008 | [test-spec.md](test-spec.md) |
