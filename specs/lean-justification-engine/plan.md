# MEDULLA-LEAN-JUSTIFICATION plan

Phases follow the spec standard. Reuse inventory first: the engine already owns
the proof contract (R006), the served proof surface (R068), the derivation
budget (R001/R003), the epistemic layer (claims/evidence/tms), and the
retraction authority (R034). This spec adds one justification source, not a
second reasoning stack.

## Phase 1 — backend port and dispatch (R001, R002)

1. New crate `crates/medulla-prover`:
   - `src/port.rs`: `ProverBackend` trait; `ProofCheck`, `ProverRefusal` types;
     a registry that accepts exactly one adapter (second registration is a
     build-time refusal).
   - `src/lean_adapter.rs`: Lean 4 adapter. Batched kernel invocation through
     the elan toolchain (`leanprover/lean4:stable`), pinned by digest; missing
     or mismatched toolchain refuses `PROVER_UNAVAILABLE`.
   - `src/dispatch.rs`: pure decidability dispatch. Decidable formalized
     content → backend; testimony/empirical/unformalized content →
     `CLAIM_NOT_DECIDABLE` with the evidence class unchanged.
2. Error codes `CLAIM_NOT_DECIDABLE`, `PROVER_BUDGET_EXCEEDED`,
   `PROVER_UNAVAILABLE`, `PROOF_DIGEST_MISMATCH` register in
   `crates/medulla-capabilities/src/error_routing.rs` (recipe of
   MEDULLA-FEDERATED-QUERY-R650.3).
3. Knob `reasoning.prover_max_steps` in
   `crates/medulla-work-types/src/scheduler_config.rs`, metered through the
   existing `StepMeter` family (no second counter).

## Phase 2 — proof binding and served surfaces (R003, R004)

4. Bind checked proofs to claims as R006 `Proof{premises, generation,
   rule_digests}`: premises = theorem-statement digest + toolchain digest;
   generation = serving generation. Record the `PROVEN` justification class in
   the epistemic layer (one added evidence-class variant; no parallel type).
5. Serve through the existing surfaces only: `WITH PROOF` (R068) and
   `EpistemicStatus`. A stale generation refuses `PROOF_GENERATION_STALE`; a
   `sorry`-marked or digest-mismatched proof is refused, never served proven.
6. Budget/failure: exhaustion → `PROVER_BUDGET_EXCEEDED` + partial proof;
   crash/timeout → `PROVER_UNAVAILABLE`; prior justification state is served
   unchanged on backend failure.

## Phase 3 — pack import and verdict mapping (R005, R006)

7. `ConnectorPack.Import` accepts proof payloads as typed individuals
   (claim IRI, theorem digest, toolchain digest, artifact reference); digests
   verified at import through the R001 backend; mismatch refuses the payload
   with `PROOF_DIGEST_MISMATCH`.
8. Total, additive verdict-to-evidence-class mapping in
   `crates/medulla-epistemic/src/evidence.rs`: every research verdict maps to
   exactly one class; `PROVEN` only by verified proof; testimony/empirical/
   contested never upgraded; missing proof never downgrades. Contradiction
   with a stored belief → evidence + proposal only (R034 authority).

## Decisions

- **D1 — one port, one adapter.** A second prover is out of scope; the
  registry makes it a build-time refusal. (KISS; no-duplicate-authority.)
- **D2 — reuse, do not re-specify.** The proof shape (R006), the served
  surface (R068), the budget (R001/R003), and the retraction authority (R034)
  are cited, not re-implemented.
- **D3 — open-world verdicts.** `PROVEN` is additive; absence of a proof is
  never refutation. This keeps testimony and empirical claims out of the
  prover path and keeps the ontology's open-world discipline.
- **D4 — fail closed.** Every failure path (budget, toolchain, digest,
  `sorry`) returns a typed refusal and serves prior state; no silent full
  proof ever exists.

## Interfaces

- Served: `Method::JustifyClaim` (new arm beside the R608 reasoning methods);
  `WITH PROOF` and `EpistemicStatus` unchanged in shape.
- Consumed: `Proof`/`UqlRowProof` (R006/R068), `DerivationBudget`/`StepMeter`
  (R001/R003), `ConnectorPack.Import` (MEDULLA-TYPED-PACKS), epistemic
  claims/evidence/tms, retraction authority (R034).
- External prerequisite: elan + Lean 4 toolchain, pinned by digest.

## Non-goals

New query languages; automatic retraction; a second prover; natural-language
claim extraction as authority (a natural-language statement yields a previewed
formalization candidate; only a reviewed, backend-admitted formalization is
decided).
