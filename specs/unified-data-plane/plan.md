# MEDULLA-UNIFIED-DATA-PLANE — Implementation plan

Governing spec: [spec.md](spec.md). Rows: [requirements.md](requirements.md). Tests: [test-spec.md](test-spec.md). Tasks: [tasks.md](tasks.md).

## Summary

Medulla attaches third-party databases and services through one owner-scoped source registry and answers questions over them without copying entity rows. Registration enters at `Method::RegisterForeignSource`. Reads enter at `Method::UnifiedQuery`, the SPARQL and openCypher methods and `Method::Sql`, and all of them reach one `foreign_scan` in `crates/medulla-federation`. Adapters supply connection, dialect rendering, catalog reading, type decoding and change capture. Approved R2RML or operation-bound mappings turn source rows into named virtual graphs. A change-captured copy is a derived read path chosen only when its watermark meets the request's freshness contract.

```text
arbora (admission, auth, principal) --> medulla dispatch
  RegisterForeignSource | UnifiedQuery | Sparql* | CypherQuery | Sql | SemanticIndex | analytics jobs
    registry (verify target, secret ref) > catalog graph (hash) > approved mapping
      > planner (capability-aware pushdown) > foreign_scan > source session (one snapshot)
      > fragment receipts (EXPLAIN, provenance) > residual local join
  adapters --> ChangeEnvelope --> cursor --> graph / search / vector / lake consumers
```

| Concern | Owning code | Contract |
|---|---|---|
| Source registry | `crates/medulla-server-ops/src/api/query_txn/foreign_catalog.rs` | One record per source; target verified before persistence; secrets by reference only. |
| Catalog and types | `crates/medulla-catalog-types`, `crates/medulla-types` | Typed, hashed, versioned catalog graph; closed `SourceCategory`; refusal codes. |
| Planning and scans | `crates/medulla-plan`, `crates/medulla-federation`, `crates/medulla-exec` | Capability-aware pushdown; explicit fallback; one snapshot per source per query. |
| Mappings | `crates/medulla-handler-sparql/src/rdf/obda.rs` | Approved R2RML or operation-bound mappings only. |
| Change capture | `crates/medulla-server-cdc`, `crates/medulla-stream` | `ChangeEnvelope`, per-subscription cursor, idempotent replay, incident authority. |
| Lake tier | `crates/medulla-lake`, `crates/medulla-server-lake` | Iceberg metadata and the authenticated REST catalog. |
| Analytics | `crates/medulla-handler-query`, `crates/medulla-server-graph` | Profile, quality, column lineage, usage and catalog search jobs. |

## Technical Context

- **Language/Version**: Rust 2021 edition on the pinned toolchain of `rust-toolchain.toml`; Python 3.14 (floor 3.12) for served tests.
- **Primary Dependencies**: The workspace crates of the Project Structure section, DataFusion providers for attached tables, `sqlx`, `tokio-postgres`, `tiberius` and the vendor or Arrow Flight SQL drivers of the dialect matrix.
- **Storage**: The durable kernel holds source records, mappings, catalog artifacts, capture cursors and accelerated copies. Attached application data stays in its source database.
- **Testing**: Rust unit tests per crate, served Rust tests under `tests/`, served Python tests under `tests/data_plane/`, `tests/federation/` and `tests/embedding/`, and containerized engine runs in the nightly conformance lane.
- **Target Platform**: Linux x86_64 and aarch64 hosts without AVX2 assumptions.
- **Project Type**: Library crates, handler crates and a server binary.
- **Performance Goals**: One snapshot per source per query with a 5000 ms replica lag bound; one connector query per web cache miss inside a 900 s time-to-live; 50 ms p99 enrichment overhead per 100 KiB page; 100,000 anomalies correlated in one pass. Each value is a starting default that a measurement on the reference host replaces.
- **Constraints**: Tenant filters survive every pushdown. Secrets and private application data never appear in EXPLAIN, logs, snapshots or fixtures. No capability is inferred from a dialect name. Each refusal has one stable code. No version suffix in a name.
- **Scale/Scope**: The leaf rows of `requirements.md`, spread over 7 user stories, 19 `FR-` labels and 12 `SC-` criteria.

## Constitution Check

- **R-I. The engine is native Rust and the only fact store**: pass. No external Redis, graph mirror or second database becomes a read-path authority.
- **R-II. Every wait has a deadline**: pass. Read-your-writes, statement execution, snapshot opening and connector calls each carry a timeout.
- **R-III. Every row sets budgets and names a benchmark**: pass. Hot-path rows name the served proof and the default budget.
- **R-IV. Crates are small, layered and cut over hard**: pass. Rows name the post-split crates; a lower layer never calls a higher one, and no handler crate calls a sibling handler crate.
- **Organization standards**: pass. Rows follow the spec standard and the ecosystem boundaries; connector, served-door and harness parts sit in their owners' specs and link by ID.

## Project Structure

```text
crates/medulla-server-ops/src/api/query_txn/    existing: foreign source catalog and registration
crates/medulla-server-router/src/dispatch/      existing: dispatch arms and request boundary
crates/medulla-server-graph/src/dispatch/       existing: graph pipeline dispatch and ingest arms
crates/medulla-handler-query/src/query/               existing: SQL, UnifiedQuery and openCypher handlers
crates/medulla-handler-sparql/src/rdf/                existing: OBDA rewriter and R2RML support
crates/medulla-federation/src/federation_opt/   existing: foreign_scan, session and fragment receipts
crates/medulla-exec/src/exec/                   existing: operator dispatch to the foreign scan
crates/medulla-plan/                            existing: ForeignSourceSpec and pushdown planning
crates/medulla-types/src/                       existing: typed models; new files marked in their rows
crates/medulla-catalog-types/src/               existing: AttachedCatalogGraph
crates/medulla-lake/ and crates/medulla-server-lake/  existing: metadata writer and Iceberg REST catalog
crates/medulla-stream/                          existing: incident authority and stream records
tests/data_plane/, tests/federation/            existing and new: served Python tests
```

New files that rows add are marked `new` in their own `Shape:` sentence.

## Phase 0: Research

Seven unknowns were resolved in [research.md](research.md):

- Is source registration synchronous, and how does a probe establish and detect a schema drift baseline?
- How does a web result row carry text columns, and how does the engine reach the connector tool behind it?
- Where do the catalog probe machine and the MySQL catalog reads live without a dependency cycle or a new locked dependency?
- Who writes column lineage edges, and which catalog does a derivation read?
- How is query log usage counted from cumulative and event logs, and in whose scope does it land (R764.7, R764.8)?
- How does a graph view compile when `medulla-cypher` cannot depend on `medulla-virtual-graph` (R038.6.2)?
- How does a named graph view reach the live sources of its mapping, and how is a projection table read (R038.6.3, R026.4)?

## Phase 1: Design

The rules below bind every row. The sections after them hold the detail.

