# Seam: the record of a competency question run

Provider: medulla MEDULLA-CQ-XSRC-R060
Consumer: pipelines PIPE-PAGES-R118

## Wire shape

`competency-runs.json` holds `schema_version`, `as_of` and `records`. A record holds `question_id`, `commit`, `outcome` (`passed`, `failed` or `not_run`), `evidence_digest` and `finished_at`.

## Refusal codes

- `RUN_RECORD_INCOMPLETE`: the writer refuses a record with an empty field. A reader with no file shows the metric as not measured.

## Authoritative types

- `tests/support/competency_run_record.rs` (new): `CompetencyRunRecord`.

## Test vectors

- `tests/competency_run_record.rs::a_run_writes_one_record_with_outcome_and_digest` (planned).
