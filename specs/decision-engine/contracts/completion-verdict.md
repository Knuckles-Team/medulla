# Seam: completion verdict with required evidence

Provider: medulla MEDULLA-DECISION-ENGINE-R121.101
Provider: medulla MEDULLA-DECISION-ENGINE-R121.101.3
Provider: medulla MEDULLA-DECISION-ENGINE-R653.9
Consumer: medulla MEDULLA-DECISION-ENGINE-R121.101

## Wire shape

The harness sends one `Decide` of kind `completion_verdict` with the criteria, their evidence digests and the verifier run id through the engine decision port. Medulla answers one of `green`, `local_fix`, `parent_required`, `external_block`, `unassessed`, the failed criteria, `claimed_but_missing`, the repeat count and, at the repeat limit, a missing-rule gap draft that the harness files through the `Loops` write.

## Refusal codes

`COMPLETION_NO_EVIDENCE`, `COMPLETION_DEFERRED_UNNAMED`, `COMPLETION_EVIDENCE_DIGEST_INVALID` and `SENDBACK_LOOP_DETECTED` from the decision family; `GAP_RULE_REQUIRED` and `GAP_RULE_UNEXPECTED` from the loop engine.

## Authoritative types

`CompletionFacts`, `CompletionVerdict` and `Verdict` in `crates/medulla-decision-statistical-types/src/decision/completion_verdict.rs`; `Gap` and `LoopOp` in `crates/medulla-decision-policy-types/src/loops.rs`.

## Test vectors

The served tests named by `MEDULLA-DECISION-ENGINE-R121.101.6` and `MEDULLA-DECISION-ENGINE-R653.9` are the vectors; the consumer proves its side against the same request and response types.
