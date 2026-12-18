# Seam contract: bound virtual graph registration

Provider: medulla MEDULLA-UNIFIED-DATA-PLANE-R940
Consumer: medulla MEDULLA-UNIFIED-DATA-PLANE-R940

## Wire shape

`RegisterGraphView { name, view: GraphView, mapping, tables, sources: [ViewSource { name, dsn, table, auth_ref }], graph }`. `graph` names the stored graph whose reads include the view. `dsn` carries no password; `auth_ref` is an `env://NAME` locator whose value is `user:password`. Arbora reaches the method through its generated `eg.cluster.RegisterGraphView` operation (verb `manage`, scope `federation:admin`) and adds no handler.

## Refusal codes

- `INVALID_ARGUMENT`: a `dsn` holds a password, or `auth_ref` is not a locator.
- `GRAPH_NOT_FOUND`: `graph` names no graph the caller may write.
- `GRAPH_VIEW_DIGEST_MISMATCH`: `view.mapping_digest` is not the SHA-256 of `mapping`.
- `SOURCE_UNAVAILABLE`: at read time the locator does not resolve or the source cannot be reached.
- `QUERY_BUDGET_EXCEEDED`: a read would build more virtual triples than `MEDULLA_BOUND_VIEW_MAX_TRIPLES`.

## Authoritative types

`GraphView` and `ViewSource` in `crates/medulla-catalog-source-types/src/virtual_graph_view.rs`; `Method::RegisterGraphView` in `crates/medulla-protocol-types/src/protocol/method/method_05.rs`.

## Test vectors

`tests/fixtures/reasoning/allergen_food.r2rml.ttl` and `allergen_food.sql` (planned, `MEDULLA-CQ-XSRC-R051.1`).
