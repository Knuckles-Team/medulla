# Seam: forecast sample ingest and the probabilistic-input gate

Provider: medulla MEDULLA-FINANCE-PRIMITIVES-R902
Consumer: scion-sdk SCION-FINANCE-SOURCES-R901

## Wire shape

The connector's provider output arrives through `Method::SourceIngest` and is stored as a
`ForecastSample` with `probabilistic = true`, whatever the payload says:
`ForecastSample::from_source` validates the mapped record and
`source_ingestion.rs::mapped_properties` stores it from the typed sample. Readback
preserves the flag, the seed and the controls. A stored `ForecastSample` revision never
enters a deterministic kernel: `FinancePositionSize.series_revision` and a backtest
draft's `BacktestRunDraft::data_revisions[].source_revision` are checked
router-side by `finance_forecast_gate::refuse_probabilistic_input` before the pure
finance arm, so a revision naming a visible stored `ForecastSample` is refused before
any kernel runs; a revision that is not a stored node or not visible passes. A forecast
may still enter the decision engine as `Claim` evidence with the premise
`forecast:seed=<n>`.

## Refusal codes

`PROBABILISTIC_INPUT_REFUSED` — the `SizingError::ProbabilisticInput` variant, rendered
`INVALID_ARGUMENT: <code>` — for a sizing or backtest input that names a stored
`ForecastSample`. `FORECAST_SAMPLE_INVALID` for an ingest record mapped to
`ForecastSample` that `ForecastSample::from_source` refuses.

## Authoritative types

`ForecastSample { series_id, model_revision, seed, temperature, top_p, sample_count,
values, probabilistic: bool }` in `crates/medulla-types/src/finance_forecast.rs`; the
gate in `crates/medulla-handler-graph/src/graph_ops/finance_forecast_gate.rs`;
`SizingError::ProbabilisticInput` in `crates/medulla-finance-quant/src/sizing.rs`; the
class and datatype properties in `crates/medulla-core/ontology/finance-v1.ttl`.

## Test vectors

`tests/finance_served_sizing.rs::probabilistic_forecast_is_refused_as_kernel_input`
(L3) ingests a sample through `SourceIngest`, reads it back with the flag and asserts
the refusal.
