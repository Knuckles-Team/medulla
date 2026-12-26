# unified-data-plane — Research

## Decision: Registration is synchronous, probing is an async state machine

**Decision.** Registration stays a synchronous record write. Probing is a separate async job with the explicit state machine Registered, Probing, Baselined, Drifted or ProbeFailed (`MEDULLA-UNIFIED-DATA-PLANE-R014.2.3`). The SCHEMA_DRIFT baseline is the schema digest captured at the first successful probe. The L3 test runs against containerised MySQL and MariaDB in the nightly lane.

## Decision: Web rows carry text columns; the gateway is the connector port the engine reaches

**Decision.** A web result row is a `RowSet` row whose id is the URL. Its text columns (`title`, `snippet`, `engine`, `connector`, `argument_digest`, `query_text`) live in a new `TextChannels` table beside the numeric `ValueChannels` (`rank`, `retrieved_at`, `from_cache`, `truncated`). Id and score stay ordinary columns, so the one tabular channel of the result-shape decision can absorb both tables later without a second model. The capability of a web tool comes from the host connector port at use (`ConnectorRowSource::web_capability`); the catalog stores nothing new. A host-registered port wins; otherwise the engine posts each call to the fleet gateway named by `MEDULLA_CONNECTOR_GATEWAY_URL` through the shared outbound guard, so a served engine and a test reach connector tools by one path. The cache is process memory keyed by owner salt, source, fingerprint and argument digest; an entry serves while its age is at most the TTL, and the knob `federation.web_cache_ttl_s` (default 900, range 0 to 86400) sets it. Structured arguments (`categories`, `engines`, `language`) travel as pushed filters and are checked against the declared capability; the planner surfaces the query text from the `RankText` branch exactly as for search-index sources.

**Why.** It is the smallest change that makes the row typed without a second row model, keeps Medulla free of any MCP client, and lets the served proof run the same code path a deployment runs.

## Decision: the probe machine lives beside the catalog model, and the catalog is held with the source

**Decision.** The probe machine (`ProbeState`, `ProbeRecord`) sits in `medulla-catalog-source-types::probe_machine` next to `AttachedCatalogGraph`. The ontology test then needs no heavy dependency, and the server and planner reach the machine without a cycle. The `sqlx` reads sit in `medulla-federation` (`mysql_introspect`), which already links `sqlx`; `medulla-plan::mysql_catalog` holds the type map and the catalog assembly, so no new dependency enters the lock. The allowed scope is a schema list; an empty list reads the connection's own database. The catalog read by the last probe is held beside the source record in the owner-scoped catalog, and a drifted source is refused `SCHEMA_DRIFT` until it is registered again, which takes a new baseline. `foreign.mysql.pool_size` is a registry knob (default 4, bounds 1 to 64).


## Decision: Column lineage is stored by the lineage drain; the catalog is the probe-held one

**Decision.** `ColumnLineage` stays a read method: `DeriveFromSql` is pure compute, `DeriveFromCatalog { source }` and `Impact` read the caller's own tenant graph and commit nothing. The edge write is the lineage drain: `LineageEvent` gains `sql_text`, `dialect` and `catalog_source` (all optional, defaulted), and `handle_lineage_ingest` (R702.3) lowers each derived column edge as a `Column` node pair plus a `DERIVES_FROM` edge carrying `transform`, `query_digest` and `parser_version` through the same ChangeEnvelope commit as dataset edges. The catalog is the one the probe job already holds beside the owner-scoped source record (`ForeignSourceCatalog::catalog_read`): a second copy as a graph node would drift from it and bypass its `SCHEMA_DRIFT` refusal, and its owner key already isolates tenants. `DeriveFromCatalog` and the drain read it; a source with no held catalog refuses `LINEAGE_CATALOG_MISSING`. A `Column` node per column (`col:<qualified>`) and a `DERIVES_FROM` edge from the output to the input column carry the lineage; the drain reaches the parser through `QueryApi::derive_column_lineage`. The PostgreSQL catalog read (R013.1) mirrors the MySQL one so both dialects fill `views`. Parse errors and oversized statements become `QuarantineReason::SqlUnparseable` and `SqlTooLarge`, kept as `QuarantinedLineageEvent` nodes by the same drain. `ColumnLineage` moves from pure compute to a tenant-graph read in the read-classification table once `Impact` ships.

**Why.** One writer for lineage, no second commit path, no new write method in the nine write-classification tables, and tenant isolation comes from the graph a request is bound to. Recorded here for the rows R763.3 to R763.7 and R013.1. `Impact` reads the RLS-projected graph, so `ColumnLineage` is classified `RLS_ROUTED`. The query digest normalizes whitespace so a re-formatted statement keeps its digest.

## R764.7 and R764.8: query log usage and the usage answer

Decisions (owner standard: most correct, long-term, simplest):

- `pg_stat_statements` has no per-statement time and only running totals, so the log trait
  carries `calls` and an optional `cumulative_key`; one cursor (watermark plus totals) serves
  both the cumulative Postgres log and the MySQL event log. The cursor is a JSON record under the
  durable state directory, written after the points are stored, so a failed write retries and a
  replay of the same state adds nothing.