1. **One registry (`MEDULLA-UNIFIED-DATA-PLANE-R002`).** SQL federation, OBDA and capture share one source identity. No second registration path exists.
2. **Entity rows stay at the source (`MEDULLA-UNIFIED-DATA-PLANE-R038`).** Metadata and hot subsets materialize; everything else reads live through approved mappings.
3. **Capabilities are declared, never inferred.** An adapter reports `unsupported` for capture or pushdown, and the planner and conformance runner read that state.
4. **One consistent snapshot per source per query (`MEDULLA-UNIFIED-DATA-PLANE-R038.3`).** A transactional source answers every fragment from one read-only transaction.
5. **Approval gates exposure.** A proposed mapping, rule or entity link exposes no data and asserts no edge until an operator approves it.
6. **Fallbacks are visible.** EXPLAIN names every fragment that ran locally and every fragment that read a copy.
7. **Integration-first proof.** A behavior row is VERIFIED only by a test that enters through the production dispatch with a tenant and principal context.
8. **Ownership.** A medulla row keeps the source, mapping, query and catalog side. Served operations, connectors and deployment parts live in the owner's spec and link by ID.

Data entities are in [data-model.md](data-model.md). The shortest served proof is in [quickstart.md](quickstart.md). Each seam to another repository has a document in `contracts/`.

### Pre-untangled design

One line per answer.

- **Owner.** Medulla. The source registry is `crates/medulla-server-ops/src/api/query_txn/foreign_catalog.rs`; planning is `crates/medulla-plan`; scans are `foreign_scan` in `crates/medulla-federation`; mappings are `crates/medulla-handler-sparql/src/rdf/obda.rs`; change capture is `crates/medulla-server-cdc`.
- **Cohesion.** SQL federation, OBDA and capture share one source identity and one source record, so they extend the one registry instead of each keeping its own.
- **Dependency direction.** Dispatch in `medulla-server-router` points down to the handler crates (`medulla-handler-query`, `medulla-handler-sparql`), which point down to `medulla-plan`, `medulla-federation` and `medulla-exec`, which point down to `medulla-catalog-types` and `medulla-types`. No handler crate calls a sibling handler crate.
- **Interface depth.** Registration enters at `Method::RegisterForeignSource`; reads enter at `Method::UnifiedQuery`, the SPARQL and openCypher methods and `Method::Sql`, and all reach the one `foreign_scan`. An adapter provides `connect`, `render`, `read_catalog`, `decode_types` and `capture` or an explicit no-capture result; rows add nothing beside them.
- **Special cases.** None per dialect in the planner: capabilities are declared by the adapter, never inferred from a dialect name, and a fallback is named in EXPLAIN.
- **State.** The source record and its held catalog live in the owner-scoped foreign catalog; probing follows `CatalogProbeMachine` in `crates/medulla-catalog-source-types/src/probe_machine.rs` (Registered, Probing, Baselined, Drifted, ProbeFailed); capture keeps a durable cursor per subscription. Entity rows stay at the source.
- **Environment.** Engine knobs are typed fields of `crates/medulla-server-request-context/src/knob_config.rs` (for example `federation.web_cache_ttl_s` and `foreign.mysql.pool_size`), read once at startup and bounds-checked. The fleet gateway address is `MEDULLA_CONNECTOR_GATEWAY_URL`, used only when no host connector port is registered. Secrets are references to the deployment's secret provider.

### Authority and reuse

Use the existing Medulla foreign catalog and `medulla-plan::ForeignSourceSpec`, the server OBDA rewriter and R2RML support, `CdcHub`/`ChangeEnvelope`, `medulla-lake`, DataFusion providers, `KvStore`/GraphCore, DepClock cache, pgwire/MySQL/MSSQL/RESP listeners, and Medulla's native backup. Extend the actual owners in place; retire superseded registration paths after migration. Reuse the Graft SDK connector contract and Arbora query surface, with no duplicate engine-side connector catalog. MEDULLA-DURABLE-KERNEL-R024 moves fan-out mirror behavior into Medulla before the registry folds it in. Credentials stay as references to the deployment's secret provider.

### Module ownership and request path

`crates/medulla-server-ops/src/api/query_txn/foreign_catalog.rs` is the server-side source-record boundary. `crates/medulla-plan` owns planning of bound foreign sources. `crates/medulla-handler-sparql/src/rdf/obda.rs` and `crates/medulla-virtual-graph/src/obda.rs` own virtual graph rewriting. `crates/medulla-server-cdc/src/cdc.rs` and `src/server/cdc_sink/` own change envelopes and sinks; `crates/medulla-lake` owns accelerated columnar copies. `crates/medulla-query/src/tables/` owns native user-table storage. Wire listeners authenticate and classify requests before planning. Keep one registry, one source ID and one policy path across these modules.

The request envelope carries tenant, actor, source grant, consistency mode, last committed source position (if any), timeout and trace ID. The server checks these before selecting a path. An attached table plan carries a bound source ID and catalog version, never a raw caller DSN. EXPLAIN can show route, pushdown fragments, source/copy position and fallback reason, with credentials and sensitive predicate values redacted. A prepared plan is invalidated on schema-version or grant change.

#### Source record and adapter interface

The durable record must contain `{source_id, tenant_id, owner_id, endpoint_binding, secret_ref, dialect, dialect_version, capabilities, allowed_catalog_scope, capture_config, current_catalog_version, status}`. Optional policies name acceleration, quotas, write-back and mirror targets. `endpoint_binding` is verified at registration and revalidated when a connection is created; DNS rebinding and private-address bypass are denied by outbound policy. Authorization is checked at registration, query planning and actual connection. Secrets are resolved only by the connection owner and never copied into a plan or trace.

An adapter provides `connect`, `render`, `read_catalog`, `decode_types`, and `capture` or an explicit no-capture result. Capability flags are versioned and testable: projection, predicate, limit, join, aggregate, order, transaction snapshot, and capture mode. The renderer quotes identifiers and binds values using the source dialect; it never concatenates user values into SQL. The catalog reader records stable object IDs, schema version, keys, FKs, indexes, views, enums, JSON shape and source provenance. Unknown types remain opaque typed values rather than silent text casts.

#### SQL destination fixture contract

The SQL registration fixtures for MEDULLA-UNIFIED-DATA-PLANE-R002.1 and the OBDA
constructor fixtures for MEDULLA-UNIFIED-DATA-PLANE-R002.2 explicitly allow
`127.0.0.1:5432` for positive cases and install an empty allowlist for refusals.
Loopback is not implicitly trusted. A restore-on-drop test guard holds the shared
crypto environment write lock, or a local lock when crypto is not compiled, for
both synchronous and asynchronous callers. The foreign-column owner/mapping
fixture uses this admitted numeric address so DNS failure cannot mask its refusal
assertions; those assertions run before any SQL connection.

OBDA constructor checks exercise destination validation only. They do not prove
R002.2's mixed allowed/disallowed `register_table_sources` batch acceptance;
that registry-level test remains required.

### Contracts and data flow

