# MEDULLA-DECISION-ENGINE — Data model

This file describes the entities of the refusal taxonomy that `MEDULLA-DECISION-ENGINE-R010.100` adds, and the record that every decision seals.

## Entities

### RefusalCode

- Fields: one stable upper-snake string per variant.
- Owner: `crates/medulla-decision-types/src/decision/record/outcome.rs`.
- Rule: a code is unique across all families, and the unit test `codes_are_unique_and_stable` proves it.

### AbstainReason

- Fields: one variant per decision outcome that withholds an answer, each with its `RefusalCode`.
- Relation: a sealed `DecisionRecord` stores at most one `AbstainReason`.
- Family refusals convert into it through `From`; no family defines a parallel wire enum.

### DecisionError

- Fields: one variant per request refusal, each with its `RefusalCode`.
- Relation: it leaves through `DecisionErrorCode` and never enters a sealed record.

### Shared codes

- New file: `crates/medulla-decision-statistical-types/src/decision/codes.rs`.
- It holds the request codes that more than one family uses, declared once.

### DecisionRecord

- Fields: request digest, visible candidate facts with provenance, ontology, policy, catalog and head digests, quantized feature matrix when used, solver identity, eliminated constraints, derivations, `ResolutionKind`, `EvidenceClass`, result and record digest.
- Owner: `crates/medulla-decision-types/src/decision/record.rs`.
- Relation: a committed record is stored as the component `decision:<digest>`.

### FactPair and ContradictionCandidate

- Fields: `FactPair { subject, predicate, left, right }` with `left` and `right` as `FactEdgeRef { source_id, target_id, relationship }`; `ContradictionCandidate { pair_id, fact_pair, left_id, right_id, signals, verification }`.
- Owner: `crates/medulla-decision-statistical-types/src/belief_revision.rs` (`MEDULLA-DECISION-ENGINE-R700.9`).
- Rule: `pair_id` is a digest of the two ids, so one pair has one record; `verification` is `unverified` until a caller verdict is cited.

### EpisodeKind and ProducedEdge

- Fields: `EpisodeKind` is `conversation`, `document`, `event` or `structured`; `ProducedEdge { episode_id, target_id, evidence, provenance }`.
- Owner: `crates/medulla-work-types/src/memory.rs` (`MEDULLA-DECISION-ENGINE-R155.8`).
- Rule: the digest of a conversation episode does not change; a fact has one `PRODUCED` edge per episode that produced it.
## State machine: AlertCase

Row: `MEDULLA-DECISION-ENGINE-R911.1`. One record follows one root cause key from the first event to a recorded outcome.

| From | Event | To |
|---|---|---|
| Received | dedupe_hit | Suppressed |
| Received | rate_limit | Suppressed |
| Received | admit | Open |
| Received | timeout | Escalated |
| Open | begin_investigation | Investigating |
| Open | resolve_signal | Resolved |
| Open | timeout | Escalated |
| Open | attach | Open |
| Investigating | evidence_complete | Proposed |
| Investigating | escalate | Escalated |
| Investigating | resolve_signal | Resolved |
| Investigating | timeout | Escalated |
| Investigating | attach | Investigating |
| Proposed | auto_approve | Remediating |
| Proposed | request_approval | AwaitingApproval |
| Proposed | resolve_signal | Resolved |
| Proposed | timeout | Escalated |
| Proposed | attach | Proposed |
| AwaitingApproval | approve | Remediating |
| AwaitingApproval | deny | Escalated |
| AwaitingApproval | escalate | Escalated |
| AwaitingApproval | resolve_signal | Resolved |
| AwaitingApproval | timeout | Escalated |
| AwaitingApproval | attach | AwaitingApproval |
| Remediating | remediation_ok | Verifying |
| Remediating | remediation_failed | Escalated |
| Remediating | rollback | Reverting |
| Remediating | timeout | Escalated |
| Remediating | attach | Remediating |
| Verifying | verify_ok | Resolved |
| Verifying | verify_failed | Escalated |
| Verifying | rollback | Reverting |
| Verifying | timeout | Escalated |
| Verifying | attach | Verifying |
| Reverting | revert_ok | Escalated |
| Reverting | revert_failed | Escalated |
| Reverting | timeout | Escalated |
| Reverting | attach | Reverting |
| Resolved | reopen | Open |
| Resolved | close_case | Closed |
| Resolved | timeout | Closed |
| Escalated | acknowledge | Escalated |
| Escalated | raise_level | Escalated |
| Escalated | resolve_signal | Resolved |
| Escalated | close_case | Closed |
| Escalated | age_out | Closed |
| Escalated | attach | Escalated |
| Escalated | offer_to_owner | AwaitingOwner |
| AwaitingOwner | owner_yes | Remediating |
| AwaitingOwner | owner_no | OwnerDeclined |
| AwaitingOwner | timeout | Escalated |
| AwaitingOwner | attach | AwaitingOwner |
| AwaitingOwner | resolve_signal | Resolved |
| OwnerDeclined | timeout | Escalated |
| OwnerDeclined | attach | OwnerDeclined |
| OwnerDeclined | close_case | Closed |
| OwnerDeclined | resolve_signal | Resolved |