- The job kind carries the verified owner and tenant scopes stamped at submit. The worker never
  trusts a client value for the scope the usage lands in.
- Joins count for both tables (`with` tag) so either table can suggest the other; filters count
  per table and column. The suggestion minimum is a knob, so a rare join is not a suggestion.
- `CatalogUsage` reads only the usage series of the caller's own tenant and graph key. An asset
  with no series in that scope is `CATALOG_ASSET_NOT_FOUND`, which is also what another tenant
  sees, so the refusal never confirms that an asset exists elsewhere.

## Graph view compilation (MEDULLA-UNIFIED-DATA-PLANE-R038.6.2)

Decision: `medulla-cypher` cannot depend on `medulla-virtual-graph` (the latter reaches the former), so the compiler emits a plain `ViewPlan` of SPARQL text plus `ViewJoin` records, and `apply_view_joins` in the shared virtual-graph crate turns same-database joins into one derived triples map. Property and relationship predicates follow the namespace-of-class naming rule, so a view needs no extra property table. Unbounded `*` is capped by the parser at 16 hops and therefore refuses against the default knob of 8.

## Decision: how a named graph view reaches its sources (MEDULLA-UNIFIED-DATA-PLANE-R038.6.3)

`RegisterGraphView` carries the view, the R2RML text its labels map through, the engine tables and the live relational sources
(`name`, `dsn`, `table`) that mapping reads; the registered foreign-source catalog holds a query, not a table, so it cannot name
the source table of a mapping. The view is owner-scoped in the same catalog partition as foreign sources, in memory only, and its
`mapping_digest` must be the SHA-256 of the mapping text, so a view cannot name a mapping other than the one it runs. A read runs
through `view_virtual` in `medulla-handler-sparql`, which shares the SSRF gate, snapshot session and source driver of `SparqlVirtual`
instead of duplicating them; `medulla-handler-query` already depends on that crate. EXPLAIN is the leading keyword of the Cypher text, so
the wire gains exactly one field (`view`).

Projection read decision (R026.4.1 to R026.4.3). A projection mapping revision is one graph node of the caller's tenant, so it is a graph fact written through the durable mutation path like every other write; the read handler writes nothing. The table is read by a typed scan of the caller-visible nodes of the mapped label rather than through an OBDA SPARQL rewrite: a projection answers a relational table read with typed columns and a primary-key digest, and the OBDA seam only carries lexical strings, so a rewrite would lose the column types the response must bind. Approval reuses the R005.1 state type, so there is one approval state. Staleness is a higher stored revision of the same mapping id. The session names its mapping in the startup parameter `medulla.mapping` (or `-c medulla.mapping=` in `options` for drivers that cannot send arbitrary startup parameters); while it is set, every non-read statement is refused with SQLSTATE `25006` before the access check, so a graph write grant never makes a projection a writer.
## Decision: where schema_context reads its answer (MEDULLA-UNIFIED-DATA-PLANE-R029.2)

