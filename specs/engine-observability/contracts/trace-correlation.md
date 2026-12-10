# Seam contract: trace correlation

Governing spec: [spec.md](../spec.md).

Provider: medulla MEDULLA-OBSERVE-R002.2
Provider: medulla MEDULLA-OBSERVE-R002.5
Consumer: arbora ARBORA-HOST-R008.1007

## Provider

Repository: medulla. Rows: `MEDULLA-OBSERVE-R002.2` for the field, `MEDULLA-OBSERVE-R002.3` for the request span and `MEDULLA-OBSERVE-R002.5` for the client method.

## Consumer

Repository: arbora, row `ARBORA-HOST-R008.1007`. Its correlation context carries one run id across processes. It sends that id to the engine as a W3C `traceparent` on every engine call.

## Wire shape

| Carrier | Field | Rule |
|---|---|---|
| Native request | `Request.trace_id` | Optional text, at most 55 characters, format `00-<32 hex>-<16 hex>-<2 hex>`; outside the signed envelope; omitted when none |
| HTTP-shaped listener | header `traceparent` | Same value |

## Behavior

- The server refuses an empty value or a value over 55 characters. It parses any other value. A malformed value is dropped with a DEBUG line and the request runs.
- Every engine log line of the request shows `trace_id` and `request_id`. Every task the request spawns shows the same ids.
- The server generates its own `request_id` for each request. The caller does not choose it.
- The trace id carries no authority. The server never uses it for authorization or routing.

## Refusal codes

| Code | When |
|---|---|
| `INVALID_PARAMS` | `Request.trace_id` is empty or longer than 55 characters (`dispatch_with_context`) |

A value of valid length that does not parse is dropped, never refused. `ARBORA-OPS-R018` serves the introspection that shows the ids; arbora adds no handler for it.

## Authoritative types

- `Request.trace_id: Option<String>` and `TRACE_ID_MAX_LEN = 55` in `crates/medulla-protocol-types/src/protocol.rs`.
- `TraceContext { trace_id, parent, flags }`, `TraceContext::parse` and `trace_id_of` in `crates/medulla-observe/src/trace.rs`.

## Test vectors

| Input | Result |
|---|---|
| `00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-01` | Parses; the span shows trace id `4bf92f3577b34da6a3ce929d0e0e4736` |
| `not-a-traceparent` | Dropped; the span shows no trace id and the request runs |
| An uppercase hex trace id, or an all-zero trace id or parent | Dropped |
| An empty value, or a value over 55 characters | Refused `INVALID_PARAMS` |

The first three vectors are cases of `crates/medulla-observe/tests/trace_context.rs::traceparent_parses_and_malformed_is_dropped`. `dispatch_with_context` enforces the length refusal of the last vector.

## Version and compatibility

An old client omits the field. An old server ignores the field only if it tolerates unknown optional keys; this release adds the field on both sides, so the consumer sends it only to a server whose `Health` reports `readiness`.
