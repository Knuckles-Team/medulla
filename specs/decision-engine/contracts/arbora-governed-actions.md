# Seam: governed heal actions and alert case driving

Provider: medulla MEDULLA-DECISION-ENGINE-R704.12
Provider: medulla MEDULLA-DECISION-ENGINE-R704.14
Provider: medulla MEDULLA-DECISION-ENGINE-R704.16
Provider: medulla MEDULLA-DECISION-ENGINE-R704.18
Provider: medulla MEDULLA-DECISION-ENGINE-R911.3
Consumer: medulla MEDULLA-DECISION-ENGINE-R704.12

## Wire shape

Medulla holds the governed action record of kind `playbook.heal` and the declaration kind `playbook.declare`. Arbora registers both kinds through its governed action surface, carries each proposal, approval and `begin`, and reports `finish_ok` or `finish_err`. Medulla decides each edge of the alert case. Arbora writes no incident, case or outcome record. The kind registration branch is `spec/governed-actions` in the arbora repository and the record branch of the same name in this repository. Neither is active on main, so the consumer row lands after the provider row.

## Refusal codes

Medulla refuses with `PLAYBOOK_EVALUATE_ONLY`, `CASE_APPROVAL_REQUIRED`, `SELF_APPROVAL` and `CASE_TRANSITION_REFUSED`. A refusal changes no stored state.

## Authoritative types

`GovernedActionState` and `AlertCaseState` in `crates/medulla-types/src`.

## Test vectors

The served tests named by the provider rows are the vectors. Arbora proves its side against the same request and response types.