Initial: `Received`.

Terminal: `Suppressed`, `Closed`.

Refusal: `CASE_TRANSITION_REFUSED`, naming the machine, the state and the event.

Illegal pairs: every pair of the 14 states and 28 events that the table does not list. That is 335 of 392 pairs. For example `Closed` accepts no event, `Suppressed` accepts no event, and `Remediating` refuses `approve`.

Guards: `dedupe_key_live` on `dedupe_hit`; `rate_budget` on `rate_limit`; `evidence_complete` on `evidence_complete`; `low_risk_declared` on `auto_approve`; `approver_distinct` on `approve`; `after_deadline` on `timeout`; `reversible_declared`, `revert_approved` (a valid unspent proof read live) and `revision_matches` (live revision equals the recorded post-heal revision) on `rollback`; `playbook_matched` on `request_approval` and `auto_approve`; `resolve_corroborated` on `resolve_signal`; `within_reopen_window` and `reopen_budget` on `reopen`; `closer_authorized` on `close_case`; `ack_within_bound` on `acknowledge`; `verify_window_clear` on `verify_ok`; `page_once_per_root_cause` on `raise_level`.

Edge effects: edge `resolve_signal` withdraws a previewed governed action and revokes an approved one that has not begun, in the same batch. Every edge into `Closed` writes one `AlertOutcome`. Edge `attach` stores the event and raises `max_severity` when the event is higher.

Deadlines: every non-terminal state has a deadline (`MEDULLA-DECISION-ENGINE-R911.7`). Edge `timeout` takes `Resolved` to `Closed` and every other live state to `Escalated`. Edge `age_out` ends `Escalated` 24 hours after the case opened or after its last state change, whichever is later. Event `attach`, `acknowledge` and `raise_level` do not restart the clock. Edge `reopen` refuses `CASE_REOPEN_EXHAUSTED` once the reopen count reaches `case.reopen_max`. The edge and event counts do not change.

### AlertCase

- Row: `MEDULLA-DECISION-ENGINE-R911.6`.
- Fields: case id, tenant, root cause key, state, level (0 to 2), `max_severity`, last notification time, `acked_until`, cumulative ack seconds, lease holder, lease expiry, state deadline, time of the last state change, reopen count, fingerprint and `starts_at` of the opening event, playbook id and revision, target id, action id, revert action id, and the post-heal revision the heal recorded.
- Relation: `evidenceOf` links fleet events to the case incident; one case per live root cause key.
- Lookup: `case_exists_nonterminal` (`MEDULLA-DECISION-ENGINE-R911.8`) reads this record and returns the case id, state and lease holder; it writes nothing.

### HealTarget

- Row: `MEDULLA-DECISION-ENGINE-R704.17`.
- Fields: target id, workload reference, host machine key, `data_bearing`, owner role.
- Source: the host inventory records ingested under `MEDULLA-MACHINE-R006`.

### AlertOutcome

- Fields: tenant, case id, root cause key, playbook id and revision, target id, three durations in seconds, action taken, approval basis, verified flag, false-positive flag.
- The durations are time to detect, time to triage and time to resolve.
- Relation: one node per closed case, created once by case id, by the engine alone (`MEDULLA-DECISION-ENGINE-R911.4`).
## Long-run supervision records

### RunStallFacts and RunStallVerdict

- Fields: run id, last act time, last commit time, consecutive failed calls, now, suspended interval, hold flag; verdict, cause, idle time and the limits used.
- Owner: `crates/medulla-decision-statistical-types/src/decision/run_governance.rs`.
- Relation: advisory answer to `Decide` kind `run_stall`; stored only when the host commits it through `DecisionLog`.

### ReviewDueFacts and ReviewDueVerdict

- Fields: plan digest, cleared steps, steps left, cleared count at the last review, horizon-closed flag, asked flag; due flag, reasons, next review count.
- Owner: `crates/medulla-decision-program-types/src/decision/task_plan/horizon.rs`.

### CompletionFacts and CompletionVerdict

