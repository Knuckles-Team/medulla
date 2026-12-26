# Seam: heal execution approval

Provider: medulla MEDULLA-ORCH-VOCAB-R821.4
Provider: medulla MEDULLA-ORCH-VOCAB-R821.6
Provider: arbora ARBORA-OPS-R070.9
Consumer: arbora ARBORA-OPS-R070.8
Consumer: medulla MEDULLA-DECISION-ENGINE-R704.8

## Wire shape

The governed action of `MEDULLA-ORCH-VOCAB-R821` is the only record of an approval. `MEDULLA-DECISION-ENGINE-R704.8` reads it in the engine's own store. The host gives the declared effect class of each operation (`ARBORA-OPS-R070.9`), sends `begin` before the call and reports the result. An irreversible step (delete, prune, wipe, remove data, revoke, overwrite without a backup, or anything that moves money) always needs its own approved action. A recoverable step (restart, stop and start, reboot, scale, reload, reopen a tunnel) is approved by reference inside an `AutoRunnable` playbook whose approval names that operation, the target scope and a run limit; outside such a playbook people approve its action. An undeclared operation is irreversible. The engine never approves by itself.

## Refusal codes

`APPROVAL_REQUIRED` when a step that needs an approved action has none for this run; `PLAYBOOK_SCOPE_EXCEEDED` when a run would pass the approved limit; `PLAYBOOK_EVALUATE_ONLY` (`MEDULLA-DECISION-ENGINE-R704.4`) keeps the untested-playbook refusal.

## Authoritative types

The action is `MEDULLA-ORCH-VOCAB-R821.4`; the playbook and its test binding are `MEDULLA-DECISION-ENGINE-R704.1` and `MEDULLA-DECISION-ENGINE-R704.7`.

## Test vectors

`crates/medulla-handler-decide-served-stat-tests/src/decide/stat_tests/playbook_triage_tests.rs::a_tested_approved_playbook_runs_and_a_destructive_step_needs_an_approved_action` proves the split; the host proves its side in its own served suite.
