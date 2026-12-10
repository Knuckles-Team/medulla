# Seam: a named run plan is a decision the harness applies

Provider: medulla MEDULLA-DECISION-ENGINE-R903
Consumer: meristem MERISTEM-RUN-R019

## Wire shape

A run request names a plan in `metadata.run_plan`. The host's run decision provider (arbora `decide_run`) sends `Decide` with question `RunPlan` and param `run_plan` = `RunPlanQuestion{plan_name, agent, allowed_tools}`. Medulla answers `RunPlanAnswer{plan_name, revision, instructions, tool_names, model_id, max_steps}`, the newest catalog revision of the named plan with its tools cut to the allowed set. The host returns it as the run's `RunPlan`, and the harness applies it unchanged; the harness holds no plan catalog.

## Refusal codes

`RUN_PLAN_UNKNOWN` when the tenant's catalog holds no entry of that name; the host refuses the run before any model starts. Without a run decision provider, the harness itself refuses a named plan with `RunPlanUnavailable`.

## Authoritative types

`RunPlanQuestion` and `RunPlanAnswer` in `crates/medulla-decision-policy-types/src/decision/run_plan.rs`; `RunPlan` and `RunPlanUnavailable` in meristem `meristem/graph/state.py`.

## Test vectors

The served test named by `MEDULLA-DECISION-ENGINE-R903` is the provider vector; `tests/test_named_run_plan.py` in meristem holds the consumer vector.
