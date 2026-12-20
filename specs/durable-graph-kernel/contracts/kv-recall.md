# Seam: KV recall of cold history

Provider: medulla MEDULLA-DURABLE-KERNEL-R083.10
Consumer: scion-sdk SCION-CONNECTOR-CONTROL-R937

## Wire shape

Every request carries the bearer credential of the KV listener and the model identity headers `x-medulla-model-id` and `x-medulla-model-version`.

- `PUT /kv/recall/<hash>` with `x-medulla-data-version: <graph version>` stores the exact details of one block. The body is JSON `{"text": str, "digest": str}`, and the text is at most `kvcache.recall_max_bytes`. The answer is 201 for a new record and 200 for a replay of the same hash, version and digest.
- `GET /kv/recall/<hash>` with the same version header returns `{"text": str, "digest": str, "graph_version": u64}` with 200.
- `POST /kv/retire/<hash>` removes the block and every rendition from the block tiers and keeps the record. The answer is 204, and a second call answers 204.
- `GET /kv/<hash>` on a block the ladder no longer holds continues to the recall answer when a record exists.
- After a recall the consumer recomputes the cache entries from the text and puts the block with `x-medulla-rebuild-cost-ms`.

## Refusal codes

| Code | HTTP | Meaning |
|---|---|---|
| `KV_RECALL_INVALID` | 400 | The record text is empty, not UTF-8, over the size bound or does not match its digest. |
| `KV_RECALL_UNAVAILABLE` | 404 | The store holds no record for the hash. |
| `KV_RECALL_STALE` | 409 | The record was stored under another graph version than the request names. |
| `KV_RECALL_RECORD_REQUIRED` | 409 | A retire named a block with no stored record. |
| `KV_SESSION_BUDGET_EXCEEDED` | 507 | The put passes the session bound and no recallable block remains to retire. |
| `KV_MODEL_VERSION_MISMATCH` | 409 | The block was stored under another model revision. |

The consumer treats a transport failure or a timeout as no recall and keeps its current blocks.

## Authoritative types

`KvRecallRecord` in `crates/medulla-kvcache/src/recall.rs`; the refusal variants of `KvTierError` in `crates/medulla-kvcache/src/contract.rs`. The client methods are `RemoteKVConnector.put_recall`, `get_recall` and `retire` in `medulla/kvcache/connector.py`. The consumer side is `scion_sdk/inference_kv/` (SCION-CONNECTOR-CONTROL-R937).

## Test vectors

`tests/kvcache_http_served.rs::evicted_block_is_recalled_as_text_under_a_session_bound` holds the served vector. `tests/test_kvcache_connector.py::test_recall_flow_through_the_client` replays it through the client that the consumer imports.
