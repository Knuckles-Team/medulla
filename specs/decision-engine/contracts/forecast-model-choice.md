# Seam: the choice of a forecasting model

Provider: medulla MEDULLA-DECISION-ENGINE-R910.5
Consumer: data-science-mcp CONN-DATA-SCIENCE-MCP-R013

## Wire shape

The connector sends `Method::Decide` with the question `forecast_model`. The request holds the graph, the series kind `{domain, step_ms, seasonal_period}` and the offered models, each `{model_id, weights_digest, licence_class}`. The answer is a ranked advisory with a resolution id. It lists only legal models. It never lists a pretrained model that has not beaten both baselines in its backtest. The seasonal naive baseline is the connector's fallback when the engine is absent, abstains or fails.

## Refusal codes

`FORECAST_LICENCE_REFUSED` names a model whose licence class the tenant use forbids. `FORECAST_MODEL_UNKNOWN` names an offered model with no weights digest. The connector treats an abstention as the seasonal naive baseline.

## Authoritative types

`QuestionKind::ForecastModel` in `crates/medulla-decision-policy-types/src/decision/statistical/forecast.rs` (new). The connector builder is `forecast_model_request` in `medulla/decision_client.py`.

## Test vectors

The served test named by `MEDULLA-DECISION-ENGINE-R910.9` holds the request and answer vectors. The connector proves its side against the same shapes.
