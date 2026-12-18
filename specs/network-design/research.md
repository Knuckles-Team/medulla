# MEDULLA-NETWORK-DESIGN — Research

## Decisions

- D-1: The engine does not link a neural-network proof library. The contract is a network description and a receipt, so the proof backend can be replaced. The first slice needs only integer arithmetic over the description, which plain Lean states and checks. A pinned framework library adds bounds and roundoff later, inside the isolated verification environment of the prover connector.
- D-2: Proof levels follow five words: proved, checked, tested, assumed, trusted. A proof about the description is not a proof about the device or the trained weights. The record says so in the phrase table.
- D-3: Latency and energy are measured on the device. No row accepts a proof for them.
- D-4: Ranking has one owner, the decision engine. This spec adds the question `network.rank` there and a fallback order here.
- D-5: Large transformers, recurrent networks and dynamic shapes are out of reach for end-to-end proof today. The design eliminates them from proof requirements and says why.
- D-6: Standard vocabularies stay as published. A machine-learning vocabulary describes tasks, models and evaluations. A dataset vocabulary describes data sets. A provenance vocabulary links derivations. A sensor-observation vocabulary types measurements. A units vocabulary types bounds.
- D-7: The design record is one graph record with an explicit lifecycle. A workflow engine is not added. Arbora serves the operations and the approvals.
- D-8: A small forecaster built for a device is one more model with a weights digest. This spec owns its device limits and its proof claims. MEDULLA-DECISION-ENGINE-R910 owns recording, scoring and choosing forecasts. The design record cites the forecast record by digest and never copies a score.
- D-9: The engine accepts a set of toolchains and requires the pin for new proofs (MEDULLA-LEAN-JUSTIFICATION-R011.3). The independent checker depends on the export format window, not on the toolchain (MEDULLA-DECISION-ENGINE-R652.20).

## Grounding

- Entry point: `crates/medulla-h-sparql/src/rdf/dispatch.rs:41` (`try_handle`, the arm of `JustifyClaim`) is the recipe for the new arms.
- Caller: `crates/medulla-prover/src/dispatch.rs:154` (`dispatch`) shows the pure-function and budget pattern.
- Data store: `crates/medulla-decision-statistical-types/src/claims.rs:362` (`RecordEvidence`) is the one evidence path.
- Data store: `crates/medulla-epistemic/src/claims.rs:38` (`proof_standing`) is the one standing predicate.
- Contract: `crates/medulla-shacl/src/icv.rs:164` (`check_write`) guards the writes of the shapes.
- Config: `crates/medulla-work-types/src/scheduler_config.rs:887` shows where knobs live.
- Existing rows: MEDULLA-MACHINE-R003.1, MEDULLA-MACHINE-R004.2, MEDULLA-MACHINE-R005.3, MEDULLA-MACHINE-R006.4, MEDULLA-DECISION-ENGINE-R001, MEDULLA-DECISION-ENGINE-R009, MEDULLA-DECISION-ENGINE-R652.10, MEDULLA-DECISION-ENGINE-R652.11, MEDULLA-LEAN-JUSTIFICATION-R001, MEDULLA-LEAN-JUSTIFICATION-R007, MEDULLA-TYPED-PACKS-R051.2, MEDULLA-FEDERATED-QUERY-R650.3.
- Cross-repo rows: a connector row not yet filed, a connector row not yet filed, a connector row not yet filed, a connector row not yet filed, an arbora row not yet filed, OVERSTORY-DECIDE-R012.

## Assumptions

- A-1: The connector can state shape, parameter-count and memory claims for the first-slice blocks with plain Lean. Status: decided D-1. Decision: the first-slice row depends on a connector row not yet filed only for these claims.
- A-2: A device profile exists before a design request. Status: decided D-7. Decision: a request without a profile refuses `DEVICE_PROFILE_MISSING`.
- A-3: The pinned checker refuses quantised operators at import. Status: decided D-1. Decision: the microcontroller roundoff claim has the level `assumed` (R005.1) until a fixed-point model is checked.
- A-4: Candidate counts stay below 64 for the first slice. Status: decided D-5. Decision: knob `network.max_candidates`, default 64, replaced by a measurement.

## Gap sweep

- crud: MEDULLA-NETWORK-DESIGN-R001.8
- consumers: n/a: the served questions of the competency spec read the record
- config: MEDULLA-NETWORK-DESIGN-R001.4
- docs: n/a: the spec, plan and quickstart document the change
- observability: MEDULLA-NETWORK-DESIGN-R001.8
- security-privacy: MEDULLA-NETWORK-DESIGN-R001.9
- performance: MEDULLA-NETWORK-DESIGN-R001.4
- deploy: MEDULLA-NETWORK-DESIGN-R001.1
- non-goals: n/a: proving, training, deployment, approval and views belong to other owners and are filed there

## Contradictions

- same-repo: C-1
- cross-repo-index: none found. Each cited row ID is filed in its owner or marked planned
- constitution: C-2 below
- ecosystem-boundaries: C-3 below
- C-1: MEDULLA-LEAN-JUSTIFICATION-R001 says the engine never spawns a toolchain, and this spec needs claims about a network. Resolution: resolved. The claims arrive through the connector tool of a connector row not yet filed and the engine records them.
- C-2: Constitution R-III asks each row for a benchmark, and the benchmark entries do not exist yet. Resolution: decided D-4. The entries are planned in the thresholds file by the owning change.
- C-3: Training and deployment are not facts or choices, and a design record spans both. Resolution: decided D-7. The engine records their results only and the connectors own the work.

## Alternatives

- Link a neural-network proof library into the engine. Rejected: the engine holds no prover, the library changes weekly and a replacement must stay possible.
- Prove everything with the library and skip plain Lean for the first slice. Rejected: the first slice needs only integer arithmetic and the library adds a toolchain pair that delays it.
- A second ranking function in this crate. Rejected: one capability has one owner, the decision engine.
- A workflow engine for the design lifecycle. Rejected: an explicit state machine and the served operations of the one door are enough.
- Accept a proof for latency. Rejected: latency depends on the device and its runtime, which no proof here covers.

## Review

- Author: the `verified`-networks specification agent
- Reviewer: an independent adversarial reviewer, a fresh agent that saw only the specs (run 2026-12-17)
- R-1: The spec can promise proofs for networks no one can prove today. Closed by: MEDULLA-NETWORK-DESIGN-R005.4
- R-2: Latency can be recorded as a proof. Closed by: MEDULLA-NETWORK-DESIGN-R002.1
- R-3: A claim can read stronger than its receipt. Closed by: MEDULLA-NETWORK-DESIGN-R002.2
- R-4: A changed device can leave a stale record in force. Closed by: MEDULLA-NETWORK-DESIGN-R003.2
- R-5: A missing checker can pass silently. Closed by: MEDULLA-NETWORK-DESIGN-R004.1
- R-6: A network with only a receipt-level proof can reach deployment. Closed by: MEDULLA-NETWORK-DESIGN-R001.8
- R-7: An approval receipt can be forged or replayed. Closed by: MEDULLA-NETWORK-DESIGN-R001.9
- R-8: A probe of another host can overwrite a profile. Closed by: MEDULLA-NETWORK-DESIGN-R003.1
- R-9: A profile change before deployment can leave an approval on stale facts. Closed by: MEDULLA-NETWORK-DESIGN-R003.2