The platform's `schema_context` call is owned by R029.2; no second row or method is added. The
served `Method::SchemaContext` builds its answer only from state the engine already holds for the
verified caller, reusing the existing read paths instead of a new catalog store: the baselined
attached-source catalog (`catalog_read`, R014.2.3) gives columns and joins (the table's own foreign
keys and every foreign key that references it); the caller's registered graph views give the
ontology class, counting only a view that reads exactly this source table, because a view over
several tables cannot say which label belongs to which table; the application is the attached
source and the owner is the agent that registered it; the impact reuses the R763.3 downstream walk
over the stored column edges, inside the same `lineage.impact_*` knobs, so no new limit exists.
The answer always carries every part and the intent names the part the caller needs: a part that
is unknowable for the table is refused for that intent (`SCHEMA_CONTEXT_UNMAPPED`,
`SCHEMA_CONTEXT_CLASS_AMBIGUOUS`) rather than answered empty. The handler lives in
`medulla-handler-query-read` because it reads server state; `medulla-catalog-types` keeps the answer types
and the lookup that refuses an unknown table. Another owner's source of the same name resolves exactly like
an unknown source (`SCHEMA_CONTEXT_SOURCE_UNKNOWN`), so the refusal never confirms existence.
WIRE-REGEN needed: the new method and result type change the wire contract vectors.
## Work-item kind registry (R766)
The closed `WorkItemKind` registry first held eight kinds, not six (arbora then added twelve more of its own, listed in R766; the governed registration path R766.3 replaces further additions, and R766.2 moves arbora's twelve out of the enum at 3.3.7; `lane.lifecycle` and `lane.cleanup` belong to the engine, whose development lanes accept no other kind, and so do the three enrichment kinds that the repository index submits): `agent.execute` is submitted by the delegation path (`DelegationRequest.kind` is forwarded into `SubmitWorkItemRequest`) and `agent_turn` by the durable agent-turn queue, so a closed registry without them would refuse a production caller. Wire strings are unchanged. The registry is the single admission check; fixtures that used an arbitrary kind use a registry kind.
The enum lives in its own module `medulla-work-types::work_item_kind`, beside rather than inside `native_control.rs`; the submit result and write inputs derive the initial status from the pending-dependency count through `submit_work_item_status` instead of carrying it as a second, string-typed copy.
## R031.2: where a source's quota is enforced

A source's quota is one `SourceQuota` (concurrent requests, rows per query, wall time per request) stored with the registration and resolved to the knobs `foreign.default_quota.*` when the registration names none. The optimizer enforces it in `fetch_one`, the one place every foreign request passes: admission is bounded at one source wall so a source holding its own permits never holds another's, rows are metered per source fingerprint in the query session, and a request is measured against its wall. A request narrows the quota through the query budget and never widens it. An error from a source that carries no code becomes `SOURCE_UNAVAILABLE`; one that already carries a code keeps it.

## Decision: where discovery runs and where the contract is written (MEDULLA-UNIFIED-DATA-PLANE-R038.2.1)
Discovery runs before the catalog insert, so a source whose catalog cannot be read refuses with `DISCOVERY_UNREACHABLE` and leaves no catalog entry. PostgreSQL-wire and MySQL-family sources read their live catalog through the readers the probe job uses and hash the canonical, sorted schema bytes with SHA-256; every other kind hashes the schema its registration declares, because it has no catalog to read at registration. The contract is one `AddNode` through the durable internal commit path (DE-R174.9.8), written from the handler that owns the registration: `medulla-handler-sparql` depends on `medulla-server-mutation` and receives the request graph, persistence and verified principal as a `ContractWriteTarget`. If the durable write fails the previous catalog entry (or none) is restored, so catalog and contract never disagree. `schema_version` is read from the stored contract: unchanged hash keeps it and writes nothing, a changed hash adds one.

## Metastore sources: `hive()` resolution and discovery (R038.4.3)

- One source is resolved by name from the verified caller's own registry; a call with no source name resolves when the caller owns exactly one metastore source and refuses otherwise. An unknown name and another principal's name give the same refusal.
- The metastore client speaks the unauthenticated Thrift binary protocol; `auth_ref` is validated as a secret reference at registration and carried in the spec. A token-bearing metastore handshake is a separate connector concern.
- The source contract is one `MetadataContract` per source: it folds each table's `MetastoreTable::content_hash`, so any table schema, partition or file change raises the schema version.
- The scan returns its receipt through the query warnings (`QueryResult.warnings`), the single evidence channel of a served read.

## Profile and quality jobs (R761.3, R762.3)

- Decision: profile and quality jobs write their graph nodes in one engine-internal batch keyed by the job id (`data_plane_write.rs`), so a retried attempt replays instead of writing twice. Rejected: a seam call per node.
- Decision: incidents opened by a failing rule streak are correlated with `IncidentAuthority` and written in the job's own batch through the shared `medulla_stream::telemetry::incident_nodes` module (moved from the router so one shape serves both). Rejected: a `DecideApi` seam to `medulla-handler-decide`.
- Decision: the verified plain tenant and agent are stamped into the `JobKind` at submit (client values replaced), because the worker claim has no request carrier.
- Decision: R761.3 no longer depends on R803. R803.3 adds the sensitive scan to the profile executor; the old edge made a cycle.
- Decision: SQL-source datasets are named `<source>.<table>` and need named columns; native tables profile through DataFusion.
- Decision: rule and score node ids are tenant-private hashes; `QualityRulePut` stores the rule approved by the verified agent and resets its failure counter.
- Shape and freshness measurement (R762.9): a `graph:<label>` shape rule validates the label's nodes the job actor may read (`IsolationLayer::filter_view`, the served row predicate) against the composed GraphSchema shapes, projected under the shape IRI's namespace (no projection knob: the shape names its vocabulary); a freshness rule reads the lag of the tenant's durable change cursor for the target source (`TimestampMillis` only). Unmeasurable rules stay unscored with `QUALITY_MEASURE_UNAVAILABLE`. Why: one access-check path, the one cursor store, no second shapes source. `QualityEvaluate` stays `NON_ROW_SCOPED` at submit (submit reads no row); the worker never reads the raw core for a shape rule.
- WIRE-REGEN: `QualityRulePut`, the new `JobKind` variants and `QualityRuleReceipt` were hand-edited into `medulla/generated/models.py`; regenerate models and wire vectors.

## Tenant isolation proof of the profile and quality jobs (R761.3, R762.3)

Decision: the two-tenant proof is one served-tests case
(`medulla_handler_jobs_data_plane_tenant_tests.rs`): one state, one graph store, one job store and one table
root, with TENANT and OTHER_TENANT dispatched through `dispatch_verified_request`. Both rows are proven in
one test because the analytics job store and the colocated worker pool are process-wide: the worker the
first submit starts runs on that test's runtime against that test's state. The Python served tests prove
only the door (a foreign-tenant carrier is refused `AUTH_TENANT_MISMATCH`, the owner's answer unchanged),
because a deployment is pinned to one tenant. The job result path is `status["output"]["rows"]` (the
`AnalyticsJobRecord.output` of the served status).
## Decision: how a warehouse or lake source is read (MEDULLA-UNIFIED-DATA-PLANE-R020.2.2)

- `medulla-federation` sits below `medulla-plan` and `medulla-sql`, so a `Warehouse` source reaches the Iceberg scan and the DuckDB file reader through a `WarehouseReader` port that the host registers once at startup (the same seam the MCP connector port uses). The row chain `foreign_scan` to `plan_pushdown` to the engine is realised as `WarehouseSource` to the registered reader to `plan_pushdown` to the kind's engine. One path, no second model.
- The Iceberg catalog comes from the registered source config (`catalog_uri`, optional `warehouse`, `credential`, `scope`, `oauth2_uri`, `token`), never from the process environment. The catalog and token destinations go through the one federation outbound gate at registration and at every read. The object-store endpoint is vended by the catalog and is outside that gate, as it is for the `iceberg(...)` table function.
- A filter is pushed to the manifest planner only when the column's type holds the value without conversion (string on a string column, integer on an integer column, number on a floating-point column). Pushed filters are inexact, so the local residual still decides the rows.
- `foreign.sqlite.allowed_roots` and `foreign.duckdb.allowed_roots` are two keys of one path-list loader, installed once at startup; the DuckDB reader re-checks the canonical path against the resolved list at read time, so an inline spec cannot bypass the registration gate.
- The four typed refusals (`CAPABILITY_UNSUPPORTED`, `SOURCE_UNAVAILABLE`, `SCHEMA_DRIFT`, `DUCKDB_FILE_DENIED`) are registered codes listed for `QueryForeignColumns`; the wire carries fixed text, never the source's own message.

## Decision: extracted mentions resolve against the graph, and a merge is a link (R030.5 to R030.12)

- Decision: three candidate generators feed one scorer: the blocking key of `entity_resolution.rs`, `Discover` full-text hits and embedding neighbours of the `resolve_entity` decision family (`crates/medulla-handler-decide-admission/src/decide/family/resolve_entity.rs`). The scorer is the family's Fellegi-Sunter head; no second scorer is added.
- Decision: a merge is an `owl:sameAs` link written by the one writer `write_same_as`, which `handle_approve` also calls. The held node and its values stay; a conflicting offered value becomes a `ConflictingValue` node. A source that `select_sources` ranks higher for the class and facet replaces the held value, and the old value moves to a `ConflictingValue` node (MEDULLA-SRC-AUTH-R004).
- Decision: `RevokeEntityLink` removes the link and its entailments through DRed (MEDULLA-INCREMENTAL-VIEWS-R011.5) and records the pair, so a resent batch never re-links it.
- Alternative: rewrite the mention's triples onto the held node. Rejected: not revertible and loses the evidence.
- Correction: R030.2 and R030.3 cited a handler file that does not exist; they now cite the decision family file.

## Grounding

- Entry point: `crates/medulla-server-router/src/dispatch/request_boundary.rs:20` (`dispatch_verified_request`) admits every served method of this spec.
- Registration: `crates/medulla-server-ops/src/api/query_txn/foreign_catalog.rs:324` (`register`) stores an owner-scoped source, rows MEDULLA-UNIFIED-DATA-PLANE-R002.1 and MEDULLA-UNIFIED-DATA-PLANE-R765.
- Saga boundary: `crates/medulla-server-router-boundary/src/dispatch/request_boundary/saga.rs` routes `Method::RegisterForeignSource`.
- Catalog model: `crates/medulla-catalog-source-types/src/attached_catalog.rs:111` (`AttachedCatalogGraph`), row MEDULLA-UNIFIED-DATA-PLANE-R003.1.
- Probe machine: `crates/medulla-catalog-source-types/src/probe_machine.rs:16` (`ProbeState`), row MEDULLA-UNIFIED-DATA-PLANE-R014.2.3.
- Catalog read: `crates/medulla-server-ops/src/api/query_txn/foreign_catalog.rs:939` (`catalog_read`) serves the baselined catalog.
- Federation chokepoint: `crates/medulla-federation/src/federation_opt/run.rs:678` (`fetch_one`) meters each source quota, row MEDULLA-UNIFIED-DATA-PLANE-R031.2.
- Quota knobs: `crates/medulla-server-request-context/src/knob_config.rs` declares `foreign.default_quota.max_concurrent`.
- Warehouse transport: `crates/medulla-plan/src/warehouse_pushdown.rs:63` (`plan_pushdown`), row MEDULLA-UNIFIED-DATA-PLANE-R020.2.1.
- Graph views: `crates/medulla-virtual-graph/src/obda/view_join.rs:87` (`apply_view_joins`), row MEDULLA-UNIFIED-DATA-PLANE-R038.6.2.
- Lineage drain: `crates/medulla-handler-ingest-changeset/src/lineage.rs` (`handle_lineage_ingest`), rows MEDULLA-UNIFIED-DATA-PLANE-R702.3 and MEDULLA-UNIFIED-DATA-PLANE-R763.3.
- Schema context: `crates/medulla-handler-query-read/src/query/schema_context.rs:65` (`handle_schema_context`), row MEDULLA-UNIFIED-DATA-PLANE-R029.2.
- Schema context lookup: `crates/medulla-catalog-types/src/schema_context.rs:97`, row MEDULLA-UNIFIED-DATA-PLANE-R029.1.
- Work item kinds: `crates/medulla-work-types/src/work_item_kind.rs:11` (`WorkItemKind`), row MEDULLA-UNIFIED-DATA-PLANE-R766.
- Work item status: `crates/medulla-work-store/src/redb_store/work_item/submit.rs:349` (`submit_work_item_status`).
- Connector gateway: `crates/medulla-federation/src/federation_opt/mcp.rs:175` reads the gateway address, row MEDULLA-UNIFIED-DATA-PLANE-R038.7.9.
- Cross-repo rows: ARBORA-OPS-R019 consumes MEDULLA-UNIFIED-DATA-PLANE-R765, and ARBORA-OPS-R856.1 consumes rows R761, R762 and R763.
- Cross-repo rows: ARBORA-OPS-R067.2 consumes MEDULLA-UNIFIED-DATA-PLANE-R651.7.1 and MEDULLA-UNIFIED-DATA-PLANE-R766.

## Assumptions

- A-1: Every served method of this spec passes one dispatch chokepoint. Status: resolved-by-fact `crates/medulla-server-router/src/dispatch/request_boundary.rs:20`. Decision: the rows cite that chokepoint for authz and add no second gate.
- A-2: A source quota is enforced in one place. Status: resolved-by-fact `crates/medulla-federation/src/federation_opt/run.rs:678`. Decision: every foreign request passes `fetch_one`, so the quota row binds there.
- A-3: Registration is synchronous and probing is asynchronous. Status: resolved-by-fact `crates/medulla-catalog-source-types/src/probe_machine.rs:16`. Decision: the probe lifecycle is the one `ProbeState` machine.
- A-4: Rows without an explicit latency budget meet article R-III. Status: decided D-3. Decision: hot-path rows carry the budget and the benchmark.
- A-5: Arbora may still name `CatalogSearch` as an engine method. Status: decided D-2. Decision: this spec keeps R764.3 retired and reports the arbora row.

## Gap sweep

- crud: MEDULLA-UNIFIED-DATA-PLANE-R765
- consumers: MEDULLA-UNIFIED-DATA-PLANE-R029.2
- config: MEDULLA-UNIFIED-DATA-PLANE-R031.2
- docs: MEDULLA-UNIFIED-DATA-PLANE-R001
- observability: MEDULLA-UNIFIED-DATA-PLANE-R038.2.3
- security-privacy: MEDULLA-UNIFIED-DATA-PLANE-R002.1
- performance: MEDULLA-UNIFIED-DATA-PLANE-R038.6.6
- deploy: n/a: the rows change engine crates only, and the engine ships through its existing release
- non-goals: n/a: spec.md lists the non-goals, and the retired rows record each removed scope

## Contradictions

- same-repo: C-1, C-2, C-6, C-7, C-8, C-9, C-10, C-11, C-12, C-13
- cross-repo-index: C-3
- constitution: C-4
- ecosystem-boundaries: C-5
- C-1: This file said `CatalogProbeMachine` sits in `medulla-catalog-types`. The code holds `ProbeState` in `medulla-catalog-source-types` (`crates/medulla-catalog-source-types/src/probe_machine.rs:16`). Resolution: resolved `crates/medulla-catalog-source-types/src/probe_machine.rs:16`; the decision text now names the real module.
- C-2: This file placed the schema context handler in `medulla-handler-query`. The handler is in `medulla-handler-query-read`. Resolution: resolved `crates/medulla-handler-query-read/src/query/schema_context.rs:65`; the decision text now names the real crate.
- C-3: ARBORA-OPS-R855 names `CatalogSearch` (R764.3) as an engine method, but R764.3 is retired here. Resolution: decided D-2.
- C-4: Article R-III asks every row for latency and memory budgets, but most rows of this spec state none. Resolution: decided D-3.
- C-5: Medulla does not own connector transports, but R038.7.9 reaches connector tools. Resolution: resolved MEDULLA-UNIFIED-DATA-PLANE-R038.7.9; the engine calls the gateway port and holds no connector client.
- C-6: R024.2.1 says the runner refuses to record retirement while the connector writes. `retire_connector` moves the stage to `ConnectorRetired` before it returns `ConnectorStillWriting` (`crates/medulla-identity-types/src/platform_admission.rs:145`). Resolution: decided D-4.
- C-7: R700.3 lets a `WriteBack` effect reach an attached source. `handle_action_submit` passes an empty attached-source set (`crates/medulla-handler-jobs/src/action.rs:132`), so every `WriteBack` refuses `ACTION_WRITE_BACK_UNATTACHED`. Resolution: decided D-5.
- C-8: R762.3 stores a rule as proposed or approved. `put_quality_rule` always stores it approved (`crates/medulla-handler-jobs-workers/src/quality_rule.rs`), and R762.7 names `propose_rules` (`crates/medulla-catalog-source-types/src/quality.rs:241`) in a caller chain that no production path runs. Resolution: decided D-5.
- C-9: R760.3 lists `INCIDENT_STATUS_SKIP`, which no code emits. An illegal status edge refuses `TRANSITION_REFUSED` under `MEDULLA-ORCH-VOCAB-R815.6`, as R760.4 states (`crates/medulla-stream/src/telemetry/incident_authority.rs:37`). Resolution: decided D-6.
- C-10: R651.1 says `index_pending` goes away. `OrphanReport` still carries it (`crates/medulla-document/src/cascade.rs:130`), and `DocumentDeleteRequest` also carries `tenant` and `max_nodes` (`crates/medulla-query-types/src/document_ops.rs`). Resolution: decided D-5.
- C-11: R793 to R796 name no refusal code for an integrity rejection. The guard returns an uncoded `GuardRejection` text (`crates/medulla-rdf/src/guard.rs:50`, `crates/medulla-server-mutation/src/mutation/commit_paths.rs:249`). Resolution: decided D-6.
- C-12: R768.3 says the Python `LifecycleState` is generated from the Rust variant list at wheel build. The enum is written by hand in `medulla/client.py:964`. Resolution: decided D-5.
- C-13: R651.2 reads the cascade cap from the knob loader. `max_cascade_nodes` reads the environment variable `MEDULLA_DOCUMENT_MAX_CASCADE_NODES` (`crates/medulla-server-graph/src/dispatch/graph_pipeline/document_ops.rs:18`). Resolution: decided D-5.

## Decisions

- D-1: The decision sections above stay the record of the design choices for their rows.
- D-2: R764.3 stays retired, because ranked catalog search is the query function of MEDULLA-TYPED-PACKS-R108.16. The arbora owner must reword ARBORA-OPS-R855.
- D-3: R-III binds the hot-path rows of this spec. Each hot-path row names the served proof and the default budget, as plan.md states.
- D-4: R024.2.1 keeps its rule: retirement must not be recorded while the connector writes. The runner order is a defect of the code, and the row's L1 test owns the fix.
- D-5: The row text states the specified behaviour. Where the code lags the row (C-7, C-8, C-10, C-12, C-13), the row stays. The gap is the remaining build of that row.
- D-6: A refusal list names only codes the engine emits. An illegal incident move is `TRANSITION_REFUSED` (R815.6), and an integrity rejection carries no code until the guard gains one.
- D-7: A `file:line` in a caller chain is a locator, and the function name binds. The review fixed every drifted line it measured. A later drift is fixed when its row is built.
- D-8: R002.1 states the specified inline-secret refusal. `CONNECTION_SECRET_INLINE` is not in the code yet. The planned test `an_inline_secret_dsn_is_refused_and_never_persisted` owns that build.

## Alternatives

- A second connector registry beside the foreign source catalog. Rejected: one owner-scoped registry serves every source kind.
- A synced replica of each attached database. Rejected: entity rows stay at the source, and only a watermark-bound cache holds copies.
- An engine-side MCP client for web search. Rejected: the engine reaches connector tools through the gateway port only.
- A served `CatalogSearch` method. Rejected: the typed-packs query function already ranks catalog hits.

## Review

- Author: spec-readiness author agent U
- Reviewer: spec-readiness reviewer agent UDP-R
- R-1: R026.2.2 lost the space before its escaped SQL concatenation operator, so its prose differed from main. Closed by: MEDULLA-UNIFIED-DATA-PLANE-R026.2.2
- R-2: R040.6 lost the space before the escaped pipe in `InstallModelConfig | RecordProbeMeasurement`. Closed by: MEDULLA-UNIFIED-DATA-PLANE-R040.6
- R-3: R038.2.2.1 lost the space before the escaped pipe in `AccelerationPolicy | None`. Closed by: MEDULLA-UNIFIED-DATA-PLANE-R038.2.2.1
- R-4: R761.6 lost the space before its escaped SQL concatenation operator. Closed by: MEDULLA-UNIFIED-DATA-PLANE-R761.6
- R-5: R002.1 Outcome stated only the destination check while Refuses named the unbuilt `CONNECTION_SECRET_INLINE`. The Outcome now states both specified checks, and the caller chain cites `try_handle` at line 196 and `register` at line 324. Closed by: MEDULLA-UNIFIED-DATA-PLANE-R002.1
- R-6: R002.1 is specified, not built: no code defines `CONNECTION_SECRET_INLINE`. Closed by: decided D-8
- R-7: R760.3 prose listed `INCIDENT_STATUS_SKIP`, which no code emits, and Refuses lacked `INVALID_ARGUMENT` for a move back to open (`incident_authority.rs:251`). Closed by: MEDULLA-UNIFIED-DATA-PLANE-R760.3
- R-8: R700.4 Refuses lacked `ACTION_MISSING_PARAMETER`, which `check_params` returns on submit. Closed by: MEDULLA-UNIFIED-DATA-PLANE-R700.4
- R-9: R038.6.2 Refuses lacked `VIEW_JOIN_INVALID` and `INVALID_ARGUMENT`, which `compile_view_query` returns. Closed by: MEDULLA-UNIFIED-DATA-PLANE-R038.6.2
- R-10: R030.3 said no served caller exists, but `handle_approve` serves `ApproveEntityLink`. Its line numbers were stale, and `ALREADY_APPROVED` comes only from a direct `approve` call. Closed by: MEDULLA-UNIFIED-DATA-PLANE-R030.3
- R-11: R024.2.1 cited stale runner lines and said rollback restores `Pending`. The code moves the stage to `RolledBack`. Closed by: MEDULLA-UNIFIED-DATA-PLANE-R024.2.1
- R-12: R765 cited `probe_word` at line 660 and stale dispatch lines. The code has `probe_word` at line 781. Closed by: MEDULLA-UNIFIED-DATA-PLANE-R765
- R-13: More than 200 caller-chain line citations had drifted, for example `dispatch_graph_op`, `handle_unified_query`, `handle_sql`, `dispatch_query_family` and `install_fragment_cache`. They now cite the current lines. Closed by: decided D-7
- R-14: R762.4 Trigger held 21 words. Closed by: MEDULLA-UNIFIED-DATA-PLANE-R762.4
- R-15: Two author instances worked this directory. A check found no duplicate row, matrix line, test entry or research section. Each row holds one clause set, and the second `Outcome` hit in R768.2.1 is `SpanOutcome::Ok`. Closed by: MEDULLA-UNIFIED-DATA-PLANE-R768.2.1
- R-16: C-6 to C-13 were checked against the code. Each holds as written and keeps its decision, D-4, D-5 or D-6. Closed by: decided D-5
- R-17: R711 now states the current state: the stream adapter files and re-exports are absent, and no clause was dropped. Closed by: MEDULLA-UNIFIED-DATA-PLANE-R711
- R-18: R750.754 now states the current state: the history module is absent, the guard test exists, and no clause was dropped. Closed by: MEDULLA-UNIFIED-DATA-PLANE-R750.754
- R-19: R765 part two now matches the code: `build_vectors` (`wire_vectors/mod.rs:221`) rebuilds every row, and no vector file exists. Closed by: MEDULLA-UNIFIED-DATA-PLANE-R765

## Competitive memory techniques: closed facts and verified entity pairs (R651.7.8, R030.13)

A specialist memory engine never deletes a fact it stops believing. It stamps the fact with the time it ended and the time the system retired it, so a question about the past still finds it. It also lets a language model confirm that two mentions name one entity after a candidate search, and it resolves pronouns inside the text window before it extracts.

Our engine closes edges that way for contradicted facts, but the re-extraction path still removes the claim, its atom and its links when a document is read again and a fact is gone, and entity resolution is specified but not yet wired into admission and has no way to use a caller's judgement for the pairs the scorer cannot settle. This section records how the two rows close those gaps and how the targets were derived.

## Grounding

- Entry point: `crates/medulla-server-graph/src/dispatch/graph_pipeline/native_routes.rs` (the `SourceIngest` route) for `MEDULLA-UNIFIED-DATA-PLANE-R651.7.8` and `MEDULLA-UNIFIED-DATA-PLANE-R030.13`.
- Caller: `admit_facts` in `crates/medulla-handler-ingest-repository/src/source_ingestion/facts.rs` and `admit_against_ontology` in `crates/medulla-handler-ingest-repository/src/source_ingestion/ontology_admission.rs`.
- Existing code: `supersede_claim`, `supersede_chunk_claims` and `supersede_removed_chunks` emit removals; `resolve_mentions` and `apply_resolution` in `crates/medulla-handler-ingest-repository/src/source_ingestion/entity_resolve.rs` score and act on candidate pairs; `InvalidateEdge` in `crates/medulla-graph-core/src/graph/txn_edges.rs` closes an edge.
- Existing rows: `MEDULLA-UNIFIED-DATA-PLANE-R651.7.7` (extraction and supersession), `MEDULLA-UNIFIED-DATA-PLANE-R030.9`, `MEDULLA-UNIFIED-DATA-PLANE-R030.11` and `MEDULLA-UNIFIED-DATA-PLANE-R030.12` (resolution), `MEDULLA-DURABLE-KERNEL-R078.1` and `MEDULLA-DURABLE-KERNEL-R079` (stamps and `AS OF`).
- Cross-repo rows: `SCION-SOURCE-INGEST-R931` (coreference before extraction) and `SCION-SOURCE-INGEST-R932` (the verifier helper).

## Assumptions

- A-1: closing nodes needs a durable node close method. Status: decided D-1. Decision: `InvalidateNode` mirrors `InvalidateEdge`, because the served write boundary refuses a caller that names `tx_to`.
- A-2: a fact restated after its closure re-opens the same claim node. Status: decided D-2. Decision: the claim id is a digest of the fact, so one id holds one open interval; the earlier closed interval is read from node history within `graph.node_history_revisions`.
- A-3: the fixture of 2,000 pairs stands in for real mentions. Status: decided D-3. Decision: a seeded generator writes the pairs and labels, so the gate is repeatable; the targets are replaced by a measurement on this platform.

## Gap sweep

- crud: MEDULLA-UNIFIED-DATA-PLANE-R651.7.8 (the close is an update of a blob and no row is created or deleted)
- consumers: MEDULLA-UNIFIED-DATA-PLANE-R030.13 (the caller's verifier helper in the SDK)
- config: MEDULLA-UNIFIED-DATA-PLANE-R030.13 (two band knobs with defaults and bounds)
- docs: MEDULLA-UNIFIED-DATA-PLANE-R651.7.8 and MEDULLA-UNIFIED-DATA-PLANE-R030.13 (the capability rows)
- observability: MEDULLA-UNIFIED-DATA-PLANE-R651.7.8 (closure metric) and MEDULLA-UNIFIED-DATA-PLANE-R030.13 (verify metric)
- security-privacy: MEDULLA-UNIFIED-DATA-PLANE-R030.13 (a verdict of another tenant is ignored)
- performance: MEDULLA-UNIFIED-DATA-PLANE-R030.13 (15 ms per mention at 1,000,000 entities) and MEDULLA-UNIFIED-DATA-PLANE-R651.7.8 (2 ms per claim close)
- deploy: n/a: engine code and one additive wire change
- non-goals: n/a: coreference belongs to the SDK extraction client

## Contradictions

- same-repo: R651.7.7 says a claim read from no remaining chunk is removed; R651.7.8 replaces that rule and R651.7.7 keeps the extraction wiring.
- cross-repo-index: none found; `SCION-SOURCE-INGEST-R931` and `SCION-SOURCE-INGEST-R932` are the only consumers.
- constitution: none found; the engine calls no model and keeps history.
- ecosystem-boundaries: none found; the SDK holds the model call and the coreference step.

## Alternatives

- Keep removing dropped facts and rely on branch history. Rejected: history of a graph branch is not the history of one fact, and a time-travel read of a fact would fail.
- Resolve every uncertain pair with a model inside the engine. Rejected: the engine holds no model, and a replay would not give the same bytes.
- Resolve pronouns in the engine before extraction. Rejected: the extraction client owns the text window and the model.

Target derivation. The second extraction drops exactly one fact, so the gate counts one claim, one atom and three links closed, which makes any leftover removal visible. The 0.97 precision with a perfect verifier sits at the level of the existing 1,000-mention gate; the recall of 0.92 is the share of true matches that the scorer plus the verifier can reach when 20 percent of the negatives are hard. Without a verifier the floors are lower (0.95 and 0.85) because the fixture is harder than the existing one, with typos and abbreviations. The 15 ms budget is one blocking lookup, one full-text lookup, one neighbour search and one scoring call per mention.

## Review

- Author: the memory-gap spec lane
## Fleet event record (R760.7, R760.8)

## Grounding

- Entry point: served `CreateNodeIfAbsent` and `Method::IncidentCorrelate` (`crates/medulla-server-router-arms/src/dispatch/incident.rs`).
- Existing rows: `MEDULLA-UNIFIED-DATA-PLANE-R760.3` (correlate), `MEDULLA-DURABLE-KERNEL-R039.2` (control lease checks), `MEDULLA-OBSERVE-R008` (retention sweep pattern).
- Cross-repo row: `ARBORA-OPS-R999` (the receiver writes the event) and `ARBORA-OPS-R069`.

## Assumptions

- A-1: the fingerprint of the alert manager is stable for one alert across repeats. Status: resolved-by-fact the alert manager v4 payload field `fingerprint`.

## Gap sweep

- crud: MEDULLA-UNIFIED-DATA-PLANE-R760.7 (create, status update, prune)
- consumers: MEDULLA-DECISION-ENGINE-R911.2 (case admission reads the event)
- config: MEDULLA-UNIFIED-DATA-PLANE-R760.7 (retention knob)
- docs: n/a: the label is documented by the observability pack
- observability: MEDULLA-UNIFIED-DATA-PLANE-R760.6 (correlate budget)
- security-privacy: MEDULLA-UNIFIED-DATA-PLANE-R760.7 (no raw payload kept)
- performance: MEDULLA-UNIFIED-DATA-PLANE-R760.6
- deploy: n/a: engine code only
- non-goals: n/a: incident status stays with `IncidentSetStatus`

## Contradictions

- same-repo: none found.
- cross-repo-index: `ARBORA-OPS-R069` holds; arbora writes events, not incidents. Resolution: resolved `ARBORA-OPS-R069`.
- constitution: none found.
- ecosystem-boundaries: none found; medulla owns records.

## Alternatives

- Keep raw payloads for audit. Rejected: payloads can hold secrets and the record keeps normalized fields only.

## Review

- Author: the native monitoring lane
- Reviewer: pending
