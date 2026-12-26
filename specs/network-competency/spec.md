# MEDULLA-CQ-NETWORK — Competency questions for network design

Owner: Medulla. Cross-repo IDs: OVERSTORY-DECIDE-R013.

## Delivery mapping

Component: Network competency
Part: eg.network.competency — Network competency questions
Depends-on: [MEDULLA-NETWORK-DESIGN-R001.9](https://github.com/Knuckles-Team/medulla/blob/main/specs/network-design/requirements.md)
References: [Network design](../network-design/spec.md)
Code: `../../crates/medulla-handler-sparql/src/rdf/network_design.rs`

## Outcome and scope

The served query path answers one question from engine-produced facts: which network fits this sensor board, why this one. What is proved about it. A hand-written fixture graph does not prove it.

## User Scenarios & Testing

### User Story 1 - A person asks which network fits a board (Priority: P1)

A person reads the outcome of a design for one board.

**Acceptance Scenarios**:

1. **Given** a design record in any state. **When** a person asks the three questions. **Then** the answers name the chosen network. They give the reasons for every dropped one and the basis of every claim.

### Edge Cases

- The machine has no design record: the question refuses `DESIGN_RECORD_NOT_FOUND`.
- The record is Refused: the answer lists the limits that excluded every candidate.

## Requirements

- **FR-001**: The engine answers the question in three served parts. Rows: `MEDULLA-CQ-NETWORK-R001`, `MEDULLA-CQ-NETWORK-R001.1`, `MEDULLA-CQ-NETWORK-R001.2`, `MEDULLA-CQ-NETWORK-R001.3`.

## Success Criteria

- **SC-001**: Every dropped candidate has a reason in the answer. Rows: `MEDULLA-CQ-NETWORK-R001.2`.
- **SC-002**: Every claim shows its basis phrase. Rows: `MEDULLA-CQ-NETWORK-R001.3`.

## Assumptions

- The questions read records written by the design spec. They hold no data of their own.

## Why a new spec

The existing competency specs (`MEDULLA-CQ-CONN`, `MEDULLA-CQ-XSRC`, `MEDULLA-CQ-ORCH`, `MEDULLA-CQ-DOC`, `MEDULLA-CQ-RESEARCH`) were read. None covers network design. The search `git grep -n "competency" -- specs` found no owner. This spec follows the family pattern.

## Scope and interfaces

In scope: the three served questions over design records. Out of scope: writing records (`MEDULLA-NETWORK-DESIGN`) and rendering (overstory).

## Traceability

| Label | Rows | Design section | Test ID | Evidence |
|---|---|---|---|---|
| FR-001 | `MEDULLA-CQ-NETWORK-R001`, `MEDULLA-CQ-NETWORK-R001.1`, `MEDULLA-CQ-NETWORK-R001.2`, `MEDULLA-CQ-NETWORK-R001.3` | [plan.md](plan.md) | T-001 | [test-spec.md](test-spec.md) |