1. **Source registry.** A source record binds stable ID, tenant/owner, verified endpoint, secret reference, dialect and version, read and write capabilities, quota, mapping versions and capture position. Provisioning is an authenticated governed mutation. One registry identity is passed to OBDA, SQL federation, CDC and mirror sinks. Do not resolve arbitrary request-supplied DSNs. Revocation blocks new plans and drains active readers under an explicit policy.
2. **Adapter seam.** Each adapter implements connection, dialect SQL rendering, catalog extraction, type conversion, and capture or an explicit `unsupported` capability. Versioned capabilities drive planning and conformance. Postgres uses `pg_catalog` and `pgoutput`. MySQL and MariaDB use separate binlog/GTID fixtures. SQLite uses lock-safe read-only file access. MSSQL uses CDC/Change Tracking. ClickHouse and warehouses are federation-only unless a later approved contract adds capture. Oracle/Db2 use Debezium. Do not fabricate CDC from a periodic full scan.
3. **Schema intelligence.** Hash a typed catalog snapshot. Collect bounded, policy-gated column and JSON shape statistics. Infer unary/n-ary inclusion dependencies, functional dependencies and candidate keys with support counts, then use fixed-seed Leiden grouping. View definitions and captured joins can provide co-query edges. Deterministic name/type/value/structure matchers propose ontology mapping first. Optional model suggestions remain proposals and cannot approve or activate a mapping. Approved mappings become immutable versioned R2RML named graphs. DDL drift creates a new catalog version and suspends affected mappings pending review. `schema_context` reads the same graph and explains owner, joins, class and impact. Catalog artifacts without an OBDA or context consumer are not admitted.
4. **Queries.** The planner uses typed source values and capability-aware pushdown, including same-source joins/aggregates/order/limit. Fallback is explicit in EXPLAIN and retains tenant filters. The router compares freshness requirement, source position, copy position and latency policy before selecting native/live/accelerated. A bounded wait for the caller's last source commit is required for read-your-writes; timeout is a typed failure or policy-authorized live retry, never a silent stale result.
5. **Change path.** Adapters emit a source-keyed `ChangeEnvelope` carrying source position, transaction/order boundary, table/object ID, operation, before/after shape when available, schema version and event ID. The durable subscription cursor and idempotency key are committed with its consumer effects, or recovered by replay. Existing `CdcHub` fans into approved graph deltas, search/vector indexes, CEP/outbox and optional `medulla-lake` copies. Keyless updates, DDL changes, WAL/binlog retention and lag are explicit states with alerts. A snapshot/catch-up handshake prevents the gap between initial read and streaming. Mirrors are sink direction on the same registry and keep per-target cursor, replay and reconciliation; they never answer reads.
6. **Write path.** External mutation requires MEDULLA-DURABLE-KERNEL-R031 reservation, checked actor and target policy, idempotency and an approval receipt. Graft SDK/app API is used when application rules require it. Return an indeterminate outcome if the external effect may have succeeded but its acknowledgement/audit completion failed; reconcile before retrying.
7. **Native path dependency.** Before app admission, consume the `durable-graph-kernel` proof for point/KV routing, authz/audit parity, durability classes, hot/cold union, crash recovery and store choice. The pgrx companion remains a separate spike admitted only by ADR; this data-plane plan does not implement a second native store.

8. **Virtual-graph metadata.** Add `core:virtual-graph@1` and its shapes to the core ontology corpus. Extend the catalog reader so every source kind writes a hashed `MetadataContract`. Reuse the source registry identity and the R2RML mapping approval path. Add the acceleration policy fields to the source record. Copy no entity row outside that policy. (MEDULLA-UNIFIED-DATA-PLANE-R037, MEDULLA-UNIFIED-DATA-PLANE-R038)

### Delivery sequence

The dependency triggers in [tasks](tasks.md) control implementation. Begin with MEDULLA-UNIFIED-DATA-PLANE-R001 and the kernel-owned replay contract. Build the conformance harness before T1 adapters. Then catalog/mapping/query/capture and three app admissions. Add acceleration, router and write-back after durable positions and audit reservation. T2/T3 dialects follow T1 evidence. Gramps P0–P5 is isolated from production. P6 is a separate operator cutover. The kernel's bursty lane begins after MEDULLA-DURABLE-KERNEL-R016 and supplies MEDULLA-DURABLE-KERNEL-R042 benchmark evidence before this spec makes a comparative claim. Keep feature changes partitioned by actual owner files, not requirement IDs.

#### Dialect implementation matrix

| Tier | Dialect | Driver, catalog and capture contract |
|---|---|---|
| 1 | Postgres | `sqlx`/`tokio-postgres`, `pg_catalog`, `pgoutput`; preserve `jsonb`, arrays, enum and vector types. |
| 1 | MySQL and MariaDB | `sqlx mysql`, `information_schema`, row binlog plus GTID; separate conformance for both engines. |
| 2 | SQLite | Extend `medulla-sqlite-format` for `WITHOUT ROWID`, lock-safe read-only attach; WAL-frame tail only where safe, otherwise declared watermark polling. |
| 2 | SQL Server | `tiberius`, `sys.*` catalog, T-SQL `TOP` and `OFFSET/FETCH`, CDC or Change Tracking positions. |
| 2 | ClickHouse | HTTP/native query, `system.*` catalog, federation and acceleration; declare no native CDC. |
| 3 | Oracle and Db2 | Driver/ODBC query and catalog; Debezium bridge for change events. |
| 3 | MongoDB/DocumentDB | Native driver, bounded inferred document shape as catalog, change streams where supported. |
| 3 | Snowflake, BigQuery, DuckDB, Iceberg | Vendor query or Arrow Flight SQL where offered; federation-only, with Iceberg extending existing federation. |

#### Native transaction and storage dependency

`durable-graph-kernel` owns the mixed graph/table atomicity ADR, hot/cold union, storage-engine evaluation, native and RESP/SQL wire routing, durability classes, batch admission, plan cache and benchmark receipt. This spec consumes their exact-head crash, isolation, restore and performance results before admitting an application. External app data remains under its source database transaction; a Medulla CDC cursor is a derived read position, never a distributed-commit claim. The separate pgrx spike cannot become a parallel database authority by default.

### Design and quality constraints

- CCCC complexity, KISS file/symbol limits, jscpd and Dupehound duplicate gates, formatting, lint and hosted CI must be green on the exact proposed merge head. Record measured deltas and deleted/retired paths; do not add ratchets, suppressions, version-suffixed parallel implementations or a second source of truth.
- SQL semantics and types need differential tests against the real engine; planner pushdown must not bypass tenant filters. Secrets and private app data must not appear in EXPLAIN, logs, snapshots or fixtures.
- Preserve durable format and wire compatibility under the repository policy. New storage decisions require migration/rollback and crash recovery evidence. No benchmark claim follows merely from a structural simplification.
- Cross-repository changes follow the seams below; no owner repository duplicates another's runtime logic.

### Authenticated Iceberg catalog (R039)

Data flow: external engine token → `authorize_catalog_call` → tenant-scoped table list and load.
Attach point: `crates/medulla-lake/src/catalog.rs`, which documents a deny-all stub today. The first routing step is R039.3, locate and wire the listener.
Reuses the verified request envelope, tenant model and existing Iceberg metadata writer.
Decision: reuse the engine envelope. Rejected: a separate OAuth token store, which adds a second authority.
Lakekeeper-style external catalog interchange is not written here; the engine remains the catalog authority.

### Per-modality promotion gate (R040)

Data flow: served row write -> `semantic.index.source_dirty/v1` outbox record -> `AdmitSourceRecord` -> S6 activation -> `evaluate_promotion` -> `EmbeddingVersionStore::tag_batch` (`crates/medulla-ann/src/version.rs:129`) -> verdict node.

Types: `ModalityCheck`, `PromotionVerdict`, `PromotionBlocked`. Attach point: before `tag_batch`. Production caller: the Wiring row creates the call site in the re-embed worker. Failure behavior: a block keeps the prior version active and tags nothing.

