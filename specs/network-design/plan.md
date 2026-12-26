# MEDULLA-NETWORK-DESIGN — Implementation plan

## Summary

The engine designs a network for one device from declared building blocks. It drops candidates with a reason each, ranks the survivors with the decision engine and keeps one record. The first slice is a small perceptron or convolution network for sensor data on a CPU-only device. Plain Lean arithmetic checks it.

## Technical Context

- **Language/Version**: Rust 2021 edition on the pinned toolchain; Python 3.14 (floor 3.12) for served tests.
- **Primary Dependencies**: Workspace crates `medulla-core`, `medulla-types`, `medulla-shacl`, `medulla-epistemic`, `medulla-prover`. The new crate `medulla-network`. No prover and no neural-network library.
- **Storage**: None new. Records, eliminations and claims are graph nodes written through the mutation gateway and the existing evidence path.
- **Testing**: Rust unit tests in `medulla-network`, SHACL tests, served Python tests under `tests/network/`.
- **Target Platform**: Linux x86_64 and aarch64 server hosts. The devices are targets of the design and run no engine code.
- **Project Type**: Library crate plus two served method arms.
- **Performance Goals**: A request of 64 candidates answers in p99 at most 40 ms excluding the decision call.
- **Constraints**: The engine never runs a prover or a trainer. One ranker (the decision engine). One evidence path. Wording never exceeds the basis. Latency and energy are measured, never proved.
- **Scale/Scope**: 5 rollups, 25 leaf rows, 3 stories, 2 served methods.

## Constitution Check

- **`R-I`. The engine is native Rust and the only fact store**: pass. Every row lands in Rust and the graph. No second store.
- **R-II. Every wait has a deadline**: pass. Generation and elimination are bounded pure functions. The decision call and the checks have their own deadlines.
- **R-III. Every row sets budgets and names a benchmark**: pass. Each behaviour row names a budget and a benchmark entry in the thresholds file (planned).
- **R-IV. Crates are small, layered and cut over hard**: pass. `medulla-network` is one small crate above `medulla-types` and below `medulla-handler-sparql`. See Complexity Tracking.
- **Organization standards**: pass. Rows follow the spec standard, the ecosystem boundaries and the wording standard. No public file names a host or a private path.

## Project Structure

- `crates/medulla-core/ontology/network-v1.ttl`, `network-v1.shapes.ttl`, `network-blocks-v1.ttl` (planned)
- `crates/medulla-network/src/{blocks,generate,footprint,eliminate,rank,lifecycle,basis,claims,phrases,finality,profile_use,drift}.rs` (planned)
- `crates/medulla-handler-sparql/src/rdf/network_design.rs` (planned) and the arm in `crates/medulla-handler-sparql/src/rdf/dispatch.rs`
- `crates/medulla-query-types/src/network_wire.rs` (planned)
- `tests/network/` (planned)

## Phase 0: Research

Unknowns and their resolution are in [research.md](research.md): the choice of proof library. The proof levels, the limits of the checker and the device classes.

## Phase 1: Design

- **Owner.** Medulla owns vocabulary, records, choices and the evidence of limits (ecosystem boundaries, first two questions). Proving, training, deployment and approval are filed as rows in their owners.
- **Cohesion.** The catalogue, generation, elimination and the record change together and live in one crate. The prover adapter, the profile and the ranking change for other reasons and stay in their specs.
- **Dependency direction.** `medulla-network` depends on `medulla-types`, `medulla-core` and `medulla-epistemic`. The handler arm in `medulla-handler-sparql` depends on `medulla-network`. Nothing below depends upward. The decision call goes through the existing `Decide` helper.
- **Interface depth.** none. The crate exposes concrete functions `generate_candidates`, `eliminate`, `apply` and `attach_claim`. No new abstraction is introduced, and each function has one production caller in `network_design.rs`.
- **Special cases.** Device classes are catalogue and profile data, not code branches. An unprobeable device uses a declared profile with the same shape.
- **State.** The design lifecycle is an explicit state machine `network-design` with a transition function and a typed refusal (data-model.md).
- **Environment.** Knobs are configuration: `network.max_candidates`, `network.max_depth`, `network.width_grid`, `network.max_provable_params`. No script is added.

