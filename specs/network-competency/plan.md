# MEDULLA-CQ-NETWORK — Implementation plan

## Summary

One named question family reads the design record graph. It answers three parts of one competency question through the served query path.

## Technical Context

- **Language/Version**: Rust 2021; Python 3.14 for served tests.
- **Primary Dependencies**: `medulla-handler-sparql`, `medulla-epistemic`.
- **Storage**: None new.
- **Testing**: Served Python tests over a real engine.
- **Target Platform**: Linux server hosts.
- **Project Type**: Served read arm.
- **Performance Goals**: p99 at most 80 ms over 1000 records.
- **Constraints**: Read only. No second claim reader.
- **Scale/Scope**: 1 rollup, 3 leaf rows.

## Constitution Check

- **`R-I`. The engine is native Rust and the only fact store**: pass. Reads only.
- **R-II. Every wait has a deadline**: pass. Reads are bounded by the query deadline.
- **R-III. Every row sets budgets and names a benchmark**: pass. Each row names both.
- **R-IV. Crates are small, layered and cut over hard**: pass. No new crate.
- **Organization standards**: pass.

## Project Structure

- `crates/medulla-handler-sparql/src/rdf/network_design.rs` (planned read arm)
- `tests/network/test_network_cq_served.py` (planned)

## Phase 0: Research

No unknowns remain beyond those of the design spec. See research.md.

## Phase 1: Design

- **Owner.** Medulla. A question is a read of facts.
- **Cohesion.** The questions change with the record shape and live beside the handler.
- **Dependency direction.** The read arm depends on `medulla-network` types and `medulla-epistemic`.
- **Interface depth.** none. One read function per question.
- **Special cases.** A Refused record answers with limits instead of an error.
- **State.** none. The questions read the lifecycle state and never change it.
- **Environment.** none.

## Phase 2: Task approach

Deliver the three parts in order.

## Complexity Tracking

None.

## Build contract

Each question meets its budget in the thresholds file (planned).

## Production caller chain

- Entry: served `UnifiedQuery` -> the read arm in `crates/medulla-handler-sparql/src/rdf/network_design.rs` (planned).

## Cross-repo seams

- MEDULLA-CQ-NETWORK-R001.1 is consumed by OVERSTORY-DECIDE-R013.1 (contracts/design-record-view.md).
