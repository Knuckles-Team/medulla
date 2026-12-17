# Seam: forecast record ingest

Provider: medulla MEDULLA-DECISION-ENGINE-R910.8
Consumer: data-science-mcp CONN-DATA-SCIENCE-MCP-R004

## Wire shape

The connector maps each result of the tool `forecast` to one `ForecastRecord` and sends it through `Method::SourceIngest`. The record holds the series, the cut-off, the last input time, the step, the horizon, the quantile levels and values, the model id, the weights digest, the licence class and id, the provenance and the origin (`live` or `backtest`). A backtest sends one record per origin. Row `MEDULLA-DECISION-ENGINE-R910.8` wires this seam to the connector row `CONN-DATA-SCIENCE-MCP-R004`.

## Refusal codes

`FORECAST_RECORD_INVALID` names a non-monotone quantile row, a bad level list or a malformed digest. `FORECAST_LOOKAHEAD` names an input that ends after the cut-off. The connector reports a refused record and never retries it unchanged.

## Authoritative types

`ForecastRecord` in `crates/medulla-types/src/series_forecast.rs` (new).

## Test vectors

The tests named by `MEDULLA-DECISION-ENGINE-R910.1` and `MEDULLA-DECISION-ENGINE-R910.8` hold the vectors.
