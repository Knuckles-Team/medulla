# Seam: KV block renditions and attention-guided promotion

Provider: medulla MEDULLA-DURABLE-KERNEL-R083.9
Consumer: scion-sdk SCION-CONNECTOR-CONTROL-R937

## Wire shape

Every request carries the bearer credential of the KV listener and the model identity headers `x-medulla-model-id` and `x-medulla-model-version`.

- `PUT /kv/<hash>` with `x-medulla-kv-precision: q8|k2v1-g128|raw` and `x-medulla-kv-session: <session>` stores one rendition. The body is the opaque rendition bytes, at most 64 MiB. The answer is 201 for a new rendition and 200 for a dedup hit. The consumer puts `q8` before `k2v1-g128`.
- `GET /kv/<hash>` with `x-medulla-kv-precision` returns the rendition bytes with 200. `HEAD /kv/<hash>` with the same header probes it.
- `POST /kv/attention/<session>` takes the JSON `{"model_id": str, "model_version": str, "step": u64, "capacity_blocks": u32, "resident": [hash], "blocks": [{"hash": str, "mass": f32}]}`. `blocks` lists every block of the session in token order. The answer is 200 with `{"step": u64, "promote": [hash], "demote": [hash]}`.
- `DELETE /kv/attention/<session>` ends the session and clears its tally with 204.

A session token is 1 to 128 characters of `[A-Za-z0-9._-]`. A block hash never contains `~`.

## Refusal codes

| Code | HTTP | Meaning |
|---|---|---|
| `KV_PRECISION_UNSUPPORTED` | 400 | The precision token is not `raw`, `q8` or `k2v1-g128`. |
| `KV_PRECISION_UNAVAILABLE` | 404 | The store holds no rendition of that precision for the hash. |
| `KV_PRECISION_BASE_MISSING` | 409 | A low-bit put arrived before the `q8` rendition of the same hash. |
| `KV_ATTENTION_REPORT_INVALID` | 400 | The report does not parse or breaks a bound. |
| `KV_ATTENTION_STEP_STALE` | 409 | The report step is lower than the last step of the session. |
| `KV_SESSION_BUDGET_EXCEEDED` | 507 | The put would pass `kvcache.session_max_bytes` for the session. |
| `KV_MODEL_VERSION_MISMATCH` | 409 | The block or session was stored under another model revision. |

The consumer treats a transport failure or a timeout as no plan and keeps its current promoted set.

## Authoritative types

`KvPrecision` in `crates/medulla-kvcache/src/precision.rs`; `AttentionReport`, `BlockMass`, `PromotionPlan` and `PromoteKnobs` in `crates/medulla-kvcache/src/promote.rs`; the refusal variants of `KvTierError` in `crates/medulla-kvcache/src/contract.rs`. The client methods are `RemoteKVConnector.put_rendition`, `get_rendition`, `report_attention` and `end_session` in `medulla/kvcache/connector.py`. The consumer side is `scion_sdk/inference_kv/` (SCION-CONNECTOR-CONTROL-R937).

## Test vectors

`tests/kvcache_http_served.rs::attention_report_promotes_q8_renditions_and_serves_each_precision` holds the served vector. `tests/test_kvcache_connector.py::test_session_promotion_flow_through_the_client` replays it through the client that the consumer imports.
