//! Layer: contract.
//! medulla-attached-source-types: The outside sources that can be attached: databases, lakes and files, their dialects and credentials.
//! Budget: 15,000 lines of Rust.

/// MEDULLA-UNIFIED-DATA-PLANE-R015.2.2.3 - the one check of files a foreign source may read.
pub mod allowed_files;
/// MEDULLA-UNIFIED-DATA-PLANE-R014.1 — typed model distinguishing the MySQL and
/// MariaDB attached-source dialect entries. See module docs.
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod attached_source_dialect;
/// MEDULLA-UNIFIED-DATA-PLANE-R012.1 — typed model for governed attached-source write-back.
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod attached_source_governance;
/// MEDULLA-UNIFIED-DATA-PLANE-R017.1 — typed ClickHouse attached-source catalog
/// model, with its change-capture capability always reported as the
/// explicit Unsupported value. Pure data; the HTTP/native client connection
/// is a later child.
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod clickhouse_attached_catalog;
/// MEDULLA-UNIFIED-DATA-PLANE-R019.1 — typed inferred-shape catalog for an attached
/// MongoDB/DocumentDB source. Pure data; the native-driver connection and
/// change-stream capture are later children.
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod document_source_catalog;
/// The module `external_schema`.
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod external_schema;
/// GOC-10 — canonical SQL table / lake catalog authority wire types
/// (`CatalogEntry`/`TableSchemaVersion`/`PartitionManifest`/`LakeSnapshot`/
/// `QualityReportRef`/`TableChange`). Pure serde, no dep — unconditional like
/// `acl`/`mutation_batch`, since it adds no `protocol::Method` variant (the durable
/// store + REST projection that would carry these records over the wire is
/// GOC-10-W03/W05, not yet implemented).
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod lake_catalog;
/// MEDULLA-UNIFIED-DATA-PLANE-R016.1 — typed SQL Server attached-source catalog
/// model: two-part schema.table entries and the bracket-quoting identifier
/// refusal. Pure data; the tiberius connection and T-SQL rendering are later
/// children.
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod mssql_attached_catalog;
/// MEDULLA-UNIFIED-DATA-PLANE-R016.2.1 — MSSQL adapter skeleton: typed connection
/// config → tiberius-shaped driver config, with a connect refusal path that
/// needs no live server. T-SQL rendering and LSN-polled CDC/Change Tracking
/// capture are R016.2.2+.
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod mssql_driver_connection;
/// MEDULLA-UNIFIED-DATA-PLANE-R014.2.1 — MySQL/MariaDB adapter skeleton: typed
/// connection config → sqlx-shaped driver config, with a connect refusal
/// path that needs no live database. Binlog/GTID capture and the per-engine
/// conformance entries are R014.2.2+.
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod mysql_mariadb_connection;
/// Typed RDF input and the ontology inspection view, so orchestration callers
/// never build or parse RDF text themselves.
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod ontology_inspection;
/// MEDULLA-FEDERATED-QUERY-R043.3 — the ports a remote engine may be reached on.
pub mod outbound_host;
/// MEDULLA-UNIFIED-DATA-PLANE-R027.1 — typed Postgres compatibility-feature
/// inventory and fix-proof shape, refusing a fix recorded without a complete
/// captured-traffic/failing-test/passing-test proof. Pure data;
/// implementing each proven feature is a later child.
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod pg_compat_feature;
/// MEDULLA-UNIFIED-DATA-PLANE-R028.1 — typed Postgres-equivalence differential
/// deviation baseline, refusing a baseline update that drops a deviation
/// without an explicit resolution record (no self-updating baseline). Pure
/// data; running the regression/SQLancer/captured-traffic corpora is a
/// later child.
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod pg_diff_baseline;
/// MEDULLA-UNIFIED-DATA-PLANE-R025.1 — typed pgrx companion-extension spike
/// decision record, refusing an outcome recorded without evidence for every
/// declared scope area. Pure data; running the spike and the ADR review are
/// later children.
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod pgrx_spike;
/// MEDULLA-UNIFIED-DATA-PLANE-R025.3.1 — adapter skeleton reviewing a recorded
/// pgrx spike decision into an approved ADR record, refusing an invalid
/// decision, an empty reviewer, or an empty ADR title. Filing the ADR
/// document itself is a later child.
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod pgrx_spike_review;
/// MEDULLA-UNIFIED-DATA-PLANE-R013.1 — Postgres attached-source adapter config and
/// type-mapping typed model (connect/catalog/capture wiring is a later slice).
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod postgres_adapter;
/// MEDULLA-UNIFIED-DATA-PLANE-R018.1 — typed Oracle/Db2 attached-source catalog
/// model: double-quoted identifier refusal and the Debezium-captured-table
/// primary-key refusal. Pure data; the driver/ODBC connection and Debezium
/// bridge wiring are later children.
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod relational_attached_catalog;
/// The module `remote_engine_ports`.
pub mod remote_engine_ports;
/// MEDULLA-FEDERATED-QUERY-R724 — authorization-segmented schema boundary records
/// and the `Method::SchemaProjections` ops.
pub mod schema_boundary;
/// MEDULLA-UNIFIED-DATA-PLANE-R004 — bounded, policy-gated column-sampling budget
/// for deterministic schema inference.
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod schema_inference;
/// The module `source_credentials`.
pub mod source_credentials;
/// MEDULLA-FEDERATED-QUERY-R043.1 — refusals of a source whose connection needs a setting.
pub mod source_refusals;
/// MEDULLA-UNIFIED-DATA-PLANE-R015.1 — typed SQLite attached-source catalog model:
/// WITHOUT ROWID handling and its WAL-tailing/watermark capture-mode
/// refusal. Pure data; the live read-only attach and real capture are later
/// children.
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod sqlite_attached_catalog;
/// MEDULLA-UNIFIED-DATA-PLANE-R015.2.1 — SQLite live-attach adapter skeleton:
/// typed attach config → read-only driver open config, refusing an
/// immutable open mode paired with a change-capture mode. No file I/O; real
/// WAL-frame tailing/watermark polling is R015.2.2+.
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod sqlite_live_attach;
