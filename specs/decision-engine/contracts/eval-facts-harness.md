# Contract — eval facts and the in-run harness

Provider: medulla MEDULLA-DECISION-ENGINE-R904
Provider: medulla MEDULLA-DECISION-ENGINE-R904.1
Provider: medulla MEDULLA-DECISION-ENGINE-R904.2
Provider: medulla MEDULLA-DECISION-ENGINE-R904.3
Provider: medulla MEDULLA-DECISION-ENGINE-R904.4
Provider: medulla MEDULLA-DECISION-ENGINE-R904.6
Consumer: meristem MERISTEM-RUN-R021

Medulla stores the evaluation facts: curated golden datasets, per-task sample facts, disagreement
records, cost and latency facts, drift alerts. Meristem's in-run harness replays trajectories against
a frozen dataset, runs fault-injected tool calls and multi-turn drivers in its sandbox, and reports
step grades and run outcomes. The harness applies the dataset and the scoring facts; it decides
nothing and stores no fact of its own. Meristem calls medulla only through the served `DecisionEval`
operations; medulla never calls meristem.

## Wire shape

The harness reads a dataset through `DecisionEval` op `DatasetRead` (answer: dataset id, size,
per-stratum counts, contamination verdict, seed) and submits suite runs through the `skill_eval`
family ops of MEDULLA-DECISION-ENGINE-R711.7 with `scoring` and `samples_k`. It sends step grades
and run outcomes as case results keyed by case digest; the engine stores one sample fact per
(case, sample) and answers per-task pass@k. A disagreement the harness surfaces carries the case
digest, the grader ids and each verdict; the engine stores the record and the harness reads the
queue through `DisagreementList`.

## Refusal codes

`EVAL_DATASET_WINDOW_EMPTY`, `EVAL_DATASET_PII_REFUSED`, `EVAL_DATASET_CONTAMINATED`,
`EVAL_SAMPLES_K_OUT_OF_RANGE`, `JUDGE_NOT_CALIBRATED`, `DISAGREEMENT_UNKNOWN`,
`DISAGREEMENT_ALREADY_RESOLVED`, `EVAL_COST_WINDOW_EMPTY` and `ACCESS_DENIED`, each naming the
operation that refused. A harness request that names no verified tenant refuses `ACCESS_DENIED`
before any kernel runs.

## Authoritative types

The dataset, sample-fact, disagreement, cost-fact and drift-alert types live in
`crates/medulla-decision-policy-types/src/eval_facts.rs` and the kernels in
`crates/medulla-decision-stats-records/src/decision/` (rows MEDULLA-DECISION-ENGINE-R904.1 to
R904.5). The request and answer types mirror into `medulla/generated/models.py`; the harness reads
them through the generated client.

## Test vectors

`crates/medulla-h-decide-served-tests/src/decide/stat_tests/eval_dataset_tests.rs::a_curation_submit_stores_a_scoped_dataset_and_refuses_a_pii_candidate`
(medulla, planned) and `tests/decide/test_eval_facts_served.py::test_the_eval_facts_journey_curates_scores_flags_and_alerts`
(medulla, planned) hold the served vectors; the harness-side replay vectors land with
MERISTEM-RUN-R021.
