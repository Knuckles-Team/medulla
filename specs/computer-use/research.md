# MEDULLA-COMPUTER-USE — Research

## Grounding

- Existing row: `MEDULLA-DURABLE-KERNEL-R057` — the sealed create-only write guard this family's append-only rule reuses.
- Existing row: `MEDULLA-DURABLE-KERNEL-R039.3` — the Fixed 64 KiB pending-call preimage bound this family's envelope bound reuses.
- Existing row: `ARBORA-IDENTITY-R019.7` — the sibling door repository's approval state machine that emits the decisions the approval entry records.
- Caller: `crates/medulla-server-router/src/dispatch/router.rs:383` — `dispatch_request_method_inner`, the served entry point the append method rides.
- Caller: `crates/medulla-handler-graph-gateway/src/graph_ops/gateway.rs:34` — `try_handle_gateway`, the gateway the handler is routed through.
- Pattern: `crates/medulla-handler-graph-gateway/src/graph_ops/finance_records.rs:115` — the record-class admission pattern this family's handler follows.
- Artifact: `specs/computer-use/research.md:1` — the measurement record below is the artifact the budget rows cite.
- Row: `MEDULLA-COMPUTER-USE-R001.1` — the first budget row; the record holds its numbers.

## Assumptions

- A-1: the target surface produces the observation, action and approval shapes this family records, and the state ids and the stale-observation refusal are owned by the sibling connector repository. Status: decided D-1. Decision: the entries record identifiers, sizes and digests as the surface sent them; this family interprets nothing, stores no payload and re-checks no state id.
- A-2: the approval decision arrives from the owning approval state machine, row `ARBORA-IDENTITY-R019.7`. Status: resolved-by-fact `ARBORA-IDENTITY-R019.7`. Decision: the approval entry records the decision as emitted; this engine never decides an approval.
- A-3: the phase caps come from the baseline measurement of the computer-use tools available to agents today, recorded below. Status: decided D-3. Decision: the caps are stated in `MEDULLA-COMPUTER-USE-R001.1` to `MEDULLA-COMPUTER-USE-R001.4`, each naming the multiple of the baseline it is justified by.
- A-4: recorded evidence is never corrected in place; a corrected record is a new entry. Status: decided D-2. Decision: the entries are append-only through the sealed create-only guard; no update or delete path exists.

## Decisions

- D-1: the entry kinds record the sibling shapes as opaque identifiers (state id, approval marker, decision). Reason: one owner per concept — the surface owns the state ids and the marker, the door owns the decision; a second interpretation here would be a second authority. Rejected alternative: re-validating the state ids here (the surface already refuses a stale id before the action).
- D-2: the append-only guarantee reuses the sealed create-only write guard (`MEDULLA-DURABLE-KERNEL-R057`) instead of a new immutability mechanism. Reason: one owner per concept; the guard already refuses a generic write to a recorded row with `SEALED_RECORD_EXISTS`. Rejected alternative: a bespoke immutable-record type (a second write rule for the same behaviour).
- D-3: the budget rows state the phase caps as the budgets the evidence path must hold, with the surface's own caps owned by the sibling connector repository's rows. Reason: this repository binds its own path's budgets; the numbers share one baseline source. Rejected alternative: citing only the sibling row (this repository would bind no budget and the evidence path would be unmeasured).
- D-5: an entry holds digests and never screen content. Reason: a screen can show any secret, and an append-only record cannot be cleaned. Rejected alternative: storing redacted screenshots (no filter proves that a picture holds no secret).
- D-6: the envelope bound stays 64 KiB and a query page holds at most 200 entries. Reason: the bound is the one of `MEDULLA-DURABLE-KERNEL-R039.3`, and an entry without a payload stays far below it.
- D-4: the family is new (`MEDULLA-COMPUTER-USE`) instead of an extension of the durable kernel, the decision-engine memory or the identity session records. Reason: the search recorded in spec.md "Why a new spec" shows no owning row; one capability has one owning spec. Rejected alternative: extending `MEDULLA-DURABLE-KERNEL` (its audit append is operation-scoped with a bounded evidence map and cannot hold session record classes).

## Gap sweep

- crud: `MEDULLA-COMPUTER-USE-R001.5`, `MEDULLA-COMPUTER-USE-R001.6`, `MEDULLA-COMPUTER-USE-R001.7` create, `MEDULLA-COMPUTER-USE-R001.8` reads, `MEDULLA-COMPUTER-USE-R001.9` refuses every update and delete
- consumers: n/a: the consumers are the sibling repositories' computer-use loop and the fleet evidence queries; the rows bind the served door they call through
- config: n/a: every limit is Fixed (the 64 KiB envelope bound); the change adds no knob
- docs: n/a: the family's spec files are the documentation the rows add; the implementation change updates the operation matrix beside them
- observability: `MEDULLA-COMPUTER-USE-R001.1`, `MEDULLA-COMPUTER-USE-R001.4` — the served calls ride the existing trace correlation; the budget rows are the measurement
- security-privacy: `MEDULLA-COMPUTER-USE-R001.9` binds the provenance, the closed entry types and the append-only rule; `MEDULLA-COMPUTER-USE-R001.10` names no person at the host; every read stays behind the existing authorization chokepoint
- performance: `MEDULLA-COMPUTER-USE-R001.1`, `MEDULLA-COMPUTER-USE-R001.2`, `MEDULLA-COMPUTER-USE-R001.3`, `MEDULLA-COMPUTER-USE-R001.4`
- deploy: n/a: a specs-only change deploys no artifact; the rows land with the implementation change
- non-goals: n/a: the surface behaviour (observations, state ids, the stale-observation refusal, per-OS rows), the loop and the approval gating belong to the sibling repositories; this family records and serves the evidence only

