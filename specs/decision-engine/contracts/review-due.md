# Seam: review due for a long plan

Provider: medulla MEDULLA-DECISION-ENGINE-R134.11.1
Consumer: arbora ARBORA-HARNESS-PLUGINS-R019

## Wire shape

The host sends one `Decide` of kind `review_due` with the plan digest, the cleared and remaining step counts, the count at the last review, whether a horizon just closed and whether a review was asked for. Medulla answers whether a review is due, the reasons (`asked`, `count`, `phase`) and the count at which the next count-based review falls.

## Refusal codes

`REVIEW_FACTS_INCOHERENT` for a last-review count above the cleared count or a malformed plan digest.

## Authoritative types

`ReviewDueFacts` and `ReviewDueVerdict` in `crates/medulla-decision-task-plan-types/src/decision/task_plan/horizon.rs`.

## Test vectors

The served test named by `MEDULLA-DECISION-ENGINE-R134.11.1` is the vector; the consumer proves its side against the same request and response types.