Existing code: `crates/medulla-ann/src/version.rs:32`, `version.rs:54`, `version.rs:129`, `crates/medulla-ann/src/recall.rs:28`, `crates/medulla-table-catalog/src/embedding_binding.rs:526`, `crates/medulla-modality/src/lib.rs`. Reachable today: no; `EmbeddingVersionStore` has no production caller. Search terms used: embedder_digest, model_digest, promot, projector, modality, recall_at, retrieval_check.

Decision: gate on each modality separately, so an average cannot hide one regression. Rejected alternative: gate on mean recall, because it passes a candidate that breaks a single modality.

Cross-repository: none.


### Graph-backed projections (R026.4)

- Add the projection request/response to the existing approved R003/R005 mapping and query path. Pin mapping and graph revisions; preserve R026 P0–P5 phase evidence.
- Enforce read-only behavior for projections at the query boundary, including callers with a separate graph mutation grant.
- Route explicitly authorized mutation requests through the existing graph `MutationBatch` admission path from R035/R043.
- Served acceptance: read a mapped table through an approved, pinned mapping. Bind the response to schema and graph revisions.
- Deny each projected write for read-only and separately mutation-granted principals. Keep graph revision unchanged.
- Submit an authorized graph mutation through `MutationBatch`. Confirm the projection read reflects its committed revision.
- Also deny stale/unapproved mappings and unauthorized graph mutations.
- Open dependency: the source names no target application, full relational schema, or captured statement corpus. The R026 pilot owner must supply and approve those artifacts before application compatibility is accepted.
- Preserve MEDULLA-DURABLE-KERNEL-R035, MEDULLA-DURABLE-KERNEL-R043, MEDULLA-FEDERATED-QUERY-R080, MEDULLA-UNIFIED-DATA-PLANE-R026, MEDULLA-FEDERATED-QUERY-R080.1, MEDULLA-FEDERATED-QUERY-R080.2, MEDULLA-FEDERATED-QUERY-R080.3, MEDULLA-FEDERATED-QUERY-R080.4, MEDULLA-FEDERATED-QUERY-R080.5, MEDULLA-FEDERATED-QUERY-R080.6.

### Source categories: OLTP, metastore, search index, graph languages and the coverage matrix (R038.3 to R038.6, R022.4)

These rows extend the existing virtual-graph rollups. They add no second planner. Entity rows stay at the source (`MEDULLA-UNIFIED-DATA-PLANE-R038`). Mappings are R2RML-style (`MEDULLA-UNIFIED-DATA-PLANE-R005`). Pushdown reuses the federation optimizer (`MEDULLA-FEDERATED-QUERY-R038`, `MEDULLA-FEDERATED-QUERY-R041`). Connection protocols form the second axis in `MEDULLA-FEDERATED-QUERY-R073.2`.

Call path: served query -> planner -> `foreign_scan` (`crates/medulla-federation/src/federation_opt/run.rs:26`) -> source session -> pushed fragment -> local residual.

#### Source-category coverage matrix (R022.4)

| Category | Standard protocol or format | Pushdown | Mapping form | Hot-path proof | Residency |
|---|---|---|---|---|---|
| Relational SQL | SQL through ODBC or JDBC drivers | filter, projection, join, aggregate, limit, time range | R2RML | `MEDULLA-UNIFIED-DATA-PLANE-R006` differential test | virtual |
| PostgreSQL wire | PostgreSQL frontend/backend protocol 3.0 | filter, projection, join, aggregate, limit, time range | R2RML | `MEDULLA-UNIFIED-DATA-PLANE-R022.2` matrix runner | virtual |
| OLTP row store | SQL with snapshot isolation | filter, projection, join, aggregate, limit, time range | R2RML plus `SnapshotSemantics` | `MEDULLA-UNIFIED-DATA-PLANE-R038.3.6` | virtual |
| OLAP and columnar | SQL; Arrow Flight SQL | filter, projection, join, aggregate, limit, time range | R2RML | `MEDULLA-UNIFIED-DATA-PLANE-R020.2.2` | virtual |
| Time series | SQL with time-bucket aggregates | filter, projection, aggregate, limit, time range | R2RML with a time column | `MEDULLA-UNIFIED-DATA-PLANE-R022.2` matrix runner | virtual |
| Search index | HTTP JSON search query; vector nearest-neighbour query | filter, projection, limit, relevance top-k | document-id mapping plus score channel | `MEDULLA-UNIFIED-DATA-PLANE-R038.5.6` | virtual |
| Document store | JSON documents addressed by JSONPath | filter, projection, aggregate, limit | RML with JSONPath | `MEDULLA-UNIFIED-DATA-PLANE-R022.2` matrix runner | virtual |
| Web metasearch | MCP tool call | category, engine, limit, time range | `cv:SearchResult` with a cache | `MEDULLA-UNIFIED-DATA-PLANE-R038.7.6` | virtual, 900 s time-to-live |
| Key-value store | key lookup and batched key lookup | key filter, limit | key-template mapping | `MEDULLA-FEDERATED-QUERY-R052` | virtual |
| Data lake tables | Apache Iceberg REST catalog; Parquet, ORC, Avro | partition pruning, projection, limit, snapshot time range | R2RML | `MEDULLA-FEDERATED-QUERY-R051`; `MEDULLA-UNIFIED-DATA-PLANE-R038.4.6` | virtual |
| Hadoop-family catalog | Hive metastore Thrift protocol | filter by partition, projection | R2RML over the table schema | `MEDULLA-UNIFIED-DATA-PLANE-R038.4.6` | virtual |
| Spark-compatible engine | Spark Connect gRPC protocol; SQL | filter, projection, join, aggregate, limit, time range | R2RML | `MEDULLA-FEDERATED-QUERY-R053` | virtual |
| Arrow Flight SQL | Arrow Flight SQL | filter, projection, join, aggregate, limit, time range | R2RML | `MEDULLA-UNIFIED-DATA-PLANE-R020.2.2` | virtual |
| Property-graph source | openCypher; Gremlin | filter, projection, pattern join, aggregate, limit | label and type mapping | `MEDULLA-FEDERATED-QUERY-R053`; `MEDULLA-UNIFIED-DATA-PLANE-R038.6.6` | virtual |
| Object storage | HTTP object API with range reads | prefix filter, byte-range projection | file-format mapping | `MEDULLA-UNIFIED-DATA-PLANE-R038.4.6` | virtual |

Budgets: one snapshot per source per query and a 5000 ms replica lag bound. The statement timeout is 30 s, the path depth limit is 8, and catalog pages hold 1,000 tables. These are starting defaults. A measurement on this platform replaces them.

### Web metasearch sources (R038.7)

A web metasearch connector answers a pattern over web results at query time. The connector tools take query text, categories, engines, a language and a page. The engine maps each result to `cv:SearchResult` with URL, title, snippet, engine, rank and retrieval time.

Call path: served SPARQL or UQL -> planner -> `foreign_scan` (`run.rs:26`) -> `resolve_web` -> `web_scan` (`web.rs`) -> `FragmentCacheScope::get_or_fetch_web` (`cache.rs`) -> MCP operation of `MEDULLA-FEDERATED-QUERY-R073` through the connector port (`MEDULLA-UNIFIED-DATA-PLANE-R038.7.9`) -> typed rows with text columns (`MEDULLA-UNIFIED-DATA-PLANE-R038.7.8`).

The web rows keep the URL as the row id, the text columns in `TextChannels` and the numeric columns (`rank`, `retrieved_at`, `from_cache`, `truncated`) in the value channels. A source is a web source when the bound tool's port declares a web capability; the cache entry TTL comes from `federation.web_cache_ttl_s` through `SourceWatermark.entry_ttl_ms`, supplied by `fragment_sources` for each web source.

