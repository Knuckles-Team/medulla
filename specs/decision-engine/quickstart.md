# MEDULLA-DECISION-ENGINE — Quickstart

The shortest served proof of the decision ladder drives one question per resolution kind through the production dispatch.

## Scenario

1. Start the served harness of `crates/medulla-handler-decide`, which builds a tenant, a principal and a candidate set.
2. Send one `Decide` or `AgentAssemble` request for each kind: constraint, entailment, optimization, statistical and abstention.
3. Read the sealed record of each answer and check its `ResolutionKind`, its `EvidenceClass` and its premises.

## Commands

Run the proof for `MEDULLA-DECISION-ENGINE-R001`:

```text
cargo test -p medulla-handler-decide every_resolution_kind_is_reachable_through_production_dispatch
```

Run the served Python tests of the family:

```text
uv run pytest tests/decide -k served
```

Contradiction closing and episode provenance (R700.8, R700.9, R155.8):

```text
cargo test -p medulla --features server,security --test memory_temporal_served
## Series forecasts

Run the served forecast journey. It builds a synthetic seasonal series at run time, ingests backtest records for the baselines and a pretrained model, and asks `Decide` with `forecast_model`:

```text
uv run pytest tests/forecast -k served
```

## Comparison and evolution

Compare one repository with three subjects, then run one evolution period:

```text
uv run pytest tests/decide/test_comparison_served.py tests/decide/test_evolution_served.py
```