## Phase 2: Task approach

Deliver the first slice in the order of the requirements file: R001.1 to R001.10 first, then R002, R003, R004 and R005. Producer rows come before consumers.

## Complexity Tracking

One new crate `medulla-network`. Justification: the logic is pure, shares no code with the prover or the claims crates. A module in either will couple unrelated change reasons.

## Build contract

Pure functions return the same output for the same input. Each behaviour row names its budget and benchmark in `crates/medulla-plan/benches/thresholds.json` (planned). New refusal codes register once in `crates/medulla-capabilities/src/error_routing.rs`. The crate has no `unsafe` and no network access.

## Production caller chain

- Entry: served `DesignNetwork` -> `try_handle` (`crates/medulla-handler-sparql/src/rdf/dispatch.rs:41`) -> `handle_design_network` (planned, `crates/medulla-handler-sparql/src/rdf/network_design.rs`) -> `generate_candidates` -> `eliminate` -> `rank_survivors` -> `apply` -> mutation gateway.
- Evidence: `RecordNetworkEvent` -> `record_check_result` -> `Claims::RecordEvidence` (`crates/medulla-decision-statistical-types/src/claims.rs:362`).
- Finality: `RecordNetworkEvent` -> `finality_facts` -> `validate` (`crates/medulla-shacl/src/validate.rs:40`).

### Amendments 2026-12-18 (3.3.7 hardening)

- Ranking reaches the decision engine through a one-slot port (`RankPort`) with one adapter in `medulla-handler-decide`. Rejected: a direct call to `handle_decide` from `medulla-handler-sparql`, because it makes the SPARQL handler crate depend on the decision handler crate and inverts the layer order.
- Refusal codes of this spec are declared in `crates/medulla-method-contract/src/contract/server_error_code.rs`, one variant per row, in row order after `TopologyShapeInvalid`, with the first (`NETWORK_SHAPE_VIOLATION`) declared by MEDULLA-NETWORK-DESIGN-R001.2. Rejected: a second code file in `medulla-network`, because the contract crate is the one place the wire code set is closed.
- Adverse outcomes of recorded events (unchecked claim, accuracy below the bound) return a typed `outcome_code` in a successful response and still commit the record transition. Rejected: a refusal that carries a durable write, because a refused call must write nothing.
- Number formats are catalogue data (`FormatSpec`) and not a Rust enum. Rejected: an enum, because each new device class would then need a code change.
- Bounds are integers in the unit of the requirement (accuracy in parts per million). Rejected: floating point bounds, because tolerance and determinism are exact with integers.
- The `network` vocabulary parents are core `Artifact`, `Observation` and `Dataset`. Rejected: new core classes `Component`, `Constraint`, `Record`, because no other module needs them.


## Cross-repo seams

- Profile: MEDULLA-MACHINE-R011.2 consumes CONN-TUNNEL-MANAGER-DEVICE-DEPLOYMENT-R001 (contracts/device-profile.md).
- Measurement: MEDULLA-NETWORK-DESIGN-R002.3 consumes CONN-TUNNEL-MANAGER-DEVICE-DEPLOYMENT-R003 (contracts/device-measurement.md).
- Check: MEDULLA-NETWORK-DESIGN-R001.5, MEDULLA-NETWORK-DESIGN-R004.1 and MEDULLA-NETWORK-DESIGN-R004.3 consume CONN-LEAN-MCP-R033 (contracts/network-check-use.md).
- Training: MEDULLA-NETWORK-DESIGN-R004.2 consumes CONN-DATA-SCIENCE-MCP-NETWORK-TRAINING-R001 (contracts/network-training-use.md).