Selection: a harness that asks Arbora to search the web receives the search tools through `MEDULLA-DECISION-ENGINE-R176` and `ARBORA-FLEET-R037`. Online refresh of embeddings over these results belongs to the adaptive-embeddings rows. They reference `MEDULLA-UNIFIED-DATA-PLANE-R038.7`.

Budget: a 900 s default time-to-live and one connector query per cache miss. These are starting defaults. A measurement on this platform replaces them.

### Web page ingest (R022.4.1, R038.7.7, R651.7)

Search results stay virtual. A web metasearch pattern returns a `WebCandidateSet` with query provenance (`MEDULLA-UNIFIED-DATA-PLANE-R038.7.7`). The engine stores no result row. The fetch selection of `MEDULLA-DECISION-ENGINE-R802` chooses the pages to fetch.

A fetched page is the only web content that the engine stores. It enters as one Document through `SourceIngest` (`MEDULLA-UNIFIED-DATA-PLANE-R651.7`). The source connector is `webarchiver`; `archivebox` is the secondary backend. Both produce the same Document shape.

Call path: arbora `research.web` (`ARBORA-OPS-R067`) -> Graft SDK fetch through `webarchiver` or `archivebox` -> served `SourceIngest` (one Document) -> served `EnrichDocument` -> `crates/medulla-server-graph/src/dispatch/graph_pipeline/web_ingest.rs` -> one ChangeEnvelope through `ApplyChangeEnvelope`.

`EnrichDocument` chunks with `medulla_document::processing` (`MEDULLA-REPO-INGEST-R652`). It embeds through the configured `/v1/embeddings` wire endpoint (`MEDULLA_EMBEDDING_URL`, `_MODEL`, `_DIMS`, optional `_API_KEY`), or through the hash embedder, which it records as `embedder = hash`. The vectors use the `AddEmbedding` path, so `SemanticSearch` and hybrid retrieval find them. Extraction is `MEDULLA-INGEST-WORKER-R701` (`R651.7.7`). Citations are `MEDULLA-FEDERATED-QUERY-R653.7`. Refresh is `MEDULLA-DECISION-ENGINE-R174.9.7`.

Budget: 50 ms p99 enrichment overhead per 100 KiB page and 64 MiB peak memory. These are starting defaults. A measurement on this platform replaces them.

### Profiling, quality, column lineage and usage (R761 to R764)

R761 and R762 are two new `AnalyticsJob` kinds. Both push aggregates to attached sources through
R006 where the dialect allows it. R762 compiles graph rules to SHACL through `crates/medulla-shacl`.
Three consecutive failures of one rule open one incident through R760. R763 extends the dataset
lineage of R702 to columns by parsing SQL text with the shared planner parser. R764 counts asset
use from the query audit and fuses a capped usage prior into catalog search.

### Catalog probe (R014.2.2, R014.2.3)

Registration (`ForeignSourceCatalog::register`) writes the record with a fresh `ProbeRecord` in `Registered`. For a `mysql://` or `mariadb://` DSN the registration handler then spawns `run_catalog_probe`: `ProbeStarted`, `medulla_plan::mysql_catalog::read_catalog` (reads through `medulla_federation::mysql_introspect`), then `ProbeSucceeded`, `SchemaChanged` or `ProbeErrored`. The first success stores the schema digest (`AttachedCatalogGraph::content_hash`) as the baseline. `catalog_read` serves the graph for a `Baselined` source and refuses `SCHEMA_DRIFT` or `SOURCE_UNAVAILABLE` otherwise.

#### Usage from source query logs and the usage answer (R764.7, R764.8)

`SourceQueryLogIngest` is an analytics job kind. Its claim runs `run_query_log_ingest`
(`medulla-server-ops`), which reads the source log through `SourceQueryLog`, tallies reads, joins
and filters on the shared parser and appends `asset_usage.*` points. `Method::CatalogUsage` is a
read-only query-family method answered by `handle_usage` from those series; see research.md for
the cursor, scope-stamping and refusal decisions.

### Graph view compilation (MEDULLA-UNIFIED-DATA-PLANE-R038.6.2, R038.6.4)

`virtual_view.rs` compiles one `MATCH ... RETURN` to one SPARQL `SELECT`; refusals are `ViewRefusal` codes and run no source statement. Same-database joins push as one statement through `ObdaSource::scan_join`.

Projection read wiring (R026.4): `Method::ProjectionRead` is served by `handle_projection_read` in `crates/medulla-handler-query-sql/src/query/projection.rs` (types and pure evaluation in `crates/medulla-types/src/projection_read.rs`, codes `PROJECTION_MAPPING_UNAPPROVED`, `PROJECTION_MAPPING_STALE`, `PROJECTION_ACCESS_DENIED`, `PROJECTION_READ_ONLY` in `ServerErrorCode`). The pgwire session binds `medulla.mapping` through `WireSession::bind_mapping`; `refuse_projection_write` in `crates/medulla-wire-core/src/wire/projection.rs` refuses writes. Served tests: `tests/projection_read_served.rs`.

### Discovery at registration (R038.2.1)
`RegisterForeignSource` → `discover_source` (exhaustive `discoverer_for(SourceCategory)`) → catalog insert → `write_contract` (one durable `AddNode` of `vg:MetadataContract`). Live catalog read for PostgreSQL-wire and MySQL-family sources; declared-shape hash for the rest. See research.md.
Projection read wiring (R026.4): `Method::ProjectionRead` is served by `handle_projection_read` in `crates/medulla-handler-query-sql/src/query/projection.rs` (types and pure evaluation in `crates/medulla-types/src/projection_read.rs`, codes `PROJECTION_MAPPING_UNAPPROVED`, `PROJECTION_MAPPING_STALE`, `PROJECTION_ACCESS_DENIED`, `PROJECTION_READ_ONLY` in `ServerErrorCode`). The pgwire session binds `medulla.mapping` through `WireSession::bind_mapping`; `refuse_projection_write` in `crates/medulla-wire-core/src/wire/projection.rs` refuses writes. Served tests: `tests/projection_read_served.rs`.

### Profile and quality jobs (R761.3, R762.3)

- Decision: profile and quality jobs write their graph nodes in one engine-internal batch keyed by the job id (`data_plane_write.rs`), so a retried attempt replays instead of writing twice. Rejected: a seam call per node.
- Decision: incidents opened by a failing rule streak are correlated with `IncidentAuthority` and written in the job's own batch through the shared `medulla_stream::telemetry::incident_nodes` module (moved from the router so one shape serves both). Rejected: a `DecideApi` seam to `medulla-handler-decide`.
- Decision: the verified plain tenant and agent are stamped into the `JobKind` at submit (client values replaced), because the worker claim has no request carrier.
- Decision: R761.3 no longer depends on R803. R803.3 adds the sensitive scan to the profile executor; the old edge made a cycle.
- Decision: SQL-source datasets are named `<source>.<table>` and need named columns; native tables profile through DataFusion.
- Decision: rule and score node ids are tenant-private hashes; `QualityRulePut` stores the rule approved by the verified agent and resets its failure counter.
- Shape and freshness measurement (R762.9): a `graph:<label>` shape rule validates the label's nodes the job actor may read (`IsolationLayer::filter_view`, the served row predicate) against the composed GraphSchema shapes, projected under the shape IRI's namespace (no projection knob: the shape names its vocabulary); a freshness rule reads the lag of the tenant's durable change cursor for the target source (`TimestampMillis` only). Unmeasurable rules stay unscored with `QUALITY_MEASURE_UNAVAILABLE`. Why: one access-check path, the one cursor store, no second shapes source. `QualityEvaluate` stays `NON_ROW_SCOPED` at submit (submit reads no row); the worker never reads the raw core for a shape rule.
- WIRE-REGEN: `QualityRulePut`, the new `JobKind` variants and `QualityRuleReceipt` were hand-edited into `medulla/generated/models.py`; regenerate models and wire vectors.