## Contradictions

- same-repo: none found against the rows of this repository (searched: audit append, memory records, identity session records, sealed records, machine inventory)
- cross-repo-index: C-1: no sibling row appended the entries to this store. Resolution: `ARBORA-FLEET-R140.8` appends them, and the seam is contracts/evidence-append.md.
- constitution: none found (R-I: the entries are graph records of the one Rust store; R-II: no new wait, the admission is synchronous in the existing transaction path; R-III: every budget row states its caps and names its bound test; R-IV: no new crate, no dependency edge against the layers)
- ecosystem-boundaries: none found (facts, records, storage and query are this repository's; the surface, the loop and the approval gating belong to the connector, harness and door repositories)

## Alternatives

- Extending the durable kernel's audit append with the session entries. Rejected: audit append is operation-scoped with a bounded evidence map of at most 16 keys; it cannot hold session record classes with observation content, and the family owns transaction and durability behaviour.
- Extending the decision-engine memory records. Rejected: memory is recalled user knowledge over `MemoryRemember`/`MemoryRecall`; session evidence is an append-only record of external activity, queried by session, state id and approval, never recalled.
- A second store or a bespoke evidence table. Rejected: the engine keeps no second database; the entries are graph records of the one store (constitution R-I).
- Stating the phase caps only in the sibling connector repository. Rejected: this repository's measurement rows must bind the evidence path's own budgets; the task files the targets here with their derivation.

## Review

- Author: the computer-use medulla evidence lane.
- Reviewer: independent review lane (spec-red-team), review before merge.
- R-1: the family decision (new family vs extending an existing family) was open when the rows were drafted. Closed by: decided D-4
- R-2: the observation entry could be read as holding the observation itself. Closed by: `MEDULLA-COMPUTER-USE-R001.9`

## Measurement record (baseline caps used by the budget rows)

The caps come from the baseline measurement of the computer-use tools available to agents today: one Linux host of the fleet (x86_64), N=30 measured runs per tool and class, percentiles by linear interpolation between order statistics. The record is the sanitized repository-side copy of the measurement; the raw runs and the harness stay outside the repository, in the owner's analysis area. The measured tools: one headless browser driver (an in-page accessibility-tree snapshot and a 1280x720 raster screenshot), one terminal execution path, two screen-capture tools (a window-system screen-dump utility and a frame grabber) and one local model route. No OS-level accessibility capture tool is present on the host; the tree-snapshot numbers come from the browser driver only.

| action class | target | multiple of baseline | justification |
|---|---|---|---|
| observe p50 | at most 270 ms | 3x slowest observe baseline (screen-dump p50 89.1 ms) | capture is comparable to today's tools; 3x covers state-id issuance, single-hop transport and OS variance; set by the screenshot-fallback path so the target holds on every path (the tree path lands far below it: 12.6 ms) |
| observe p95 | at most 300 ms | 3x slowest observe baseline p95 (93.7 ms) | same headroom on the tail |
| observe max | at most 320 ms | 3x slowest observe baseline max (106.0 ms) | same headroom on the worst run |
| act p50 | at most 105 ms | 3x in-page action baseline p50 (33.4 ms) is 100.2 ms; the cap rounds up to the p95 cap | single-hop direct call plus approval gate over the in-page action cost; stays under the 176.3 ms terminal floor it replaces |
| act p95 | at most 105 ms | 3x in-page action baseline p95 (34.3 ms) | same headroom on the tail |
| act max | at most 125 ms | 3x in-page action baseline max (40.3 ms) | same headroom on the worst run |
| verify p50 | at most 10 ms | 3x state read-back baseline p50 (3.0 ms) | state read-back plus state-id freshness check on the target |
| verify p95 | at most 10 ms | 3x state read-back baseline p95 (3.2 ms) | same headroom on the tail |
| verify max | at most 10 ms | 3x state read-back baseline max (3.2 ms) | same headroom on the worst run |
| decide p50 | at most 6200 ms | 1x baseline p50 (6115.9 ms, rounded up) | the model call is the cost; the evidence path's contribution must be zero — a 1x no-regression ceiling, any excess is attributable to surface queueing or transport |
| decide p95 | at most 12100 ms | 1x baseline p95 (12003.5 ms, rounded up) | same no-regression ceiling on the tail (the baseline tail is route load, not a surface cost) |

Observation payload context (the surface owns these caps; the record states them so the entry sizes stay comparable): the accessibility-tree observation is at most 293 tokens p50 for a 924-character snapshot; the 1280x720 raster observation is 882 image tokens (calibrated); the terminal observation payload is 5 tokens. Method: the model route's usage counters plus a single-character calibration (the route has no tokenization endpoint).

Honesty notes:

- The decide battery shares the model route with the other agent lanes on the host; its tail reflects that load. Re-measure before treating p95 as a surface property.
- The reference page is deterministic and small (one screen, no network); real pages move the observation token counts, not the latency caps (capture cost is viewport-bound, payload-bound only for tokens).
- The capture tools were measured against a lane-local virtual display because the host's running displays could not be used; the tool latency is the host's own.
- The budget rows bind the evidence path inside the phase caps; the surface's own phase rows (the sibling connector repository) bind the surface paths. One baseline source, one binding per repository.
