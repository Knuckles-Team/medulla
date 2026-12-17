# Seam: heal execution approval receipt

Provider: arbora ARBORA-OPS-R070
Provider: arbora ARBORA-OPS-R070.1
Consumer: medulla MEDULLA-DECISION-ENGINE-R704.8

## Wire shape

The host serves one confirmation-receipt operation per proposed write (the order-proposal confirmation pattern of `ARBORA-OPS-R070`, generalized to any operation). `MEDULLA-DECISION-ENGINE-R704.8` reads the receipt state when a destructive step of a tested, approved playbook executes: with a per-run receipt the step executes; without one the step stays a proposal. Non-destructive steps of such a playbook need no per-run receipt. The engine never mints a receipt.

## Refusal codes

`APPROVAL_REQUIRED` when a write step has no receipt; `PLAYBOOK_EVALUATE_ONLY` (`MEDULLA-DECISION-ENGINE-R704.4`) keeps the untested-playbook refusal.

## Authoritative types

The receipt is the host's confirmation record; the playbook and its test binding are `MEDULLA-DECISION-ENGINE-R704.1` and `MEDULLA-DECISION-ENGINE-R704.7`.

## Test vectors

`crates/medulla-h-decide-served-tests/src/decide/stat_tests/playbook_triage_tests.rs::a_tested_playbook_executes_only_with_a_receipt` proves the split; the host proves its receipt operation in its own served suite.