### Decisions of the spec-gap pass (R765, R750, R710, R711, R038.2.2, R039.5, R768.2)

- R765: the catalog views stay credential-free by shape (five keys, no spec). The inline-secret refusal belongs to registration (R002.1). The probe word on the wire is the `ProbeState` enum in snake case, the same bytes as before. The five method vectors are added to `cluster.json` by hand in the digest form the in-process builder checks.
- R750: a run's audit record and tool calls are the `RunTrace` receipt that the terminal commit already writes. Conversation text is graph nodes, searched through `UnifiedQuery`. The redb audit tables, the in-memory `StepStore` and `Method::HistorySearch` would be a second store and a second search route with no client, so `R750.754` deletes `run_history.rs` and `R750.750` to `R750.753` are retired.
- R710 and R711: a stream page is a `Records` batch. `record_id` is `<partition>:<offset>`, and the checkpoint position maps each partition to its last offset. Checkpoint compare-and-set, commit-before-answer and replay are the existing `SourceIngest` behaviour. A refused page commits nothing, and the connector keeps its offsets, so there is no dead letter. `crates/medulla-durable/src/stream_adapter.rs` is deleted.
- R038.2.2: the acceleration policy rides on `RegisterForeignSource`, like `quota`, and is read through the resolved remote at `foreign_scan`. Until the replica store of R010 exists, every resolution runs `Live`, and the trace says so.
- R039.5: retired. Each of its claims is proven by existing L3 and L4 tests. Rows reaching the lake after a graph write are proven by `MEDULLA-FEDERATED-QUERY-R080.6`.
- R768.2: closed enums only where the module owns the code set. The TDS flag byte and the two pass-through HTTP codes are renamed (`status_flags`, `http_code`), not given an enum.

### Closed facts and verified entity pairs (R651.7.8, R030.13)

Pre-untangled design, one line per answer.

- Owner. Medulla. The closes are written by `crates/medulla-handler-ingest-repository/src/source_ingestion/facts.rs`, the node close by `crates/medulla-graph-core/src/graph/core_node_mutation.rs`, and the verifier port by `entity_resolve.rs`. The call to a model and coreference belong to scion-sdk (contract [scion-entity-verifier.md](contracts/scion-entity-verifier.md)).
- Cohesion. Closing a fact, its atom and its links changes for one reason, history, and lives in one function family; the verifier changes with the scoring bands and lives beside `PairScorer`.
- Dependency direction. The ingest crates call the graph core only through `Method` values; the verifier is a port that the server assembly implements from the decision log, so no ingest crate calls a decision handler.
- Interface depth. One new durable method, `InvalidateNode`, mirroring `InvalidateEdge`; no new method for the verifier.
- Special cases. None per source: every fact closes by the same rule and every band pair follows the same path.
- State. The node and edge blobs hold `valid_until` and `tx_to`; a pair holds no state of its own.
- Environment. Two knobs, `entity_link.verify_band_lo` and `entity_link.verify_band_hi`.

Choices made and the other design rejected:

- A close sets `valid_until` and `tx_to` on the blob. Rejected: a `status` property, because `AS OF TX` and the live-view rule read the two stamps and a status would need a second reader.
- A new method `InvalidateNode`. Rejected: an `AddNode` upsert with stamps, because the served write boundary refuses a caller that names `tx_to` (MEDULLA-DURABLE-KERNEL-R078.1).
- The live-view rule hides a closed node in the two label reads. Rejected: a hide in every read path in this row, because the kernel rows own the general `AS OF` rule and this row needs the label reads only.
- A verifier verdict arrives as a sealed decision record cited by id. Rejected: a verdict inline in the batch, because the engine could not tell a model answer from a forged one.

Order: R651.7.8, R030.13.

## Phase 2: Task approach

`tasks.md` holds one task per leaf row in table order, producer first. A model row precedes the rows that wire it. A row lands in one slice with its caller, so no type lands without a production caller. Adapter tasks of different dialects run in parallel after the conformance harness exists. Tasks that edit the shared `foreign_scan` path or the shared dispatch arms run in sequence.

## Complexity Tracking

none

## Build contract

- `cargo clippy --workspace --all-targets -- -D warnings` and `cargo fmt --check` pass for every touched crate.
- The architecture, complexity and duplication gates of `.config/pre-commit.yaml` pass with no baseline entry and no suppression.
- SQL semantics and types have differential tests against the real engine; pushdown never bypasses a tenant filter.
- Every hot-path row names a budget and a benchmark, per article R-III, and the default values of this plan are replaced by a measurement on the reference host.
- A public item in a data-plane crate has a non-test caller under a handler or server crate. `MEDULLA-CONTRACT-R055` gates this.
- Spec rows pass `spec-standard`, `plan-conformance` and `spec-decomposition` with zero findings.
- A comparative performance claim waits for the durable kernel's benchmark receipt (`MEDULLA-DURABLE-KERNEL-R042`).
- The rows R651.7.8 and R030.13 bind their numbers in `tests/data_plane/test_fact_reextraction_served.py`, `tests/data_plane/test_entity_resolution_accuracy_served.py` and `benches/resolve_mentions.rs`; the receipt `entity_resolution_2k` is published with the release and no claim is published for a case that did not run.

## Production caller chain

- `Method::RegisterForeignSource` arm (`crates/medulla-server-router-boundary/src/dispatch/request_boundary/saga.rs`) to `ForeignSourceCatalog::register` (`crates/medulla-server-ops/src/api/query_txn/foreign_catalog.rs`), which verifies the outbound target before it persists.
- `Method::UnifiedQuery` through `dispatch_graph_op` (`crates/medulla-server-graph/src/dispatch/graph_pipeline.rs:68`) to `handle_unified_query` (`crates/medulla-handler-query-sql/src/query/sql_read.rs:309`) to `FederatedExec` (`crates/medulla-federation/src/federation_opt/federated.rs`) to `foreign_scan` (`crates/medulla-federation/src/federation_opt/run.rs:26`), reached from the operator dispatch at `crates/medulla-exec/src/exec/dispatch.rs:364`.
- `Method::Sql` to `handle_sql` (`crates/medulla-handler-query-sql/src/query/sql_read.rs:136`), whose session registers `hive` and the other table functions in `register_pg_common` (`crates/medulla-sql/src/sql/exec.rs:75`).
- `Method::CypherQuery` to `handle_cypher_query` (`crates/medulla-handler-query-read/src/query/cypher.rs:47`) to `handle_cypher_read` (`cypher.rs:67`), which compiles a named view to the virtual SPARQL path.
- Every scan records a `FragmentTrace` through `FederationSession::record` (`crates/medulla-federation-foreign-sources/src/federation_opt/session.rs:113`), which feeds EXPLAIN and provenance.
- The Iceberg REST listener starts in `spawn_iceberg_listener` (`src/main.rs:903`) and serves through `serve_inner` (`crates/medulla-server-lake/src/lake/rest/mod.rs:296`) to `route` (`mod.rs:403`) after `resolve_carrier` (`mod.rs:160`).
- `Method::SemanticIndex` arm (`crates/medulla-server-router/src/dispatch/router/control_plane.rs:404`) to `handle_semantic_index` in `crates/medulla-handler-retrieve`, where the promotion gate runs before a binding goes `Live`.
- The Postgres wire listener `serve_prepared` (`crates/medulla-wire/src/pgwire/mod.rs:1940`) classifies each statement and refuses a write to a projected table.
- Obsolete paths to delete: `CatalogPrincipal` and `authorize_catalog_call` in `crates/medulla-lake/src/catalog.rs`, which have no production caller once the carrier gate is the only authorization.
- `Method::SourceIngest` kind `facts` through `route_source_ingestion_request` to `admit_facts` and `supersede_chunk_claims` (R651.7.8), whose closes are `Method::InvalidateNode` and `Method::InvalidateEdge`, and to `admit_against_ontology` and `resolve_mentions` with the `PairVerifier` port (R030.13).

