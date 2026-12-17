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
