# Seam: run stall verdict for a supervising host

Provider: medulla MEDULLA-DECISION-ENGINE-R133.9
Provider: medulla MEDULLA-DECISION-ENGINE-R133.9.3
Consumer: arbora ARBORA-A2A-R027
Consumer: arbora ARBORA-A2A-R027.2

## Wire shape

The host sends one `Decide` of kind `run_stall` with the facts `run_id`, `last_act_ms`, `last_commit_ms`, `consecutive_failed_calls`, `now_ms`, `suspend_gap_ms` and `hold_active`. Medulla answers `stalled`, `healthy` or `abstain` with its cause, the idle time and the limits it used. The answer is advisory: the host admits any stop.

## Refusal codes

`STALL_CLOCK_REGRESSED` for a clock that runs backwards; `PARAMETER_INVALID` for a missing or malformed fact. A refusal answers no verdict.

## Authoritative types

`RunStallFacts`, `RunStallVerdict`, `StallOutcome` and `StallCause` in `crates/medulla-decision-statistical-types/src/decision/run_governance.rs`.

## Test vectors

The served tests named by `MEDULLA-DECISION-ENGINE-R133.9.3` and `MEDULLA-DECISION-ENGINE-R133.9.5` are the vectors; the consumer proves its side against the same request and response types.