### Amendments

### 2026-12-13: the served search pushdown needs the plan LIMIT hint, the injected allow and the fused-row source cells

- `MEDULLA-UNIFIED-DATA-PLANE-R038.5.6`'s "No production change" premise was false on three points, all repaired. (1) Its Test column requires the planner to page with `k == 10` — `min(5 * 2, 50)` — so the plan's `Limit` 5 must reach the fused-branch search scan as its hint. `collect_hints` (`crates/medulla-federation-foreign-sources/src/federation_opt/session.rs`) derived a hint only from a source op immediately followed by a `Limit` inside the same op list, never from the `Limit` trailing the `FuseRrf` that encloses the branch, so the scan pushed the default 10 doubled to 20 in one page. The hint now propagates the enclosing `FuseRrf`'s trailing `Limit` into its branches' foreign scans. (2) The inline `Mcp` spec dials the connector gateway through the shared outbound guard (MEDULLA-FEDERATED-QUERY-R043), and a plan resolving no registry fell back to deny-all, so the operator-injected `MEDULLA_FEDERATION_ALLOW` — which this suite's conftest adds the loopback port to at collection time — never reached the POST. The served foreign leg binds the catalog registry even for an inline-only plan (federated-query-and-reasoning plan, 2026-12-13). (3) Its Test column also requires each fused row to carry the recorded score in channel `remote`, but `fuse_rrf` (`crates/medulla-exec/src/exec.rs`, private, `text` feature) kept only each branch's ranked ids and rebuilt the answer with `RowSet::from_scored`, so the foreign branch's `with_values` cells — the `remote` channel `search_scan` attaches (`crates/medulla-federation/src/federation_opt/search.rs`) — never reached the served rows (`unified_rows` reads the final RowSet's value/text channels). `fuse_rrf` now carries every branch's named cells into the fused rows (first branch holding a row and channel wins, in branch order; a stored branch attaches nothing, so a fully local fusion is byte-identical). This supersedes `MEDULLA-UNIFIED-DATA-PLANE-R038.5.3`'s "`fuse_rrf` is unchanged" shape note; its ranking rule (remote channel, ties by entity IRI) and its behaviour for registered (Named) sources are unchanged, as are `MEDULLA-UNIFIED-DATA-PLANE-R038.5.2`/`.3`'s refusal codes.

### Bound virtual graphs (R940)

Summary. A registered graph view is persisted with its bound graph and a credential reference, reloaded at boot, and joins every read of the bound graph as virtual triples built per request; nothing is copied into the store.

Call paths. `RegisterGraphView` → `crates/medulla-handler-sparql/src/foreign_source_handlers.rs:468` → `GraphViewCatalog::register` (`crates/medulla-server-ops/src/api/query_txn/foreign_catalog.rs:175`) → the `graph_views` owner table. Boot → `crates/medulla-server-ops/src/api/query_txn.rs:346` → `GraphViewCatalog::load`. Reads → `handle_sparql` (`crates/medulla-handler-sparql/src/rdf/sparql.rs:195`) and `sparql_source` (`crates/medulla-exec/src/exec/dispatch.rs:423`) → `bound_view_members` → `build_view` (`crates/medulla-virtual-graph/src/obda/eval.rs:30`).

Pre-untangled design, one line per answer.

- Owner. Medulla: the source registry (`crates/medulla-server-ops/src/api/query_txn/foreign_catalog.rs`) and the virtual-graph read (`crates/medulla-handler-sparql/src/rdf/obda.rs`).
- Cohesion. The view registration, its persistence and its boot load live in the one catalog; the read path reuses the existing OBDA builder and snapshot reader.
- Dependency direction. The catalog depends on the storage owner tables; the read handlers depend on the catalog; the storage layer depends on neither.
- Interface depth. One new field on `RegisterGraphView`, one on `ViewSource`, and `bound_view_members` (call sites: `crates/medulla-handler-sparql/src/rdf/sparql.rs` and `crates/medulla-exec/src/exec/dispatch.rs`).
- Special cases. None: an engine table and an external SQL source are both members built by `build_view`.
- State. A registration exists or not; replacing it is an upsert under the existing saga. No lifecycle.
- Environment. `MEDULLA_BOUND_VIEW_MAX_TRIPLES` is configuration of this feature; credentials come from `env://` locators supplied by the deployment.

### 3.3.7 hardening decisions

<!-- frag:MEDULLA-UNIFIED-DATA-PLANE-R021.4 -->
- MEDULLA-UNIFIED-DATA-PLANE-R021.4: a lag record per source and table in an in-memory book was chosen over a stored lag table, because lag is a live reading that the next event replaces and a stored copy would only age.
<!-- /frag:MEDULLA-UNIFIED-DATA-PLANE-R021.4 -->

<!-- frag:MEDULLA-UNIFIED-DATA-PLANE-R030.8 -->
- MEDULLA-UNIFIED-DATA-PLANE-R030.8: a revocation node read by `resolve_mentions` was chosen over a deny list inside the scorer, because the node is graph data that survives restart and is explained by the same evidence path.
<!-- /frag:MEDULLA-UNIFIED-DATA-PLANE-R030.8 -->

<!-- frag:MEDULLA-UNIFIED-DATA-PLANE-R030.9 -->
- MEDULLA-UNIFIED-DATA-PLANE-R030.9: resolving inside `admit_against_ontology` was chosen over a separate pass after admission, because validation must judge the facts against the resolved node.
<!-- /frag:MEDULLA-UNIFIED-DATA-PLANE-R030.9 -->

<!-- frag:MEDULLA-UNIFIED-DATA-PLANE-R030.10 -->
- MEDULLA-UNIFIED-DATA-PLANE-R030.10: answering a link the caller cannot see with `LINK_NOT_FOUND` was chosen over `ACCESS_DENIED`, because a distinct code would confirm that the link exists.
<!-- /frag:MEDULLA-UNIFIED-DATA-PLANE-R030.10 -->

