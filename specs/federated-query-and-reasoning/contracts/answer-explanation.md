# Seam contract: answer explanation by reference

Governing spec: [spec.md](../spec.md).

Provider: medulla MEDULLA-FEDERATED-QUERY-R944
Provider: medulla MEDULLA-FEDERATED-QUERY-R944.1
Provider: medulla MEDULLA-FEDERATED-QUERY-R944.3
Provider: medulla MEDULLA-FEDERATED-QUERY-R941
Provider: medulla MEDULLA-UNIFIED-DATA-PLANE-R940
Consumer: arbora ARBORA-OPS-R990
Consumer: arbora ARBORA-OPS-R991
Consumer: arbora ARBORA-OPS-R990.4
Consumer: arbora ARBORA-OPS-R991.1

## Provider

Repository: medulla. Rows `MEDULLA-FEDERATED-QUERY-R944` and its children, with the proof sources of `MEDULLA-FEDERATED-QUERY-R943.1` and the regime of `MEDULLA-FEDERATED-QUERY-R941.1`. Medulla answers the question over stored data and bound virtual graphs under the attached schema (`MEDULLA-FEDERATED-QUERY-R941`, `MEDULLA-UNIFIED-DATA-PLANE-R940`), retains the answer owner-scoped for a bounded time and explains one row on request.

## Consumer

Repository: arbora. `ARBORA-OPS-R991` binds `query.nl` to `NlQueryExplain` and returns `answer_ref` in the result and the envelope `meta`. `ARBORA-OPS-R990` serves `answer.explain` (verb `why`), which forwards `answer_ref` and `row` to `ExplainAnswer`. Arbora computes no explanation.

## Wire shape

| Method | Request | Answer |
|---|---|---|
| `NlQueryExplain` | `{ text, graph, history, entailment: "schema" \| "asserted" }` (`entailment` defaults to `schema`) | `NlQueryExplainResult { uql, rows: [(id, score \| null)], answer_ref, entailment: { regime, schema_digest, freshness }, steps, context_digest, planner_id, planner_revision, … }` |
| `ExplainAnswer` | `{ answer_ref: string, row: u32 }` | `AnswerExplanation { row_id, uql, rules: [string], sources: [ProofSource], proof: UqlRowProof }` |

`ProofSource` is tagged by `kind`: `connector_record { connector, stream, record_id, raw_sha256, node_id }`, `virtual_row { view, mapping_digest, triples_map, table, key }` or `stored { graph, node_id }`. Rule names are `rl:<OWL 2 RL rule id>:<n>` or `shacl:<shape IRI>:<n>`. No field is secret-bearing.

## Refusal codes

- `ANSWER_REF_EXPIRED`: the reference is unknown, expired, evicted or belongs to another owner scope; ask again.
- `ANSWER_REF_STALE`: the graph version, schema digest or a bound view digest changed since the answer; ask again.
- `INVALID_ARGUMENT`: `row` is at or past the row count.
- `QUERY_BUDGET_EXCEEDED`: the query-time entailment did not fit its bound; resubmit as analytical.
- `SCHEMA_INCONSISTENT`: the attached schema is inconsistent; the answer carries its premises.

## Authoritative types

`NlQueryExplainResult` and `AnswerExplanation` in `crates/medulla-query-types/src/nl_query.rs`; `ProofSource` in `crates/medulla-query-types/src/rdf_report.rs`; `Method::ExplainAnswer` in `crates/medulla-protocol-types/src/protocol/method/method_05.rs` (planned until `MEDULLA-FEDERATED-QUERY-R944.1` lands).

## Test vectors

`tests/fixtures/reasoning/question.json` (planned, `MEDULLA-CQ-XSRC-R051.1`) holds the question, the expected row, rule prefixes and sources both sides assert.
