# MEDULLA-FEDERATED-QUERY — Data model

Governing plan: [plan.md](plan.md). The tables list the types this spec adds or extends. Each type lives in the crate that owns its layer.

## Wire and result types

| Type | File | Rows |
|---|---|---|
| `RoundRequest`, `RoundResult`, `RetrievalPremise`, `SelectionPart`, `HierarchyPart`, `ActivationBenchmark`, `InferenceCounts` | `crates/medulla-result-types/src/retrieval_round.rs` | `MEDULLA-FEDERATED-QUERY-R081.11`, `MEDULLA-FEDERATED-QUERY-R081.7.3`, `MEDULLA-FEDERATED-QUERY-R081.9.3` |
| `ChunkScorePair`, `SelectionPolicy`, `SelectionReceipt` | `crates/medulla-result-types/src/retrieval_verdict.rs` | `MEDULLA-FEDERATED-QUERY-R081.7.1` |
| `ArgumentMap`, `AifNode`, `AifEdge`, `DungProjection`, `ExtensionResult` | `crates/medulla-result-types/src/argument_map.rs` | `MEDULLA-FEDERATED-QUERY-R700.1`, `MEDULLA-FEDERATED-QUERY-R700.5` |
| `LiveArtifact`, `QuerySource`, `RefreshRecord` | `crates/medulla-source-types/src/live_artifact.rs` | `MEDULLA-FEDERATED-QUERY-R701.1` |
| `EvidenceGraph`, `SearchTask`, `RiskFinding`, `RiskReport` | `crates/medulla-work-types/src/search_task.rs` | `MEDULLA-FEDERATED-QUERY-R702.1` |
| `IntegrityShape`, `Severity`, `ShapeReport` | `crates/medulla-types/src/shape_report.rs` | `MEDULLA-FEDERATED-QUERY-R005.700` |
| `SourceQueryRequest`, `ApprovedSourceQuery` | `crates/medulla-result-types/src/source_query.rs` | `MEDULLA-FEDERATED-QUERY-R085.1` |
| `ApproveSourceQueryRequest`, `SourceQueryAdmission`, `SourceQueryApprovalGrant`, `SourceQueryApprovalIssued` | `crates/medulla-work-types-orchestration/src/source_query_approval.rs` (new) | `MEDULLA-FEDERATED-QUERY-R085.2` |
| `AdviceReceipt` | `crates/medulla-table-catalog/src/embedding_binding.rs` | `MEDULLA-FEDERATED-QUERY-R077.6.5` |
| `NearestProbe`, `NearestRanking` | `crates/medulla-table-store/src/tables/nearest.rs` (new) | `MEDULLA-FEDERATED-QUERY-R077.5` |
| `SchemaContext`, `NlPlanStep` | `crates/medulla-nlq/src/nl/context.rs` | `MEDULLA-FEDERATED-QUERY-R058.4.1` |

## Graph storage

| Label or edge | Properties | Rows |
|---|---|---|
| `AifNode` node, `AIF_EDGE` edge, `ArgumentMap` node | `aif_id`, `kind`, `text`, `edge_id` | `MEDULLA-FEDERATED-QUERY-R700.3` |
| `LiveArtifact` node, `LiveArtifactRefresh` node, `REFRESHED` edge | `version`, `started_at`, `ended_at`, `row_count`, `error`, `new_version` | `MEDULLA-FEDERATED-QUERY-R701.3`, `MEDULLA-FEDERATED-QUERY-R701.5` |
| `Community` node | `summary_id`, `summary_revision`, `entity_ids` | `MEDULLA-FEDERATED-QUERY-R081.9.3` |
| `SectionNode` node | `document_id`, `document_revision`, `parent_id`, `children`, `granularity`, `source_start`, `source_end`, `summary`, `source_digest`, `summary_digest` | `MEDULLA-FEDERATED-QUERY-R081.9.7.3` |
| `RetrievalFeedback` node | the fields of `crates/medulla-retrieval/src/feedback_boost.rs` | `MEDULLA-FEDERATED-QUERY-R705.3` |

## Reasoning over any data (R941 to R944)

- `EntailmentRegime` (`crates/medulla-query-types/src/entailment_regime.rs`, planned): `schema` (default) or `asserted`. Carried by `Sparql`, `SparqlVirtual`, `Uql` and `NlQueryExplain`.
- `EntailmentReport`: `regime`, `schema_digest` (optional), `freshness` (the materialization freshness). Returned beside rows.
- `ProofSource` (`crates/medulla-query-types/src/rdf_report.rs`): tagged `kind` = `connector_record { connector, stream, record_id, raw_sha256, node_id }` \| `virtual_row { view, mapping_digest, triples_map, table, key }` \| `stored { graph, node_id }` \| `core_vocabulary {}` (the class tree of the release, MEDULLA-FEDERATED-QUERY-R767; the only one built so far). Set on asserted proof leaves only.
- `RuleProofNode.source`, `SparqlWitnessTriple.source` and `SparqlWitnessTriple.derivation`: optional fields added to the existing proof types.
- `AnswerRecord` (memory only, `crates/medulla-handler-query/src/query/answer_store.rs`, planned): owner scope, graph, UQL, row ids, row proofs, graph version, schema digest, view digests, creation time. Bounded by time-to-live and capacity.
- `AnswerExplanation`: `row_id`, `uql`, `rules` (sorted distinct rule names), `sources` (distinct `ProofSource` in first-seen order), `proof`.
- Stored entailment properties: `inference_rule` and `inference_premises` on every derived type and link.

## Invariants

- Every type rejects unknown fields and non-finite numbers.
- A durable write goes through the mutation gateway as one atomic batch.
- No table is added outside the durable-table registry.
