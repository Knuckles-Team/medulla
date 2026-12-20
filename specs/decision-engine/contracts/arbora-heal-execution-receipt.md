# Seam: heal execution approval receipt

Provider: arbora ARBORA-OPS-R070
Provider: arbora ARBORA-OPS-R070.8
Provider: arbora ARBORA-OPS-R070.9
Consumer: medulla MEDULLA-DECISION-ENGINE-R704.8

## Wire shape

The host serves one confirmation-receipt operation per proposed write (the order-proposal confirmation pattern of `ARBORA-OPS-R070`, generalized to any operation). `MEDULLA-DECISION-ENGINE-R704.8` reads the receipt state when a step executes. An irreversible step (delete, prune, wipe, remove data, revoke, overwrite without a backup, or anything that moves money) always needs a per-run receipt. A recoverable step (restart, stop and start, reboot, scale, reload, reopen a tunnel) needs none inside an `AutoRunnable` playbook whose approval names that operation, the target scope and a run limit; outside such a playbook it needs a receipt. The effect class comes from the served operation, and an undeclared operation is irreversible. The engine never mints a receipt.

## Refusal codes

`APPROVAL_REQUIRED` when a step that needs a receipt has none; `PLAYBOOK_SCOPE_EXCEEDED` when a run would pass the approved limit; `PLAYBOOK_EVALUATE_ONLY` (`MEDULLA-DECISION-ENGINE-R704.4`) keeps the untested-playbook refusal.

## Authoritative types

The receipt is the host's confirmation record; the playbook and its test binding are `MEDULLA-DECISION-ENGINE-R704.1` and `MEDULLA-DECISION-ENGINE-R704.7`.

## Test vectors

`crates/medulla-h-decide-served-tests/src/decide/stat_tests/playbook_triage_tests.rs::a_tested_playbook_executes_only_with_a_receipt` proves the split; the host proves its receipt operation in its own served suite.
