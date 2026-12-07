# MEDULLA-LEAN-JUSTIFICATION test-spec

Test contract for the rows of `MEDULLA-LEAN-JUSTIFICATION`. Positive,
negative, integration, and quality proof. Each test names its row and the
acceptance scenario it proves.

## Positive

- **T-001** (`R001`): a known decidable claim (finite integer arithmetic)
  checks through the Lean adapter and returns `ProofCheck{checked: true}` with
  the theorem digest and toolchain digest bound. Proves US1 scenario 1.
- **T-002** (`R002`, `R003`): a decidable claim justified through
  `Method::JustifyClaim`, then read `WITH PROOF`, returns a proof whose
  premises and generation match the recorded R006 proof; `EpistemicStatus`
  reports `PROVEN`. Proves US1 scenarios 1–2.
- **T-003** (`R005`): a pack with one valid proof payload imports; the valid
  justification is recorded and served. Proves US1 scenario 1 (import path).

## Negative

- **T-004** (`R001`): registering a second `ProverBackend` adapter is a
  build-time refusal. Proves edge case "two backends are never registered".
- **T-005** (`R002`): a testimony record and an empirical measurement claim
  both refuse `CLAIM_NOT_DECIDABLE`; their evidence classes are unchanged.
  Proves US2 scenario 1.
- **T-006** (`R004`): exhausting `reasoning.prover_max_steps` returns
  `PROVER_BUDGET_EXCEEDED` with a partial proof, never a silent full proof;
  the claim's evidence class is unchanged. Proves US2 scenario 2.
- **T-007** (`R001`): a missing or digest-mismatched toolchain refuses
  `PROVER_UNAVAILABLE`; prior justification state is served unchanged. Proves
  US3 scenario 2.
- **T-008** (`R003`, `R005`): a `sorry`-marked or digest-mismatched proof is
  refused at import and at read; no served surface reports it proven. Proves
  edge case "sorry-marked proof" and US2 scenario 3.
- **T-009** (`R003`): a stale-generation read refuses `PROOF_GENERATION_STALE`
  and does not silently drop the claim to unproven. Proves edge case "stale
  generation".

## Integration

- **T-010** (`R001`–`R006`, L4 journey): import a research pack whose claims
  mix decidable arithmetic, testimony, and empirical measurements; justify;
  read `WITH PROOF` and `EpistemicStatus`; assert the decidable claims are
  `PROVEN`, the testimony/empirical claims keep their classes, and tenant
  isolation holds across two tenants. Proves US1 scenarios 1–3 and US2
  scenario 1 end to end.
- **T-011** (`R006`, `MEDULLA-DECISION-ENGINE-R034`): a `PROVEN` result
  contradicting a stored belief records the proof as evidence and yields a
  retraction proposal only; no automatic retraction without the separate
  authorization step. Proves US3 scenario 1.

## Quality and release proof

- **Q-001** (`SC-002`): no-duplicate-authority check — one prover port, one
  adapter, one proof shape (R006), one budget counter family (R001/R003), one
  retraction authority (R034).
- **Q-002** (`SC-001`): the three bound tests (T-002, T-005, T-006) pass.
- **Q-003** (`SC-003`): T-008 passes — no sorry-marked or mismatched proof is
  ever served proven.
- **Q-004**: repo gates green (build, clippy, test suite, CCCC/jscpd where
  applicable); no private document or local workspace path is required to
  build or verify.

## Coverage map

| Row | Positive | Negative | Integration | Quality |
|---|---|---|---|---|
| R001 | T-001 | T-004, T-007 | T-010 | Q-001 |
| R002 | T-002 | T-005 | T-010 | Q-002 |
| R003 | T-002 | T-008, T-009 | T-010 | Q-001, Q-003 |
| R004 | — | T-006 | T-010 | Q-002 |
| R005 | T-003 | T-008 | T-010 | Q-001 |
| R006 | — | — | T-011 | Q-001 |
