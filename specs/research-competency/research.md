# MEDULLA-CQ-RESEARCH research

## Evidence statuses (domain vocabulary)

This spec family grows out of a standing analysis protocol for frontier energy-physics
claims, used to read video corpora with an evidence ledger. The protocol takes every claim
literally, reconstructs the physics that would make it hold, and classifies each claim with
one of five evidence statuses:

- `ESTABLISHED` — replicated, measured, standard physics or standard engineering.
- `ACTIVE-FRONTIER` — real, live research programs with open questions.
- `UNREPLICATED` — plausible mechanism, no independent confirmation; carries testable
  predictions.
- `EXCLUDED-BY-CONSERVATION` — incompatible with energy or momentum accounting given
  complete metering; the claim structure fails and the observations get a conventional
  reinterpretation.
- `NON-FALSIFIABLE` — interpretive frameworks recorded as worldview, never as mechanism.

Claims also carry a layer: interpretive (worldview language), pattern (mathematical or
geometric structure, formalizable), or empirical (devices and measurements). Verdict
discipline applies to the empirical layer only; the interpretive and empirical strands never
share a mechanistic proof edge. The vocabulary and shapes of `MEDULLA-CQ-RESEARCH-R001`
encode exactly this discipline so the engine refuses undisciplined facts at admission.

## Why the questions have this shape

The protocol asks five questions of every corpus it reads:

1. Which claims are established, open or excluded, and what is the next cheap test for each?
2. Which claims across channels share a theme (for example a zero-point cluster, a
   plasmoid-bridge cluster or a resonance cluster)?
3. Which excluded claims still carry open testable predictions — the claims worth re-testing
   if a meter or a budget appears?
4. Which claims are machine-checked, and under which axioms? This question projects the
   served `ProvenClaims` answer (`MEDULLA-DECISION-ENGINE-R652.13`) so a formal proof of a
   conservation identity or a ledger theorem sits beside the claim it decides.
5. Which papers do multiple claims cite, and do the citations agree? Cross-channel citation
   disagreement is where a corpus drifts from its literature.

## Why typed abstentions are load-bearing

The deployed engine of a given release may not serve the claims path yet, and a connected
source may be absent on the day a question runs. The protocol of `MEDULLA-CQ-XSRC` already
rules that an unavailable source is a named abstention, never a silent gap; this family
extends the rule to the engine itself: an `EngineUnavailable` abstention names the method
that refused. A report that silently drops rows would let a corpus look complete when it is
not, which is the exact failure mode the evidence ledger exists to prevent.

## Worked example (public knowledge)

Laser lithotripsy is an `ESTABLISHED` member of the resonance cluster: pulsed acoustic
energy fragments renal calculi by mechanical stress at the stone boundary while surrounding
tissue survives — a real selective-resonance-and-stress-engineering result, metered and
replicated. Time crystals are `ACTIVE-FRONTIER`: driven quantum systems with stable
subharmonic response are a live research program with published measurements. Claims that a
specific healing-frequency program restores cells are `UNREPLICATED` until a controlled
trial reports them; claims that a device outputs net energy from the environment without a
ledger are `EXCLUDED-BY-CONSERVATION` with a reinterpretation (hidden input, stored energy,
instrument fault). The vocabulary makes these four sentences one schema, so a corpus can be
asked which of them it holds.

## Grounding

- Entry point: `crates/medulla-h-sparql/src/rdf/dispatch.rs:29` holds the `CrossSourceQuestion` arm the new method sits beside.
- Caller: `crates/medulla-h-sparql/src/cross_source_question.rs:182` (`handle`) is the handler the research handler is modelled on.
- Data store: `crates/medulla-graph-core/src/graph/schema_sources.rs:1769` loads the supply-chain module the research entry sits beside.
- Reused types: `crates/medulla-source-types/src/supply_chain_report.rs:186` (`SourceUsed`) and `:265` (`ReportAbstention`).
- Source selection: `crates/medulla-virtual-graph/src/source_selection.rs:675` (`select_sources_with`).
- Existing code vocabulary: `crates/medulla-epistemic/src/evidence.rs:90` (`ResearchVerdict`, `MEDULLA-LEAN-JUSTIFICATION-R006`).
- Existing rows: `MEDULLA-DECISION-ENGINE-R652.10`, `MEDULLA-DECISION-ENGINE-R652.11`, `MEDULLA-DECISION-ENGINE-R652.13`, `MEDULLA-SRC-AUTH-R003.4`, `MEDULLA-CQ-XSRC-R006`.
- Cross-repo row: `ARBORA-FLEET-R052.6` (the served intent door).

## Assumptions

- A-1: The claims path serves claims, evidence and receipts. Status: resolved-by-fact `MEDULLA-DECISION-ENGINE-R652.13`. Decision: a build that does not serve it yields the `EngineUnavailable` abstention of `MEDULLA-CQ-RESEARCH-R004`.
- A-2: Authority seed rows take effect only after approval. Status: resolved-by-fact `MEDULLA-SRC-AUTH-R003.4`. Decision: the seed attaches through the operator path.
- A-3: Arbora serves the intent door and medulla supplies the method. Status: resolved-by-fact `ARBORA-FLEET-R052.6`. Decision: `MEDULLA-CQ-RESEARCH-R010` holds only the engine side.

## Gap sweep

- crud: MEDULLA-CQ-RESEARCH-R001.2
- consumers: MEDULLA-CQ-RESEARCH-R010
- config: n/a: the rows add no knob
- docs: n/a: the spec, plan and quickstart document the questions
- observability: n/a: the served method reuses the existing request tracing
- security-privacy: MEDULLA-CQ-RESEARCH-R009
- performance: n/a: the questions reuse the existing query budget
- deploy: n/a: the rows add no service
- non-goals: n/a: document ingestion belongs to `MEDULLA-CQ-DOC`, and claim promotion to the decision engine

## Contradictions

- same-repo: C-1 below
- cross-repo-index: none found with `pipelines-hook spec-id-index`
- constitution: none found
- ecosystem-boundaries: none found; arbora serves the door and medulla answers the question
- C-1: `MEDULLA-CQ-RESEARCH-R001.1` adds the ontology class `:EvidenceStatus` with five statuses, while `crates/medulla-epistemic/src/evidence.rs:90` already holds the `ResearchVerdict` enum of `MEDULLA-LEAN-JUSTIFICATION-R006` with the same five plus two more. One concept has two names. Resolution: open; the owner picks the canonical vocabulary before `R001.1` lands.

## Alternatives

- Free-text statuses. Rejected: a closed set lets the shapes refuse an unknown status at admission.
- A second receipt store for the machine-checked question. Rejected: `MEDULLA-CQ-RESEARCH-R008` projects the served `ProvenClaims` read.
- Silent omission of unavailable rows. Rejected: every missing thing is a typed abstention.

## Review

- Author: the research competency authoring agent
- Reviewer: pending