- Fields: run id, step id, plan digest, verifier run id, criteria with evidence digests and input digests, deferred items; verdict, per-criterion state and reason, claimed-but-missing list, finding digest, candidate digest, repeat count, optional rule-gap draft.
- Owner: `crates/medulla-decision-statistical-types/src/decision/completion_verdict.rs` (new).
- Relation: committed as a decision record with one premise per criterion, evidence entry and the verifier; a rule-gap draft becomes a `Gap` of kind `missing_rule` in the loop engine.
### ForecastRecord

- Fields: `series_id`, `series_kind` (`domain`, `step_ms`, `seasonal_period`), `cutoff_ms`, `input_end_ms`, `step_ms`, `horizon_steps`, `quantile_levels`, `quantiles`, `model_id`, `weights_digest`, `licence_class`, `licence_id`, `provenance`, `origin`.
- Owner: `crates/medulla-types/src/series_forecast.rs` (new).
- Relation: linked to its series by `FORECAST_OF`. A resolved record has one `ForecastScore` (pinball loss per level, coverage, scaled error, digest of the actual values read).
- Secret-bearing fields: none. The weights digest names a file and holds no key.

## State machine: forecast-record

- Initial: Issued.
- Terminal: Resolved, Expired.
- Refusal: FORECAST_RECORD_INVALID for a record that fails its shape at entry. `TransitionRefused` for any pair outside the table.
- Illegal pairs: Resolved to Issued, Expired to Resolved, Resolved to Expired, Expired to Issued.

| From | Event | To |
|---|---|---|
| Issued | actuals_complete | Resolved |
| Issued | grace_lapsed | Expired |

## Comparison records (R707.7)

### Comparison, ComparisonSubject and ComparisonFinding

`Comparison` holds `comparison_id`, `subjects`, `levels`, `level_states`, `state`, `revision`, `opened_ms`, `sealed_ms`, `predecessor`, `matrix`, `changes`, `gaps` and `schema_revision`. A subject holds `subject_id`, `role`, `kind`, `revision`, `licence` and `codebase`. A finding holds `finding_id`, `level`, `subject_id`, `capability`, `claim`, `value` with its unit, `source` and `label`. A gap holds its capability, its `absorption` verdict, the notice text it needs, the decision and the proposal id. Edges: `hasFinding` from the comparison to each finding, `aboutSubject` from a finding to its subject and `supersedes` from a comparison to its predecessor. `Comparison` and `ComparisonFinding` extend the core information record class.

## State machine: comparison

Owner: `ComparisonState::apply` in new `crates/medulla-decision-statistical-types/src/decision/comparison.rs` (MEDULLA-DECISION-ENGINE-R707.7.2). Stored field: `state` of the `Comparison` node.

| From | Event | To |
|---|---|---|
| Collecting | Seal | Sealed |
| Collecting | Abandon | Abandoned |
| Sealed | Review | Reviewed |
| Sealed | Supersede | Superseded |
| Reviewed | Supersede | Superseded |

Initial: Collecting (set by `Open`)
Terminal: Superseded, Abandoned
Refusal: TRANSITION_REFUSED
Illegal pairs: the 15 pairs Collecting+Review, Collecting+Supersede, Sealed+Seal, Sealed+Abandon, Reviewed+Seal, Reviewed+Review, Reviewed+Abandon, Superseded+Seal, Superseded+Review, Superseded+Supersede, Superseded+Abandon, Abandoned+Seal, Abandoned+Review, Abandoned+Supersede, Abandoned+Abandon

`Add` writes findings and moves no state. It is legal in Collecting only, and it refuses `TRANSITION_REFUSED` in every other state.

## Evolution records (R817.4 to R817.12)

- `SignalReading`: `signal`, `value`, `unit`, `record_ids` (at most 200) and `total`. It is computed on read and never stored.
- `RankedCause`: `change`, `score_ppm`, `worse_runs`, `better_runs` and `trace_ids` (at most 20). It lives in the decision record of the question.
- `MeasuredGain`: `baseline_receipt`, `candidate_receipt`, `held_out_digest`, `lower_bound_ppm` and `gate_verdicts`. It is a field of the revision row.
- `VetoRecord`: `proposal_id`, `kind`, `subject`, `content_digest`, `reason_class`, `reason_digest` and `at_ms`. It is a feedback event.
- `CapabilityBrief`: `schema_version`, `system`, `operations`, `record_classes`, `use_cases` and `gap_ids`.
- `EvolutionReport`: node `evolution-report:<tenant>:<period start>` with `applied`, `vetoed`, `open`, `reverted`, `signals` and `schema_version`.

A proposal keeps the revision stages of R805. No new proposal machine exists. An ontology draft follows the machine of `MEDULLA-DATAPLAT-VOCAB-R009.5`.
