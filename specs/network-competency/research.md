# MEDULLA-CQ-NETWORK — Research

## Decisions

- D-1: The questions are named reads over the record graph. No new store and no new claim reader.

## Grounding

- Entry point: `crates/medulla-handler-sparql/src/rdf/dispatch.rs:41`.
- Reader: `crates/medulla-epistemic/src/claims.rs:70` (`proven_rows`).
- Existing rows: MEDULLA-NETWORK-DESIGN-R001.8, MEDULLA-NETWORK-DESIGN-R002.2.

## Assumptions

- A-1: The design record exists for the machine asked about. Status: decided D-1. Decision: an absent record refuses `DESIGN_RECORD_NOT_FOUND`.

## Gap sweep

- crud: n/a: read only
- consumers: MEDULLA-CQ-NETWORK-R001.1
- config: n/a: no knob
- docs: n/a: the spec documents the change
- observability: n/a: the served query path already traces reads
- security-privacy: MEDULLA-CQ-NETWORK-R001.3
- performance: MEDULLA-CQ-NETWORK-R001.3
- deploy: n/a: no deployment change
- non-goals: n/a: writing and rendering belong to other owners

## Contradictions

- same-repo: none found
- cross-repo-index: none found
- constitution: none found
- ecosystem-boundaries: none found. A question is a read, owned by the engine

## Alternatives

- Answer in the view by joining records client side. Rejected: a client must read a served operation and must not compute.

## Review

- Author: the `verified`-networks specification agent
- Reviewer: an independent adversarial reviewer, a fresh agent that saw only the specs (run 2026-12-17)
- R-1: A dropped candidate can have no reason. Closed by: MEDULLA-CQ-NETWORK-R001.2
- R-2: The view lacks the digest that the approval compares. Closed by: MEDULLA-CQ-NETWORK-R001.1
