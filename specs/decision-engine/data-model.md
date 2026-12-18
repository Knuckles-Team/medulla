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

## State machine: AlertCase

Row: `MEDULLA-DECISION-ENGINE-R911.1`. One record follows one root cause key from the first event to a recorded outcome.

| From | Event | To |
|---|---|---|
| Received | dedupe_hit | Suppressed |
| Received | rate_limit | Suppressed |
| Received | admit | Open |
| Open | begin_investigation | Investigating |
| Investigating | evidence_complete | Proposed |
| Investigating | escalate | Escalated |
| Proposed | auto_approve | Remediating |
| Proposed | request_approval | AwaitingApproval |
| AwaitingApproval | approve | Remediating |
| AwaitingApproval | deny | Escalated |
| AwaitingApproval | escalate | Escalated |
| Remediating | remediation_ok | Verifying |
| Remediating | remediation_failed | Escalated |
| Verifying | verify_ok | Resolved |
| Verifying | verify_failed | Escalated |
| Open | resolve_signal | Resolved |
| Investigating | resolve_signal | Resolved |
| Proposed | resolve_signal | Resolved |
| AwaitingApproval | resolve_signal | Resolved |
| Escalated | resolve_signal | Resolved |
| Escalated | attach | Escalated |
| Resolved | close | Closed |

Initial: `Received`.

Terminal: `Suppressed`, `Closed`.

Refusal: `CASE_TRANSITION_REFUSED`, naming the machine, the state and the event.

Illegal pairs: every pair of the 11 states and 17 events that the table does not list. That is 165 of 187 pairs. For example `Closed` accepts no event, `Suppressed` accepts no event, and `Remediating` refuses `approve`.

Guards: `dedupe_key_live` on edge 1; `rate_budget` on edge 2; `evidence_complete` on `evidence_complete`; `low_risk_declared` on `auto_approve`; `approver_distinct` on `approve`; `before_deadline` on `escalate`; `verify_window_clear` on `verify_ok`; `page_once_per_root_cause` on `attach`.

### AlertOutcome

- Fields: case id, playbook id and revision, three durations in seconds, action taken, verified flag, false-positive flag.
- The durations are time to detect, time to triage and time to resolve.
- Relation: one node per closed case, created once by case id.
