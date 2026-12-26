# Seam: the table digest of a span read

Provider: medulla MEDULLA-DECISION-ENGINE-R153.7
Consumer: arbora ARBORA-OPS-R868.1

## Wire shape

`ReadSpan` takes `document_id`, `revision`, `line_start`, `line_end` and the optional `toc_digest`. The answer is `ReadSpanResult`, which names the digest of the table it was read with.

## Refusal codes

- `TOC_DIGEST_STALE`: the given digest differs from the digest of the stored table. No text is read.

## Authoritative types

- `crates/medulla-protocol-types/src/protocol/method/method_11.rs`: `Method::ReadSpan`.
- `crates/medulla-decision-statistical-types/src/source_toc.rs`: `ReadSpanResult`.

## Test vectors

- `crates/medulla-handler-graph/src/graph_ops/read_span_tests.rs::a_stale_toc_digest_refuses_before_any_read` (planned).
