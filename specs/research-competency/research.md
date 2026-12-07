# MEDULLA-CQ-RESEARCH research

## Grounding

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

## Assumptions

- The claims path (`Method::Claims`) lands claims, evidence and receipts per
  `MEDULLA-DECISION-ENGINE-R652`; a deployed build that does not serve it is handled by the
  `EngineUnavailable` abstention of `MEDULLA-CQ-RESEARCH-R004`.
- Authority seed rows attach through the operator path and are effective only after approval
  (`MEDULLA-SRC-AUTH-R003.4`).
- The served intent door belongs to Arbora (`ARBORA-FLEET-R052.6`); this repository supplies
  the engine method.

## Gap sweep

- Swept 2026-12-06 against the repository specs: no existing row owns the research-evidence
  status vocabulary, the claim-discipline shapes or these five questions; the search is
  recorded in `spec.md`.
- Overlap with `MEDULLA-CQ-DOC` (document ingestion) stops at the admission boundary: this
  family consumes admitted facts and never splits or ingests documents.
- Overlap with `MEDULLA-DECISION-ENGINE-R652` stops at the claims and receipt boundary: this
  family reads claims and receipts through the served path and stores no second copy.
- Overlap with `MEDULLA-SRC-AUTH` stops at the authority vocabulary: the seed rows here name
  connected sources but define no new authority semantics.

## Public references

- Quantum energy teleportation as the validated vacuum-extraction anchor: Ikeda,
  arXiv:2505.04689; arXiv:2409.03973.
- Conservation-ledger discipline and machine-checkable proofs: `MEDULLA-DECISION-ENGINE`
  rows R652.10–R652.14 (this repository).
- Report and abstention pattern: `MEDULLA-CQ-XSRC` rows R006 and R008 (this repository).