<!-- frag:MEDULLA-UNIFIED-DATA-PLANE-R030.11 -->
- MEDULLA-UNIFIED-DATA-PLANE-R030.11: a committed labelled fixture with its generator script was chosen over generating mentions inside the test, because the labelled truth must be reviewable and byte-checkable.
<!-- /frag:MEDULLA-UNIFIED-DATA-PLANE-R030.11 -->

<!-- frag:MEDULLA-UNIFIED-DATA-PLANE-R030.12 -->
- MEDULLA-UNIFIED-DATA-PLANE-R030.12: a served test with two recorded batches was chosen over a unit test only, because the proof must cross ingest, SPARQL, explain and revoke through the wire.
<!-- /frag:MEDULLA-UNIFIED-DATA-PLANE-R030.12 -->

<!-- frag:MEDULLA-UNIFIED-DATA-PLANE-R766.2 -->
- MEDULLA-UNIFIED-DATA-PLANE-R766.2: a one-time start pass that registers the twelve kinds was chosen over a compatibility list in the enum, because a list would be a second path that never leaves.
<!-- /frag:MEDULLA-UNIFIED-DATA-PLANE-R766.2 -->

<!-- frag:MEDULLA-UNIFIED-DATA-PLANE-R766.3 -->
- MEDULLA-UNIFIED-DATA-PLANE-R766.3: a stored per-tenant kind table checked in `check_work_item_kind` was chosen over a System-only `RegisterWorkItemKind` method, because registration must be approved by a distinct principal and be revocable.
<!-- /frag:MEDULLA-UNIFIED-DATA-PLANE-R766.3 -->

<!-- frag:MEDULLA-UNIFIED-DATA-PLANE-R760.7 -->
- MEDULLA-UNIFIED-DATA-PLANE-R760.7: an admission hook beside the finance receipt hook was chosen over a new served method, because create-if-absent already gives the once-only write.
<!-- /frag:MEDULLA-UNIFIED-DATA-PLANE-R760.7 -->

<!-- frag:MEDULLA-UNIFIED-DATA-PLANE-R760.8 -->
- MEDULLA-UNIFIED-DATA-PLANE-R760.8: carrying `source_node` on the reading was chosen over a separate link method, because the incident authority already commits evidence in one envelope.
<!-- /frag:MEDULLA-UNIFIED-DATA-PLANE-R760.8 -->

<!-- frag:MEDULLA-UNIFIED-DATA-PLANE-R797 -->
- MEDULLA-UNIFIED-DATA-PLANE-R797: counting receipt rows against the manifest was chosen over sampling vectors for the old space, because only a full count proves that nothing was copied across spaces.
<!-- /frag:MEDULLA-UNIFIED-DATA-PLANE-R797 -->

<!-- frag:MEDULLA-UNIFIED-DATA-PLANE-R940.1 -->
- MEDULLA-UNIFIED-DATA-PLANE-R940.1: storing locators in a `graph_views` table was chosen over holding views in memory only, because a restart must not drop a registration and a stored secret value is never acceptable.
<!-- /frag:MEDULLA-UNIFIED-DATA-PLANE-R940.1 -->

<!-- frag:MEDULLA-UNIFIED-DATA-PLANE-R940.2 -->
- MEDULLA-UNIFIED-DATA-PLANE-R940.2: adding virtual triples to the default graph per request was chosen over materializing them into the store, because the source stays the system of record and the store keeps no copy.
<!-- /frag:MEDULLA-UNIFIED-DATA-PLANE-R940.2 -->

<!-- frag:MEDULLA-UNIFIED-DATA-PLANE-R940.3 -->
- MEDULLA-UNIFIED-DATA-PLANE-R940.3: skipping an undecodable stored view and counting it was chosen over refusing boot, because one bad row must not take the whole engine down.
<!-- /frag:MEDULLA-UNIFIED-DATA-PLANE-R940.3 -->

<!-- frag:MEDULLA-UNIFIED-DATA-PLANE-R940.4 -->
- MEDULLA-UNIFIED-DATA-PLANE-R940.4: refusing an inline password at registration was chosen over redacting it in storage, because a secret that is never stored cannot leak.
<!-- /frag:MEDULLA-UNIFIED-DATA-PLANE-R940.4 -->

<!-- frag:MEDULLA-UNIFIED-DATA-PLANE-R940.5 -->
- MEDULLA-UNIFIED-DATA-PLANE-R940.5: one served test over three languages was chosen over one test per language, because the restart is the expensive step and all three reads must see the same stored row.
<!-- /frag:MEDULLA-UNIFIED-DATA-PLANE-R940.5 -->

## Cross-repo seams

- Fleet events from the alert receiver: `MEDULLA-UNIFIED-DATA-PLANE-R760.7` provides, `ARBORA-OPS-R999` consumes. Contract: [arbora-fleet-events.md](contracts/arbora-fleet-events.md).
- Served catalog and schema operations: `MEDULLA-UNIFIED-DATA-PLANE-R765` provides, `ARBORA-OPS-R067` consumes. Contract: [arbora-served-operations.md](contracts/arbora-served-operations.md).
- Governed write-back and its idempotency key: `MEDULLA-UNIFIED-DATA-PLANE-R012.1` provides, `SCION-GOVERNED-WRITEBACK-R001` consumes. Contract: [scion-governed-writeback.md](contracts/scion-governed-writeback.md).
- Source ingest of fetched pages and outside quality results: `MEDULLA-UNIFIED-DATA-PLANE-R651.7.3` provides, `SCION-SOURCE-INGEST-R001` consumes. Contract: [scion-source-ingest.md](contracts/scion-source-ingest.md).
- Gramps pilot corpus and phase exits: `MEDULLA-UNIFIED-DATA-PLANE-R026.2.2` provides, `CONN-GRAMPS-MCP-CONNECTOR-CONTENT-R001` consumes. Contract: [gramps-native-pilot.md](contracts/gramps-native-pilot.md).
- Cross-application entity links: `MEDULLA-UNIFIED-DATA-PLANE-R030.3` provides, `CONN-IMMICH-API-R001` consumes. Contract: [immich-entity-links.md](contracts/immich-entity-links.md).
- Verifier verdicts for entity pairs: `MEDULLA-UNIFIED-DATA-PLANE-R030.13` provides the question `verify_entity_match`, `SCION-SOURCE-INGEST-R932` consumes it, and `SCION-SOURCE-INGEST-R931` owns the coreference step before extraction. Contract: [scion-entity-verifier.md](contracts/scion-entity-verifier.md).

### Amendments

### 2026-12-14: the contract-write refusal is declared on its method

`MEDULLA-UNIFIED-DATA-PLANE-R038.2.1` names two refusals, `DISCOVERY_UNREACHABLE` and `DISCOVERY_CONTRACT_WRITE_FAILED`, and the registration handler types both, but `RegisterForeignSource`'s method contract listed only the former, so the response boundary masked the durable contract-write refusal as INTERNAL. The code is now declared on the method beside the row's other entry; the row's behavior is unchanged.
Decisions. A fleet event is a stored observation keyed by fingerprint (`R760.7`). It joins an incident as evidence (`R760.8`). Arbora decides no incident state (`ARBORA-OPS-R069`).
- Bound virtual graphs registered through the served door: `MEDULLA-UNIFIED-DATA-PLANE-R940` provides, `ARBORA-ACCEPTANCE-R006.9` consumes through the generated `eg.cluster.RegisterGraphView` operation. Contract: [bound-virtual-graph.md](contracts/bound-virtual-graph.md).
