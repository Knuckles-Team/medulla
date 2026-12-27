//! Wire-agnostic SQL execution core (CONCEPT:MEDULLA-KG.compute.subsystems-reference) — the multi-wire keystone.
//!
//! ## What this is
//! This module extracts the WIRE-NEUTRAL half of a database wire protocol out of the
//! Postgres shim (`medulla_server::pgwire`) so that EVERY present and future wire
//! (Postgres today; SQLite/MySQL/MSSQL in Phase J — MEDULLA-075/076/077; an AMQP/broker
//! wire in Phase Y) reuses ONE `classify → dispatch → exec` path against the engine.
//!
//! The split is:
//!   * **wire-neutral (here):** the per-connection session state (current graph,
//!     authenticated actor, the mixed-store transaction buffers), and the whole
//!     `execute → classify → read/write/DDL dispatch → RowSet-or-tag` pipeline. A
//!     read reuses the EXACT DataFusion path `Method::Sql` uses; a write is routed
//!     through the engine's `GraphTxn` + durability path. The result is a
//!     wire-NEUTRAL [`WireOutcome`] (a typed result set, a command tag, a
//!     transaction-status change, or a copy-in request) and a wire-NEUTRAL
//!     [`WireError`] (a SQLSTATE + message).
//!   * **wire-specific (each wire's own module):** the listener + framing, the
//!     handshake/auth, parameter binding, and the encoding of a [`WireOutcome`] into
//!     that protocol's bytes (OIDs, `DataRow`s, tags, error frames). For Postgres
//!     that adapter is `medulla_server::pgwire`, which is now a THIN shim over
//!     [`WireSession`].
//!
//! ## The [`WireProtocol`] trait — the seam
//! [`WireProtocol`] is the contract a wire drives: latch the connection's startup
//! identity, ask the current graph / txn / actor, and `execute` one complete literal
//! SQL statement into a [`WireOutcome`]. [`WireSession`] is the one concrete
//! implementation (shared by all wires).
//!
//! ## Adding a new wire (Phase J / Phase Y)
//! A new wire lives in its own module (e.g. `src/server/mysqlwire/`) and:
//!   1. Holds an `Arc<WireSession>` (built with [`WireSession::new`]).
//!   2. Runs its own listener + protocol handshake + auth, mapping the authenticated
//!      identity to an engine actor. A request cannot execute until that binding exists.
//!   3. On each statement: (optionally) substitute its own parameter form into a
//!      literal SQL string, then call [`WireProtocol::execute`] and encode the
//!      returned [`WireOutcome`] / [`WireError`] into its own wire bytes.
//!
//! NOTHING in the classify/dispatch/exec/txn/durability path is reimplemented — the
//! new wire only adds framing + encoding. This is the MEDULLA-074 promise.

#[cfg(feature = "federation")]
use medulla_server_ops::api::query_txn::ForeignStateExt;
use std::future::Future;
use std::path::Path;
use std::sync::Arc;

use async_trait::async_trait;
use tokio::sync::RwLock;

use medulla_sql_lang::sql::classify::AlterTableAction;

use medulla_sql_lang::sql::classify::AlterTablePlan;

use medulla_table_catalog::ann_plan::AnnIndexPlan;
use medulla_table_catalog::IndexPlan;

use medulla_tables::schema::Column;

use medulla_tables::schema::ColumnType;

use medulla_sql_lang::sql::pgfamily::ContinuousAggPlan;

use medulla_sql_lang::sql::classify::CopyFormat;

use medulla_sql_lang::sql::classify::CopyPlan;

use medulla_sql_lang::sql::classify::CreateFunctionPlan;

use medulla_sql_lang::sql::classify::CreateTablePlan;

use medulla_sql_lang::sql::classify::CreateViewPlan;

use medulla_sql_lang::sql::classify::DeleteNodes;

use medulla_sql_lang::sql::classify::DeleteNodesJoin;

use medulla_sql_lang::sql::classify::DeleteTable;

use medulla_sql_lang::sql::classify::DropFunctionPlan;

use medulla_sql_lang::sql::classify::DropTablePlan;

use medulla_sql_lang::sql::classify::DropViewPlan;

use medulla_table_catalog::ann_plan::HypertablePlan;

use medulla_table_catalog::IndexCatalogTxnOp;

use medulla_sql_lang::sql::classify::InsertNodes;

use medulla_sql_lang::sql::classify::InsertNodesSelect;

use medulla_sql_lang::sql::classify::InsertSelect;

use medulla_sql_lang::sql::classify::InsertTable;

use medulla_sql_lang::sql::classify::OnConflict;

use medulla_sql_lang::sql::classify::OnConflictAction;

use medulla_sql_lang::sql::typed_result::PgColType;

use medulla_table_catalog::PropertyGraphTxnOp;

use medulla_sql_lang::sql::classify::StatementKind;

use medulla_tables::schema::TableSchema;

use medulla_table_store::tables::TableStore;

use medulla_table_catalog::TableTxn;

use medulla_table_catalog::TxnOp;

use medulla_sql_lang::sql::typed_result::TypedColumn;

use medulla_sql_lang::sql::typed_result::TypedQueryResult;

use medulla_sql_lang::sql::classify::UpdateNodes;

use medulla_sql_lang::sql::classify::UpdateNodesJoin;

use medulla_sql_lang::sql::classify::UpdateTable;

use medulla_sql_lang::sql::classify::WhereEq;

use medulla_isolation::isolation::AccessLevel;
use medulla_protocol_types::protocol::Request;
use medulla_server_api::state::ServerState;
use medulla_server_api_knob_config::carrier::CarrierAuthority;

pub mod activity;
mod seam;
pub use seam::WireSeam;
mod copy_out;
mod matview;
pub mod projection;
pub mod sqlstate;

// ── wire-neutral currency ────────────────────────────────────────────────────

/// A wire-NEUTRAL execution error (CONCEPT:MEDULLA-KG.compute.subsystems-reference): a SQLSTATE `code` + a `message`.
/// Each wire maps this to its own error frame. Postgres maps it 1:1 to a
/// `PgWireError::UserError(ErrorInfo{ severity:"ERROR", code, message })`, so the
/// exact SQLSTATE and text a client sees are preserved byte-for-byte.
#[derive(Debug, Clone)]
pub struct WireError {
    /// The SQLSTATE code (e.g. `58000` system error, `25P02` aborted-txn, `42501`
    /// insufficient-privilege).
    pub code: String,
    /// The human-readable error message.
    pub message: String,
}

impl std::fmt::Display for WireError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "[{}] {}", self.code, self.message)
    }
}

impl std::error::Error for WireError {}

/// The wire-neutral result alias for the execution core.
pub type WireResult<T> = Result<T, WireError>;

/// The wire-NEUTRAL outcome of executing one statement (CONCEPT:MEDULLA-KG.compute.subsystems-reference). Each wire
/// encodes this into its own protocol bytes; the core never constructs
/// protocol-specific responses.
#[derive(Debug)]
pub enum WireOutcome {
    /// A result set (a read, or a `RETURNING` write). The wire encodes the typed
    /// rows in its own row format.
    Rows(TypedQueryResult),
    /// A command completed with a `tag` (e.g. `SET`, `CREATE TABLE`, `INSERT`) and an
    /// optional affected-row count.
    Command {
        /// The command tag.
        tag: &'static str,
        /// The affected-row count, when the command reports one.
        rows: Option<usize>,
    },
    /// `BEGIN` — a transaction started (the wire reports its "in transaction" status).
    TxnStart,
    /// `COMMIT`/`ROLLBACK` — a transaction ended (`tag` distinguishes which).
    TxnEnd {
        /// `COMMIT` or `ROLLBACK`.
        tag: &'static str,
    },
    /// `COPY … FROM STDIN` — the wire enters bulk copy-in mode. `format_code` is the
    /// pg copy format (0 = text/csv, 1 = binary) and `num_columns` the target column
    /// count; the resolved copy target is stashed in the session (see
    /// [`WireSession::take_copy_state`]).
    CopyIn {
        /// The copy wire format code (0 text/csv, 1 binary).
        format_code: i8,
        /// The number of target columns.
        num_columns: usize,
    },
    /// `COPY … TO STDOUT` — the rows, already encoded one `CopyData` payload each
    /// (a header line first when requested). `format_code` is 0 (text and csv).
    CopyOut {
        /// The copy wire format code (0 text/csv).
        format_code: i8,
        /// The number of columns.
        num_columns: usize,
        /// One encoded line per payload.
        lines: Vec<Vec<u8>>,
    },
}

impl WireOutcome {
    /// A command tag with no row count.
    pub fn command(tag: &'static str) -> Self {
        WireOutcome::Command { tag, rows: None }
    }

    /// A command tag with an affected-row count.
    pub fn command_rows(tag: &'static str, rows: usize) -> Self {
        WireOutcome::Command {
            tag,
            rows: Some(rows),
        }
    }
}

/// The wire-agnostic contract every wire drives (CONCEPT:MEDULLA-KG.compute.subsystems-reference). A wire owns its
/// framing/auth/encoding; the query semantics live entirely behind this trait.
#[async_trait]
pub trait WireProtocol: Send + Sync {
    /// The connection's currently-selected graph.
    fn current_graph(&self) -> String;
    /// Whether a multi-statement transaction is currently open.
    fn in_txn(&self) -> bool;
    /// The authenticated actor (engine `agent_id`) for this connection. `None`
    /// is observable only while the transport object is still unbound; execution
    /// rejects that state before admission, ACL evaluation, or data access.
    fn actor(&self) -> Option<String>;
    /// One-time: latch the target graph (`database`) from handshake metadata.
    /// Identity is bound separately, and only after the protocol's cryptographic
    /// authentication succeeds. Idempotent.
    fn resolve_startup(&self, user: Option<String>, database: Option<String>);
    /// Execute one COMPLETE literal SQL statement (any wire-specific parameter form
    /// already substituted) through the shared classify → dispatch → exec pipeline,
    /// producing a wire-neutral [`WireOutcome`].
    async fn execute(&self, sql: &str) -> WireResult<WireOutcome>;
}

// ── errors ───────────────────────────────────────────────────────────────────

/// Map an internal engine error string to a wire user error. A typed `<CODE>: `
/// prefix selects its SQLSTATE from the one table in [`sqlstate`]; anything else is
/// SQLSTATE 58000 (system error) — keeps clients reporting a clean message instead of a drop.
pub fn user_err(msg: impl Into<String>) -> WireError {
    let message = msg.into();
    WireError {
        code: sqlstate::sqlstate_of_message(&message).to_owned(),
        message,
    }
}

/// `answer`, where a commit that was refused because the actor lost a right says what the
/// statement stored before (MEDULLA-IDENTITY-R760.29).
fn with_stored_steps<T>(answer: WireResult<T>) -> WireResult<T> {
    answer.map_err(|error| {
        medulla_server_api::request_scope::refused_for_rights().map_or(error, user_err)
    })
}

/// The "current transaction is aborted" error (SQLSTATE 25P02, CONCEPT:MEDULLA-KG.compute.kg-transaction-is-pinned) —
/// what a SQL client is told for every statement issued inside a failed transaction
/// block until it is ended with COMMIT/ROLLBACK.
pub(crate) fn aborted_txn_err() -> WireError {
    WireError {
        code: "25P02".to_owned(),
        message: "current transaction is aborted, commands ignored until end of transaction block"
            .to_owned(),
    }
}

/// The mutual-exclusion guard of [`WireSession::run_commit`]: only the
/// CROSS-MODAL + user-table combination is unimplemented (the cross-modal commit
/// path returns before ever reaching the sequenced user-table commit, so a staged
/// `table_txn` would be silently dropped); plain graph-node ops + user-table ops
/// are NOT mutually exclusive and are committed sequenced instead.
fn run_commit_reject_mixed_xmodal(has_table_ops: bool, has_xmodal: bool) -> WireResult<()> {
    if has_table_ops && has_xmodal {
        return Err(user_err(
            "one SQL transaction cannot mix a cross-modal write and user-table durability domains",
        ));
    }
    Ok(())
}

/// Map a standard SQL isolation-level spelling onto the engine's ACTUAL
/// levels (CONCEPT:MEDULLA-KG.txn.serializable-zero-cost — NE-005). `SERIALIZABLE` maps 1:1 (this engine really has
/// one). `REPEATABLE READ` / `READ COMMITTED` / `READ UNCOMMITTED` all map
/// onto `Snapshot` — never a downgrade: Postgres' OWN `REPEATABLE READ`
/// already IS snapshot isolation (not the stricter textbook definition), and
/// giving MORE protection than a weaker request asked for is standard SQL
/// behavior — Postgres itself silently upgrades `READ UNCOMMITTED` to `READ
/// COMMITTED` for the identical reason. Anything else is REJECTED with a
/// typed error (SQLSTATE `0A000`, feature_not_supported) — an isolation
/// level this engine cannot actually provide is NEVER silently accepted and
/// quietly downgraded.
fn parse_sql_isolation_level(text: &str) -> WireResult<medulla_server_api::txn::IsolationLevel> {
    let norm = text
        .trim()
        .trim_end_matches(';')
        .trim()
        .to_ascii_uppercase();
    // `SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY` (the first statement of a
    // `pg_dump`): the level is the first mode; the access mode that follows only declares the
    // transaction's intent, and a dump issues no write.
    let level = norm.split(',').next().unwrap_or_default();
    let collapsed = level.split_whitespace().collect::<Vec<_>>().join(" ");
    match collapsed.as_str() {
        "SERIALIZABLE" => Ok(medulla_server_api::txn::IsolationLevel::Serializable),
        "REPEATABLE READ" | "READ COMMITTED" | "READ UNCOMMITTED" => {
            Ok(medulla_server_api::txn::IsolationLevel::Snapshot)
        }
        other => Err(WireError {
            code: "0A000".to_string(),
            message: format!("isolation level '{other}' is not supported by this engine"),
        }),
    }
}

/// Extract an inline `ISOLATION LEVEL <level>` clause from a `BEGIN`/`START
/// TRANSACTION` statement's raw text (CONCEPT:MEDULLA-KG.txn.serializable-zero-cost — NE-005). `medulla_sql::sql::classify`
/// already accepts `Statement::StartTransaction { .. }` regardless of its
/// `modes` (a `sqlparser` field it discards — see `classify.rs`, owned by a
/// different track), so the clause parses fine there but is never surfaced;
/// this local, purely textual re-scan is the only change wire/mod.rs needs to
/// read it. `None` when the statement has no isolation clause at all (a bare
/// `BEGIN`); `Some(Err(..))` for an unsupported spelling.
fn parse_begin_isolation_clause(
    sql: &str,
) -> Option<WireResult<medulla_server_api::txn::IsolationLevel>> {
    let upper = sql.to_ascii_uppercase();
    let idx = upper.find("ISOLATION LEVEL")?;
    let rest = &sql[idx + "ISOLATION LEVEL".len()..];
    // Stop at the next clause keyword/separator — the level name itself is
    // one or two words (`SERIALIZABLE`, `REPEATABLE READ`, …).
    let end = rest.find([',', ';']).unwrap_or(rest.len());
    Some(parse_sql_isolation_level(&rest[..end]))
}

/// Best-effort extraction of `<col> = '<value>'` equality filters on a
/// label-shaped column (`type`/`label`/`labels`) from a read statement's raw
/// SQL text (CONCEPT:MEDULLA-KG.txn.serializable-zero-cost — NE-005 auto predicate tracking). This mirrors the ONE
/// predicate shape [`medulla_server::txn::PredicateRead`] can express
/// (`get_nodes_by_label`), so a SQL `SERIALIZABLE` transaction's own reads
/// seed genuine phantom protection for exactly the reads the engine's
/// commit-time predicate check can protect. A read outside this shape
/// (arbitrary `WHERE`, a join, an aggregate) is simply NOT captured here —
/// this can only ADD protection beyond `Snapshot`, never remove it, so it
/// never turns a `SERIALIZABLE` request into a silent `Snapshot` lie; it
/// documents the actual (narrower-than-general-SQL) coverage instead of
/// over-claiming it. Char-indexed (never byte-slices mid-codepoint) so a
/// non-ASCII value never panics.
fn extract_label_predicates(sql: &str) -> Vec<String> {
    let chars: Vec<(usize, char)> = sql.char_indices().collect();
    let n = chars.len();
    let mut out = Vec::new();
    let mut i = 0;
    while i < n {
        let Some(col) = matching_label_column(&chars, i, n) else {
            i += 1;
            continue;
        };
        let col_len = col.chars().count();
        let before_ok = i == 0 || !(chars[i - 1].1.is_alphanumeric() || chars[i - 1].1 == '_');
        let j = skip_whitespace(&chars, i + col_len, n);
        if before_ok && j < n && chars[j].1 == '=' {
            if let Some((value, next_i)) = extract_quoted_value(&chars, sql, j + 1, n) {
                out.push(value);
                i = next_i;
                continue;
            }
        }
        i += col_len;
    }
    out
}

const LABEL_PREDICATE_COLUMNS: [&str; 3] = ["labels", "label", "type"];

/// Case-insensitive, char-indexed match of one of [`LABEL_PREDICATE_COLUMNS`]
/// starting at `i` — the column-name-recognition half of
/// [`extract_label_predicates`].
fn matching_label_column(chars: &[(usize, char)], i: usize, n: usize) -> Option<&'static str> {
    LABEL_PREDICATE_COLUMNS.iter().copied().find(|col| {
        let len = col.chars().count();
        i + len <= n
            && chars[i..i + len]
                .iter()
                .zip(col.chars())
                .all(|((_, c), cc)| c.eq_ignore_ascii_case(&cc))
    })
}

/// Advance past whitespace starting at `j`.
fn skip_whitespace(chars: &[(usize, char)], mut j: usize, n: usize) -> usize {
    while j < n && chars[j].1.is_whitespace() {
        j += 1;
    }
    j
}

/// After a matched `col =`, at index `after_eq` (just past the `=`): skip
/// whitespace, then — if a `'...'` literal follows — return its inner text and the
/// index just past the closing quote. `None` when no complete quoted literal
/// starts here (no opening quote, or an unterminated one).
fn extract_quoted_value(
    chars: &[(usize, char)],
    sql: &str,
    after_eq: usize,
    n: usize,
) -> Option<(String, usize)> {
    let k = skip_whitespace(chars, after_eq, n);
    if k >= n || chars[k].1 != '\'' {
        return None;
    }
    let val_start = k + 1;
    let mut e = val_start;
    while e < n && chars[e].1 != '\'' {
        e += 1;
    }
    if e >= n {
        return None;
    }
    let start_byte = chars[val_start].0;
    let end_byte = chars[e].0;
    Some((sql[start_byte..end_byte].to_string(), e + 1))
}

/// Resolve a classify `ColumnDef` (raw SQL type spelling) into a store [`Column`].
pub(crate) fn to_store_columns(
    cols: &[medulla_sql_lang::sql::classify::ColumnDef],
) -> WireResult<Vec<Column>> {
    medulla_sql::columns_from_defs(cols).map_err(user_err)
}

/// Lower a decoded `ALTER TABLE` plan into the matching buffered [`TxnOp`] (CONCEPT:MEDULLA-KG.query.register-user-tables-alongside
/// ADD COLUMN + CONCEPT:MEDULLA-KG.query.rename-table-moves-catalog the rest), so a `BEGIN … ALTER … COMMIT` applies it in the
/// SAME redb write txn as the surrounding statements.
pub(crate) fn alter_txn_op(plan: AlterTablePlan) -> WireResult<TxnOp> {
    let table = plan.name;
    let op = match plan.action {
        AlterTableAction::AddColumn(col) => {
            let column = to_store_columns(std::slice::from_ref(&col))?
                .into_iter()
                .next()
                .expect("one column");
            TxnOp::AddColumn { table, column }
        }
        AlterTableAction::DropColumn { column, if_exists } => TxnOp::DropColumn {
            table,
            column,
            if_exists,
        },
        AlterTableAction::RenameColumn { from, to } => TxnOp::RenameColumn { table, from, to },
        AlterTableAction::RenameTable { new_name } => TxnOp::RenameTable { table, new_name },
        AlterTableAction::AlterColumnType { column, new_type } => TxnOp::AlterColumnType {
            table,
            column,
            new_type: ColumnType::parse(&new_type).map_err(user_err)?,
        },
        AlterTableAction::DropConstraint {
            constraint,
            if_exists,
        } => TxnOp::DropConstraint {
            table,
            constraint,
            if_exists,
        },
        // MEDULLA-DURABLE-KERNEL-R035.2: pg_restore replays `pg_dump`'s
        // `ALTER TABLE … ADD CONSTRAINT …` through the same buffered op the store's
        // own `add_constraint` serves (it re-validates existing rows).
        AlterTableAction::AddConstraint(constraint) => TxnOp::AddConstraint { table, constraint },
    };
    Ok(op)
}

/// Authorize (and, for `Insert`/`Update`/`Delete`, RLS-rewrite in place) every op
/// in a buffered [`TableTxn`] BEFORE it may reach `TableStore::commit_txn_batch`
/// (CONCEPT:NE-046 — MEDULLA-WIRE-CATALOG). A `TableTxn` commits as ONE atomic redb
/// write mixing potentially heterogeneous ops across DIFFERENT tables (e.g. a
/// `BEGIN … CREATE TABLE … ; INSERT … ; COMMIT` block), so authorization must be
/// resolved for the WHOLE batch up front: a denial on any single op returns
/// `Err` here with NOTHING committed, matching the batch's own all-or-nothing
/// atomicity — there is no way to "partially" authorize a batch that already
/// started writing.
///
/// Privilege map (the minimum privilege for what each op actually does):
///   * `CreateTable` — no privilege check (first-writer-wins for a brand-new
///     table name); its schema is returned so the caller registers ownership
///     before releasing the source-authority capability. An exact durable
///     replay repairs an interrupted registration without granting a different
///     operation authority over the table.
///   * `DropTable`, every `AlterTable` action (`AddColumn`/`DropColumn`/
///     `RenameColumn`/`RenameTable`/`AlterColumnType`/`DropConstraint`/
///     `AddConstraint`), `PutAnnIndex`, `PutHypertable`, and
///     `DropAnnIndexesForColumn` — schema-shaped changes to a named table, all
///     mapped to `SqlPrivilege::Alter` on that table.
///   * `Insert` — `SqlPrivilege::Insert`, RLS-stamped.
///   * `Update` — `SqlPrivilege::Update`, RLS-scoped (WHERE) and RLS-forced (SET).
///   * `Delete` — `SqlPrivilege::Delete`, RLS-scoped (WHERE).
///   * `CreateView`/`DropView`/`CreateExtension`/`DropExtension`/
///     `CreateFunction`/`DropFunction` — catalog-WIDE objects with no per-table
///     owner in this ACL's data model (unlike a table, a view/extension/function
///     name has no `__eg_sql_owners__` row to check). Gated to
///     `authority.is_admin()` — the conservative,
///     fail-closed default, since allowing ANY tenant actor to install a
///     tenant-WIDE catalog object (one actor's function every other actor's SQL
///     can now invoke; one actor's extension enabled tenant-wide) would be a new
///     cross-actor side effect the OLD per-owner-file layout never allowed at
///     all. A real per-object ownership model for these is a follow-up, not a
///     silent gap.
pub fn authorize_table_txn(
    source: &medulla_server_auth::sql_catalog_acl::SqlSourceAuthorityWrite<'_, '_>,
    table_store: &TableStore,
    txn: &mut TableTxn,
    committed_replay: bool,
) -> WireResult<Vec<TableSchema>> {
    let authority = source.authority();
    let mut created_tables = Vec::new();
    let mut provisional_creates = std::collections::HashMap::new();
    for op in txn.ops.iter_mut() {
        authorize_table_txn_op(
            source,
            authority,
            table_store,
            op,
            committed_replay,
            &mut provisional_creates,
            &mut created_tables,
        )?;
    }
    Ok(created_tables)
}

/// One [`TxnOp`]'s worth of [`authorize_table_txn`]: dispatch to the per-op-kind
/// authorization, which may mutate `op` in place (RLS stamping on
/// Insert/Update/Delete) and/or `provisional_creates`/`created_tables` (CreateTable/
/// DropTable's batch-local capability bookkeeping).
fn authorize_table_txn_op(
    source: &medulla_server_auth::sql_catalog_acl::SqlSourceAuthorityWrite<'_, '_>,
    authority: &CarrierAuthority,
    table_store: &TableStore,
    op: &mut TxnOp,
    committed_replay: bool,
    provisional_creates: &mut std::collections::HashMap<
        String,
        medulla_server_auth::sql_catalog_acl::ProvisionalCreateAuthority,
    >,
    created_tables: &mut Vec<TableSchema>,
) -> WireResult<()> {
    match op {
        TxnOp::CreateTable {
            schema,
            if_not_exists,
        } => authorize_create_table(
            source,
            table_store,
            schema,
            *if_not_exists,
            committed_replay,
            provisional_creates,
            created_tables,
        ),
        TxnOp::DropTable { name, .. } => {
            authorize_drop_table(source, name, provisional_creates, created_tables)
        }
        TxnOp::AddColumn { table, .. }
        | TxnOp::DropColumn { table, .. }
        | TxnOp::RenameColumn { table, .. }
        | TxnOp::AlterColumnType { table, .. }
        | TxnOp::DropConstraint { table, .. }
        | TxnOp::AddConstraint { table, .. } => {
            authorize_alter_like(source, authority, table, provisional_creates)
        }
        TxnOp::RenameTable { table, .. } => {
            authorize_rename_table(source, table, provisional_creates)
        }
        TxnOp::IndexCatalog(index) => {
            authorize_index_catalog_op(source, authority, index, provisional_creates)
        }
        TxnOp::Insert {
            table,
            col_order,
            rows,
        } => authorize_insert_op(
            source,
            authority,
            table,
            col_order,
            rows,
            provisional_creates,
        ),
        TxnOp::Update {
            table,
            set,
            selector,
        } => authorize_update_op(source, authority, table, set, selector, provisional_creates),
        TxnOp::Delete { table, selector } => {
            authorize_delete_op(source, authority, table, selector, provisional_creates)
        }
        // A materialized view's spec belongs to its result table, so it follows
        // that table's ownership (the ALTER privilege) like a trigger does
        // (MEDULLA-ENGINE-PARITY-R014.1).
        TxnOp::PutMatView { spec } => {
            authorize_alter_like(source, authority, &spec.name, provisional_creates)
        }
        TxnOp::DropMatView { name } => {
            authorize_alter_like(source, authority, name, provisional_creates)
        }
        TxnOp::CreateView { .. }
        | TxnOp::DropView { .. }
        | TxnOp::CreateExtension { .. }
        | TxnOp::DropExtension { .. }
        | TxnOp::CreateSequence { .. }
        | TxnOp::DropSequence { .. }
        | TxnOp::CreateFunction { .. }
        | TxnOp::DropFunction { .. } => authority
            .require_admin(
                "catalog-wide DDL (view/extension/function/property graph) over the shared tenant catalog",
            )
            .map_err(user_err),
        // A trigger belongs to one table, so it follows that table's ownership (the
        // ALTER privilege), not the shared catalog's administrator gate
        // (MEDULLA-ENGINE-PARITY-R012.2).
        TxnOp::CreateTrigger { spec } => {
            authorize_alter_like(source, authority, &spec.table, provisional_creates)
        }
        TxnOp::DropTrigger { table, .. } => {
            authorize_alter_like(source, authority, table, provisional_creates)
        }
        TxnOp::PropertyGraphDdl(graph) => {
            authorize_property_graph_op(authority, table_store, graph)
        }
    }
}

/// Property-graph DDL remains admin-only in the current single `public`
/// schema. Graph `SELECT` GRANT/REVOKE is instead owned by the graph owner (or
/// an administrator) and is bound to the exact object id persistence rechecks.
fn authorize_property_graph_op(
    authority: &CarrierAuthority,
    table_store: &TableStore,
    op: &PropertyGraphTxnOp,
) -> WireResult<()> {
    match op {
        PropertyGraphTxnOp::Create { .. }
        | PropertyGraphTxnOp::Alter { .. }
        | PropertyGraphTxnOp::Drop { .. } => authority
            .require_admin("property-graph DDL over the shared tenant catalog")
            .map_err(user_err),
        PropertyGraphTxnOp::GrantSelect {
            tenant_scope,
            name,
            expected_object_id,
            ..
        }
        | PropertyGraphTxnOp::RevokeSelect {
            tenant_scope,
            name,
            expected_object_id,
            ..
        } => {
            if tenant_scope != authority.tenant_scope() {
                return Err(user_err(
                    medulla_server_auth::sql_catalog_acl::ACCESS_DENIED,
                ));
            }
            let record = table_store
                .property_graph(tenant_scope, name)
                .map_err(user_err)?
                .filter(|record| &record.object_id == expected_object_id)
                .ok_or_else(|| user_err(medulla_server_auth::sql_catalog_acl::ACCESS_DENIED))?;
            if authority.is_admin() || record.owner.value() == authority.agent_id() {
                Ok(())
            } else {
                Err(user_err(
                    medulla_server_auth::sql_catalog_acl::ACCESS_DENIED,
                ))
            }
        }
    }
}

/// The index-catalog family of [`authorize_table_txn_op`]. Registering an ANN
/// index or a hypertable needs `Alter` on the target table, and dropping a
/// column's ANN indexes is authorized exactly like any other ALTER-shaped
/// change to a named table -- both unchanged from before the family was grouped.
#[cfg(feature = "query")]
fn authorize_index_catalog_op(
    source: &medulla_server_auth::sql_catalog_acl::SqlSourceAuthorityWrite<'_, '_>,
    authority: &CarrierAuthority,
    op: &IndexCatalogTxnOp,
    provisional_creates: &std::collections::HashMap<
        String,
        medulla_server_auth::sql_catalog_acl::ProvisionalCreateAuthority,
    >,
) -> WireResult<()> {
    use medulla_server_auth::sql_catalog_acl;
    use medulla_server_auth::sql_catalog_acl::SqlPrivilege;
    match op {
        IndexCatalogTxnOp::PutAnnIndex { plan } => {
            sql_catalog_acl::authorize_ddl(source, &plan.table, SqlPrivilege::Alter)
                .map_err(user_err)
        }
        IndexCatalogTxnOp::PutSecondaryIndex { plan } => {
            sql_catalog_acl::authorize_ddl(source, &plan.table, SqlPrivilege::Alter)
                .map_err(user_err)
        }
        IndexCatalogTxnOp::PutHypertable { plan } => {
            sql_catalog_acl::authorize_ddl(source, &plan.table, SqlPrivilege::Alter)
                .map_err(user_err)
        }
        IndexCatalogTxnOp::DropAnnIndexesForColumn { table, .. }
        | IndexCatalogTxnOp::DropIndex { table, .. } => {
            authorize_alter_like(source, authority, table, provisional_creates)
        }
    }
}

/// Whether `table` is covered by this exact batch's own not-yet-committed CREATE
/// (the batch-local capability [`authorize_create_table`] may have issued) — the
/// repeated `provisional_creates.get(table).is_some_and(...)` check shared by every
/// DDL/DML arm below.
fn is_provisionally_permitted(
    provisional_creates: &std::collections::HashMap<
        String,
        medulla_server_auth::sql_catalog_acl::ProvisionalCreateAuthority,
    >,
    authority: &CarrierAuthority,
    table: &str,
) -> bool {
    provisional_creates
        .get(table)
        .is_some_and(|capability| capability.permits(authority, table))
}

/// The `CreateTable` arm of [`authorize_table_txn_op`].
#[allow(clippy::too_many_arguments)]
fn authorize_create_table(
    source: &medulla_server_auth::sql_catalog_acl::SqlSourceAuthorityWrite<'_, '_>,
    table_store: &TableStore,
    schema: &TableSchema,
    if_not_exists: bool,
    committed_replay: bool,
    provisional_creates: &mut std::collections::HashMap<
        String,
        medulla_server_auth::sql_catalog_acl::ProvisionalCreateAuthority,
    >,
    created_tables: &mut Vec<TableSchema>,
) -> WireResult<()> {
    use medulla_server_auth::sql_catalog_acl;
    // A later DML op may use this exact batch-local capability only when this
    // non-idempotent create targets a physically absent table. Concurrent creators
    // are still serialized by redb's atomic `create_in`; one loser aborts the whole
    // batch.
    let physically_absent = table_store
        .get_schema(&schema.name)
        .map_err(user_err)?
        .is_none();
    // A committed replay is the sole case where a physically present but
    // still-unowned table may receive the same exact batch-local capability: the
    // durable receipt is bound to the owner, tenant, graph, operation id, and
    // hashed replay recipe.
    let owns_committed_create = committed_replay && !if_not_exists;
    if !if_not_exists && (physically_absent || owns_committed_create) {
        if let Some(capability) =
            sql_catalog_acl::begin_provisional_create(source, &schema.name).map_err(user_err)?
        {
            provisional_creates.insert(schema.name.clone(), capability);
        }
    }
    // Register/repair ownership only for a table this exact batch can have
    // created. An existing IF NOT EXISTS target is never an authority to claim an
    // orphaned or foreign table.
    if physically_absent || owns_committed_create {
        created_tables.push(schema.clone());
    }
    Ok(())
}

/// The `DropTable` arm of [`authorize_table_txn_op`].
fn authorize_drop_table(
    source: &medulla_server_auth::sql_catalog_acl::SqlSourceAuthorityWrite<'_, '_>,
    name: &str,
    provisional_creates: &mut std::collections::HashMap<
        String,
        medulla_server_auth::sql_catalog_acl::ProvisionalCreateAuthority,
    >,
    created_tables: &mut Vec<TableSchema>,
) -> WireResult<()> {
    use medulla_server_auth::sql_catalog_acl;
    use medulla_server_auth::sql_catalog_acl::SqlPrivilege;
    if provisional_creates.remove(name).is_some() {
        // CREATE then DROP leaves no table and therefore must not register
        // ownership after the batch commits.
        created_tables.retain(|schema| schema.name.as_str() != name);
        return Ok(());
    }
    sql_catalog_acl::authorize_ddl(source, name, SqlPrivilege::Alter).map_err(user_err)
}

/// The combined `AddColumn`/`DropColumn`/`RenameColumn`/`AlterColumnType`/
/// `DropConstraint`/`AddConstraint`/`DropAnnIndexesForColumn` arm of
/// [`authorize_table_txn_op`]: every plain per-table ALTER-shaped op.
fn authorize_alter_like(
    source: &medulla_server_auth::sql_catalog_acl::SqlSourceAuthorityWrite<'_, '_>,
    authority: &CarrierAuthority,
    table: &str,
    provisional_creates: &std::collections::HashMap<
        String,
        medulla_server_auth::sql_catalog_acl::ProvisionalCreateAuthority,
    >,
) -> WireResult<()> {
    use medulla_server_auth::sql_catalog_acl;
    use medulla_server_auth::sql_catalog_acl::SqlPrivilege;
    if is_provisionally_permitted(provisional_creates, authority, table) {
        return Ok(());
    }
    sql_catalog_acl::authorize_ddl(source, table, SqlPrivilege::Alter).map_err(user_err)
}

/// The `RenameTable` arm of [`authorize_table_txn_op`]. Renaming a not-yet-created
/// table would require retargeting the capability and post-commit ownership
/// record; keep that complex shape fail-closed rather than silently granting the
/// new name.
fn authorize_rename_table(
    source: &medulla_server_auth::sql_catalog_acl::SqlSourceAuthorityWrite<'_, '_>,
    table: &str,
    provisional_creates: &std::collections::HashMap<
        String,
        medulla_server_auth::sql_catalog_acl::ProvisionalCreateAuthority,
    >,
) -> WireResult<()> {
    use medulla_server_auth::sql_catalog_acl;
    use medulla_server_auth::sql_catalog_acl::SqlPrivilege;
    if provisional_creates.contains_key(table) {
        return Err(user_err(sql_catalog_acl::ACCESS_DENIED));
    }
    sql_catalog_acl::authorize_ddl(source, table, SqlPrivilege::Alter).map_err(user_err)
}

/// The `Insert` arm of [`authorize_table_txn_op`]: RLS-stamp `col_order`/`rows` in
/// place unless this batch's own provisional CREATE already covers `table`.
fn authorize_insert_op(
    source: &medulla_server_auth::sql_catalog_acl::SqlSourceAuthorityWrite<'_, '_>,
    authority: &CarrierAuthority,
    table: &str,
    col_order: &mut Vec<String>,
    rows: &mut Vec<Vec<serde_json::Value>>,
    provisional_creates: &std::collections::HashMap<
        String,
        medulla_server_auth::sql_catalog_acl::ProvisionalCreateAuthority,
    >,
) -> WireResult<()> {
    use medulla_server_auth::sql_catalog_acl;
    if is_provisionally_permitted(provisional_creates, authority, table) {
        return Ok(());
    }
    let (new_cols, new_rows) =
        sql_catalog_acl::authorize_insert(source, table, col_order, rows).map_err(user_err)?;
    *col_order = new_cols;
    *rows = new_rows;
    Ok(())
}

/// The `Update` arm of [`authorize_table_txn_op`]: RLS-rewrite `set`/`selector` in
/// place unless this batch's own provisional CREATE already covers `table`.
fn authorize_update_op(
    source: &medulla_server_auth::sql_catalog_acl::SqlSourceAuthorityWrite<'_, '_>,
    authority: &CarrierAuthority,
    table: &str,
    set: &mut serde_json::Map<String, serde_json::Value>,
    selector: &mut medulla_result_types::row_predicate::RowPredicate,
    provisional_creates: &std::collections::HashMap<
        String,
        medulla_server_auth::sql_catalog_acl::ProvisionalCreateAuthority,
    >,
) -> WireResult<()> {
    use medulla_server_auth::sql_catalog_acl;
    if is_provisionally_permitted(provisional_creates, authority, table) {
        return Ok(());
    }
    let (new_set, new_selector) =
        sql_catalog_acl::authorize_update(source, table, set.clone(), selector.clone())
            .map_err(user_err)?;
    *set = new_set;
    *selector = new_selector;
    Ok(())
}

/// The `Delete` arm of [`authorize_table_txn_op`]: RLS-scope `selector` in place
/// unless this batch's own provisional CREATE already covers `table`.
fn authorize_delete_op(
    source: &medulla_server_auth::sql_catalog_acl::SqlSourceAuthorityWrite<'_, '_>,
    authority: &CarrierAuthority,
    table: &str,
    selector: &mut medulla_result_types::row_predicate::RowPredicate,
    provisional_creates: &std::collections::HashMap<
        String,
        medulla_server_auth::sql_catalog_acl::ProvisionalCreateAuthority,
    >,
) -> WireResult<()> {
    use medulla_server_auth::sql_catalog_acl;
    if is_provisionally_permitted(provisional_creates, authority, table) {
        return Ok(());
    }
    *selector =
        sql_catalog_acl::authorize_delete(source, table, selector.clone()).map_err(user_err)?;
    Ok(())
}

/// The committed SQL receipt that authorizes owner repair for a crash replay.
///
/// This USED to be a hand-written narrow comparison -- "every stable identity
/// field plus the outbox `actor` header, expected-version and timestamps
/// deliberately not recomputed" -- one of three such private re-derivations of
/// the question `OperationReplayIdentity` answers. It now compares exactly the
/// value the mutation kernel compares, the stable operation identity digest, and
/// reads the caller through the ONE checked accessor
/// `MutationBatchRecord::committing_actor`. Nothing here decides replay by its
/// own rule any more; it decides whether the kernel's answer is already durable,
/// which is a different and strictly narrower question the authorization step
/// needs before the commit.
pub fn committed_sql_replay_receipt(
    store: &TableStore,
    authority: &CarrierAuthority,
    batch: &medulla_protocol_types::mutation_batch::MutationBatch,
) -> Result<Option<medulla_protocol_types::mutation_batch::MutationBatchRecord>, String> {
    let Some(record) = store.mutation_batch(&batch.identity, &batch.batch_id)? else {
        return Ok(None);
    };
    if record.status != medulla_protocol_types::mutation_batch::MutationBatchStatus::Committed {
        return Ok(None);
    }
    if sql_operation_digest(&record.batch)? != sql_operation_digest(batch)? {
        return Err(SQL_REPLAY_OPERATION_CONFLICT.to_string());
    }
    // The identity already carries the actor, so an equal digest proves the same
    // caller. This is the POSITIVE check RF-RULING-004's application note also
    // requires: a refusal must NAME the owner rather than be anonymous.
    let caller = medulla_server_api::batch_compile::principal_fingerprint(authority.actor_scope())?;
    if record.committing_actor()? != caller {
        return Err(SQL_REPLAY_OWNER_CONFLICT.to_string());
    }
    Ok(Some(record))
}

/// The stable operation identity digest of one compiled SQL batch.
fn sql_operation_digest(
    batch: &medulla_protocol_types::mutation_batch::MutationBatch,
) -> Result<medulla_types_contract::contract::Digest256, String> {
    batch
        .envelope
        .operation()
        .ok_or_else(|| "a served SQL batch is a caller operation, never maintenance".to_string())?
        .operation_identity()?
        .digest()
}

type SqlTableCommitIdentity = (
    String,
    String,
    String,
    medulla_protocol_types::protocol::Method,
    String,
    String,
    u64,
    uuid::Uuid,
    Option<medulla_types_contract::contract::Nonce>,
);
type SqlTableCommit = (TableStore, TableTxn, SqlTableCommitIdentity);
pub const SQL_OWNER_REPAIR_PENDING: &str = "SQL_OWNER_REPAIR_PENDING";
pub const SQL_REPLAY_OPERATION_CONFLICT: &str =
    "IDEMPOTENCY_CONFLICT: SQL batch identity was used by a different operation";
const SQL_REPLAY_OWNER_CONFLICT: &str =
    "IDEMPOTENCY_CONFLICT: SQL batch identity is owned by another actor";

fn is_durable_sql_replay_conflict(error: &WireError) -> bool {
    error.message.starts_with(SQL_REPLAY_OPERATION_CONFLICT)
        || error.message.starts_with(SQL_REPLAY_OWNER_CONFLICT)
}

fn table_txn_contains_create(txn: &TableTxn) -> bool {
    txn.ops
        .iter()
        .any(|op| matches!(op, TxnOp::CreateTable { .. }))
}

fn require_owner_repair_complete(error: &WireError) -> WireResult<()> {
    if error.message.starts_with(SQL_OWNER_REPAIR_PENDING) {
        Err(error.clone())
    } else {
        Ok(())
    }
}

fn commit_table_txn_blocking(
    authority: CarrierAuthority,
    persist_dir: std::path::PathBuf,
    commit: SqlTableCommit,
) -> Result<usize, String> {
    let (store, mut txn, identity) = commit;
    medulla_server_auth::sql_catalog_acl::with_source_authority_write(
        &persist_dir,
        &authority,
        |source| commit_table_txn_under_source(source, &store, &mut txn, &identity),
    )
}

fn commit_table_txn_under_source(
    source: &medulla_server_auth::sql_catalog_acl::SqlSourceAuthorityWrite<'_, '_>,
    store: &TableStore,
    txn: &mut TableTxn,
    identity: &SqlTableCommitIdentity,
) -> Result<usize, String> {
    let (
        tenant,
        graph,
        principal,
        operation,
        batch_id,
        idempotency_key,
        request_id,
        operation_id,
        attempt_nonce,
    ) = identity;
    // The batch is compiled BEFORE the replay lookup now, because the lookup
    // compares the stable operation identity this batch carries rather than a
    // private re-derivation of its fields. Compiling is pure -- it writes
    // nothing -- so the authorization step still sees the replay answer before
    // the commit, which is the property it needs.
    let created_at_ms = medulla_server_api::txn::now_ms();
    let expected_version = store.mutation_version(tenant, graph)?;
    let batch = medulla_server_api::batch_compile::compile_opaque_method(
        medulla_server_api::batch_compile::CompileBatch {
            status_writer: medulla_types::edit_machine::StatusWriter::Caller,
            batch_id,
            request_id: *request_id,
            attempt_nonce: *attempt_nonce,
            principal: Some(principal),
            tenant,
            graph,
            placement_epoch: 0,
            idempotency_key,
            expected_graph_version: Some(expected_version),
            fencing_token: None,
            created_at_ms,
            default_surface: medulla_mutation_types::mutation_scope::MutationSurface::Query,
            authoritative_state: None,
        },
        operation,
        medulla_mutation_types::mutation_scope::MutationSurface::Query,
        medulla_mutation_types::mutation_scope::DurabilityDomain::SqlCatalog,
        "sql_catalog_operation",
    )?;
    let committed_replay =
        committed_sql_replay_receipt(store, source.authority(), &batch)?.is_some();
    let created_tables =
        authorize_table_txn(source, store, txn, committed_replay).map_err(|error| error.message)?;
    let max_retries =
        medulla_server_api_knob_config::knob_config::knobs().tables_occ_max_retries as u32;
    let committed = match store.commit_txn_batch_retrying(txn, &batch, created_at_ms, max_retries) {
        Ok(committed) => committed.record,
        Err(message) if message.contains("IDEMPOTENCY_CONFLICT") => {
            committed_sql_replay_receipt(store, source.authority(), &batch)?.ok_or(message)?
        }
        Err(message) => return Err(message),
    };
    for schema in &created_tables {
        medulla_server_auth::sql_catalog_acl::register_owner_after_create_in(
            source,
            &schema.name,
            *operation_id,
        )
        .map_err(|error| format!("{SQL_OWNER_REPAIR_PENDING}: {error}"))?;
    }
    let bytes = committed
        .result_msgpack
        .as_deref()
        .ok_or_else(|| "committed SQL MutationBatch has no result".to_string())?;
    medulla_types::msgpack::decode_bounded::<usize>(
        bytes,
        medulla_types::msgpack::MsgpackLimits::new(64, 1, 1),
    )
    .map_err(|_| "committed SQL result is corrupt".to_string())
}

/// The PgColType for a single JSON value (RETURNING result-set schema inference).
pub(crate) fn col_type_of(v: &serde_json::Value) -> PgColType {
    match v {
        serde_json::Value::Number(n) if n.is_i64() || n.is_u64() => PgColType::Int8,
        serde_json::Value::Number(_) => PgColType::Float8,
        serde_json::Value::Bool(_) => PgColType::Bool,
        _ => PgColType::Text,
    }
}

/// The deterministic column order a `RETURNING` clause projects, EXACTLY matching
/// what the extended-protocol Describe step reports (so the executed row field count
/// never disagrees with the described schema). A NAMED projection
/// (`RETURNING id, rank`) yields those columns; `RETURNING *` (or no statically
/// nameable list) yields `id` followed by the property columns in `prop_cols`
/// order. Both paths compute this from the SAME inputs so they agree.
pub(crate) fn returning_projection(sql: &str, prop_cols: &[String]) -> Vec<String> {
    if let Some(named) = medulla_sql_lang::sql::classify::returning_columns(sql) {
        return named;
    }
    // `RETURNING *` (or unnameable): `id` + every known property column.
    let mut cols = vec!["id".to_string()];
    for c in prop_cols {
        if c != "id" {
            cols.push(c.clone());
        }
    }
    cols
}

/// Build a RETURNING result set from the affected `(id, properties)` nodes,
/// projecting EXACTLY `col_names` (the columns the Describe step reported) and typing
/// each from `col_type_map` — the SAME `name → PgColType` schema the Describe step
/// uses — so the executed rows' types ALWAYS match the described schema. A named
/// column missing from a node's properties is NULL; `id` is filled from the node id.
/// A column absent from the type map defaults to TEXT; `id` is TEXT.
pub(crate) fn returning_result(
    affected: &[(String, serde_json::Map<String, serde_json::Value>)],
    col_names: &[String],
    col_type_map: &std::collections::HashMap<String, PgColType>,
) -> TypedQueryResult {
    let columns: Vec<TypedColumn> = col_names
        .iter()
        .map(|name| {
            let ty = if name == "id" {
                PgColType::Text
            } else {
                col_type_map.get(name).copied().unwrap_or(PgColType::Text)
            };
            TypedColumn {
                name: name.clone(),
                ty,
            }
        })
        .collect();
    let mut rows = Vec::with_capacity(affected.len());
    for (id, props) in affected {
        let mut row = Vec::with_capacity(col_names.len());
        for name in col_names {
            if name == "id" {
                row.push(serde_json::Value::String(id.clone()));
            } else {
                row.push(props.get(name).cloned().unwrap_or(serde_json::Value::Null));
            }
        }
        rows.push(row);
    }
    TypedQueryResult {
        columns,
        rows,
        stale_matviews: Vec::new(),
    }
}

/// A single-column, single-row text result (CONCEPT:MEDULLA-KG.query.continuous-aggregate-lowering) — the shape a scalar
/// set-returning function like `create_hypertable(...)` returns to a client.
pub(crate) fn single_text_result(col: &str, val: &str) -> TypedQueryResult {
    TypedQueryResult {
        columns: vec![TypedColumn {
            name: col.to_string(),
            ty: PgColType::Text,
        }],
        rows: vec![vec![serde_json::Value::String(val.to_string())]],
        stale_matviews: Vec::new(),
    }
}

// ── per-connection copy + transaction state ───────────────────────────────────

/// Per-connection `COPY … FROM STDIN` state (CONCEPT:MEDULLA-KG.query.register-each-user-table): the resolved target,
/// the streamed bytes accumulated across copy frames, and the decode format. Lives in
/// [`WireSession::copy`] between the copy-in response and the wire's copy-done hook.
pub struct CopyState {
    pub table: String,
    /// The resolved insert column list (the COPY column list, or all schema columns).
    pub columns: Vec<String>,
    pub format: CopyFormat,
    pub delimiter: Option<char>,
    pub header: bool,
    /// Accumulated raw bytes of the copy-in body.
    pub buf: Vec<u8>,
}

impl CopyState {
    /// The resolved target table.
    pub fn table(&self) -> &str {
        &self.table
    }
    /// The resolved insert column list (the COPY column list, or all schema columns).
    pub fn columns(&self) -> &[String] {
        &self.columns
    }
    /// The declared copy wire format.
    pub fn format(&self) -> CopyFormat {
        self.format
    }
    /// The explicit field delimiter, if any.
    pub fn delimiter(&self) -> Option<char> {
        self.delimiter
    }
    /// Whether the copy body carries a header row (CSV).
    pub fn header(&self) -> bool {
        self.header
    }
    /// The accumulated copy-in body bytes.
    pub fn buf(&self) -> &[u8] {
        &self.buf
    }
}

/// The buffered graph-node ops of an OPEN wire transaction (CONCEPT:MEDULLA-KG.compute.kg-transaction-is-pinned).
/// Compiled into one authoritative `MutationBatch` at `COMMIT`; dropped on `ROLLBACK`.
#[derive(Default)]
struct GraphTxnBuffer {
    ops: Vec<NodeOp>,
}

/// One buffered graph-node mutation inside an open wire transaction
/// (CONCEPT:MEDULLA-KG.compute.kg-transaction-is-pinned). Resolved (against a read-your-own-writes overlaid snapshot)
/// at statement time and compiled at `COMMIT`. Carries exactly what the RYOW
/// overlay and canonical durable `Method` need.
pub enum NodeOp {
    /// `AddNode` — `blob` is the MessagePack-encoded property object.
    Add { id: String, blob: Vec<u8> },
    /// `CompareAndSetNodeFields` — merge `updates` when every `conditions` field
    /// matches (an empty `conditions` is an unconditional merge, matching the
    /// single-statement `UPDATE nodes` path).
    Cas {
        id: String,
        conditions: serde_json::Map<String, serde_json::Value>,
        updates: serde_json::Map<String, serde_json::Value>,
    },
    /// `RemoveNode`.
    Remove { id: String },
}

impl NodeOp {
    /// The node the op writes.
    fn id(&self) -> &str {
        match self {
            Self::Add { id, .. } | Self::Cas { id, .. } | Self::Remove { id } => id,
        }
    }
}

/// The graph writes one commit carries.
pub enum GraphWrites {
    /// What a client's statements ask for now: a node they insert must not be stored.
    Statement(Vec<medulla_protocol_types::protocol::Method>),
    /// A write that was decided before, repeated or undone by the recovery of a commit.
    Recorded(Vec<medulla_protocol_types::protocol::Method>),
}

/// The ids that `methods` insert. A node they removed before is replaced, not inserted.
fn inserted_ids(methods: &[medulla_protocol_types::protocol::Method]) -> Vec<String> {
    use medulla_protocol_types::protocol::Method;
    let mut written = std::collections::HashSet::new();
    let mut inserted = Vec::new();
    for method in methods {
        match method {
            Method::AddNode { node_id, .. } => {
                if written.insert(node_id.as_str()) {
                    inserted.push(node_id.clone());
                }
            }
            Method::RemoveNode { node_id } => {
                written.insert(node_id.as_str());
            }
            _ => {}
        }
    }
    inserted
}

/// The CROSS-MODAL write-set staged inside an open wire transaction (CONCEPT:MEDULLA-KG.txn.isolation-ryow-begin-set).
/// Parallel to the graph-node [`GraphTxnBuffer`] + user-table `TableTxn` buffers, this
/// holds the NON-graph-topology modalities a pgwire `SET EMBEDDING` / `INSERT INTO
/// series` / `SPARQL UPDATE` / `SPARQL CONSTRUCT` statement stages while a `BEGIN` is
/// open. At `COMMIT` they are handed to the SHARED RPC cross-modal commit
/// ([`medulla_server::handlers::txn::commit_cross_modal_txn`]) so graph + vector + OWL
/// modalities land atomically in ONE redb `WriteTransaction` — the SAME seam the RPC
/// `TxnAddEmbedding`/`TxnAxiom`/`TxnConstruct` path commits through (no logic duplicated).
#[cfg(feature = "query")]
#[derive(Default)]
struct XmodalStaged {
    /// Staged `(node_id, embedding)` vector upserts (from `SET EMBEDDING FOR …`).
    vectors: Vec<(String, Vec<f32>)>,
    /// Staged time-series measurement batches (from `INSERT INTO series …`). The
    /// `StagedMeasurement` type is ungated (the durable write is tsdb-gated in the
    /// backend); a build without a tsdb backend drops the points at commit.
    measurements: Vec<medulla_server_api::txn::StagedMeasurement>,
    /// OWL-axiom (`SPARQL UPDATE INSERT DATA`) and `SPARQL CONSTRUCT` triples, already
    /// LOWERED to graph-native `AddNode`/`AddEdge` methods at stage time (reusing the
    /// SAME `triples_to_methods` lowering the RPC stagers use). Fed to the cross-modal
    /// commit as the txn's `axioms`, and overlaid onto an in-txn UQL read for RYOW.
    owl_methods: Vec<medulla_protocol_types::protocol::Method>,
}

#[cfg(feature = "query")]
impl XmodalStaged {
    /// True when no cross-modal modality was staged — the txn is an ordinary
    /// graph/user-table txn and takes the byte-for-byte-unchanged commit path.
    fn is_empty(&self) -> bool {
        self.vectors.is_empty() && self.measurements.is_empty() && self.owl_methods.is_empty()
    }
}

// ── the shared session core ────────────────────────────────────────────────────

/// A per-connection, wire-agnostic SQL session (CONCEPT:MEDULLA-KG.compute.subsystems-reference). Holds the shared
/// `ServerState`, the current target graph (mutated by `SET graph = …`), the
/// authenticated actor, and the open mixed-store transaction buffers. One instance
/// per connection so the `SET graph` selection is connection-scoped. Shared by every
/// wire (Postgres today, more in Phase J/Y).
pub struct WireSession {
    state: Arc<RwLock<ServerState>>,
    /// Current connected graph for this connection. `parking_lot::Mutex` keeps the
    /// session `Send + Sync` without an async lock on the (synchronous) SET path.
    graph: parking_lot::Mutex<String>,
    /// False until the first query resolves the connection's target from the wire's
    /// startup metadata (priority 1). The session is built before startup, so this
    /// latches the graph once metadata is available (unless an explicit `SET graph`
    /// already chose one).
    pub startup_resolved: std::sync::atomic::AtomicBool,
    /// The mapping a projection session reads, `id@revision`, from the startup parameter
    /// `medulla.mapping` (MEDULLA-UNIFIED-DATA-PLANE-R026.4.1). Set once at startup by
    /// [`WireSession::bind_mapping`]; while set, every write statement is refused
    /// (MEDULLA-UNIFIED-DATA-PLANE-R026.4.2).
    bound_mapping: parking_lot::Mutex<Option<String>>,
    /// The native SQL protocol this connection logged in with (`pgwire`, `mysql-wire`,
    /// `mssql-wire`), latched by [`WireSession::bind_authenticated_sql_actor`]. It is what
    /// [`WireSession::dispatch_method`] needs to rebuild the login's verified context.
    native_protocol: parking_lot::Mutex<Option<String>>,
    /// The scopes of the login [`WireSession::bind_authenticated_sql_actor`] bound: the wire
    /// login record's, or the default pair for an engine agent login. Every verified context the
    /// session rebuilds carries exactly these.
    native_scopes: parking_lot::Mutex<Vec<String>>,
    /// The login this connection rests on (MEDULLA-IDENTITY-R789), latched with the authority of a
    /// native login. `None` for a connection whose every request is signed.
    login: parking_lot::Mutex<Option<crate::session_login::SessionLogin>>,
    /// The authenticated actor (engine `agent_id`) for this connection
    /// (CONCEPT:MEDULLA-KG.query.concept-13). `None` means no authenticated wire identity
    /// has been mapped. Latched only from a verified request or the server-owned
    /// authority produced after a native wire cryptographic proof succeeds.
    actor: parking_lot::Mutex<Option<String>>,
    /// Opaque tenant/principal authority derived from a current signed request or
    /// from a server-owned native SQL proxy context after cryptographic login.
    pub authority: parking_lot::Mutex<Option<CarrierAuthority>>,
    /// The current request's authenticated transport nonce. Native SQL login
    /// has no envelope nonce and leaves this empty; signed mutation requests
    /// replace it before their statement is dispatched.
    pub attempt_nonce: parking_lot::Mutex<Option<medulla_types_contract::contract::Nonce>>,
    /// The OPEN multi-statement transaction's buffered user-table ops (CONCEPT:MEDULLA-KG.query.register-each-user-table),
    /// or `None` when no `BEGIN` is active. `COMMIT` applies the buffer in ONE redb
    /// write txn; `ROLLBACK` drops it. Scoped per connection.
    pub txn: parking_lot::Mutex<Option<TableTxn>>,
    /// The OPEN transaction's buffered GRAPH-NODE ops (CONCEPT:MEDULLA-KG.compute.kg-transaction-is-pinned), committed as
    /// one authoritative MutationBatch before RAM publication. Empty when no
    /// `BEGIN` is active or the txn touched no nodes.
    graph_txn: parking_lot::Mutex<GraphTxnBuffer>,
    /// The graph a mixed-store transaction is pinned to, captured at `BEGIN`
    /// (CONCEPT:MEDULLA-KG.compute.kg-transaction-is-pinned / KG-2.207): a txn stays within ONE graph / redb shard, so
    /// `SET graph` is rejected while a txn is open. `None` when no txn is active.
    pub txn_graph: parking_lot::Mutex<Option<String>>,
    /// Whether the OPEN transaction has entered the ABORTED state (CONCEPT:MEDULLA-KG.compute.kg-transaction-is-pinned):
    /// a statement inside the txn errored, so every subsequent statement except
    /// `COMMIT`/`ROLLBACK` is rejected with SQLSTATE 25P02 until the block ends.
    /// Cleared on `BEGIN`/`COMMIT`/`ROLLBACK`.
    pub txn_failed: parking_lot::Mutex<bool>,
    /// In-flight `COPY … FROM STDIN` state (CONCEPT:MEDULLA-KG.query.register-each-user-table), set between the copy-in
    /// response and the wire's copy-done/copy-fail hook.
    pub copy: parking_lot::Mutex<Option<CopyState>>,
    /// The OPEN transaction's staged CROSS-MODAL write-set (CONCEPT:MEDULLA-KG.txn.isolation-ryow-begin-set) — vectors,
    /// measurements, and lowered OWL/CONSTRUCT methods from the pgwire cross-modal
    /// statements. Empty when no `BEGIN` is active or the txn touched no cross-modal
    /// modality; when non-empty at `COMMIT` the whole txn commits atomically through the
    /// shared RPC cross-modal seam.
    #[cfg(feature = "query")]
    xmodal: parking_lot::Mutex<XmodalStaged>,
    /// The isolation level resolved for the CURRENTLY open (or most recently
    /// closed) transaction (CONCEPT:MEDULLA-KG.txn.serializable-zero-cost — NE-005): from an inline
    /// `BEGIN … ISOLATION LEVEL …`, else a prior bare `SET TRANSACTION ISOLATION
    /// LEVEL …`, else the session default, else `Snapshot`. Deliberately NOT
    /// reset by `take_txn()` — the COMMIT path reads it AFTER `take_txn()` has
    /// already drained the buffers, so it must survive that call; only
    /// `begin_txn()` resets it (nothing off-txn ever reads it: a lone
    /// autocommit statement always commits under `Snapshot`, which is already
    /// exactly as strong as a single statement needs).
    pub txn_isolation: parking_lot::Mutex<medulla_server_api::txn::IsolationLevel>,
    /// The pinned graph's `core.version()` as of this transaction's ACTUAL
    /// `BEGIN` (CONCEPT:MEDULLA-KG.txn.serializable-zero-cost — NE-005 correctness). `GraphTxnState`'s OCC coarse guard
    /// (`validate()`: "if `core.version()` is unchanged since begin, skip
    /// both the read-set AND the predicate re-check") is worthless if
    /// `begin_version` is re-derived as `core.version()` FRESH at commit
    /// time — that trivially equals the version `validate()` reads moments
    /// later in the SAME call, short-circuiting BOTH checks unconditionally,
    /// completely defeating a concurrent-write conflict that landed WHILE
    /// this transaction was open (exactly the phantom SERIALIZABLE exists to
    /// catch). Captured once, right after `begin_txn()`; threaded through to
    /// `commit_graph_methods_with_op`/`new_txn_state` instead of letting them
    /// re-derive it. `None` off-txn (a lone autocommit statement has no
    /// earlier "begin" to protect — `core.version()` at its own commit time
    /// is correct there). Reset by `begin_txn()`.
    pub txn_begin_version: parking_lot::Mutex<Option<u64>>,
    /// Session-level isolation default from `SET SESSION CHARACTERISTICS AS
    /// TRANSACTION ISOLATION LEVEL …` (CONCEPT:MEDULLA-KG.txn.serializable-zero-cost — NE-005). Applied to every
    /// subsequent `BEGIN` that does not name a level explicitly. `None` means
    /// the engine default (`Snapshot`).
    pub session_isolation_default:
        parking_lot::Mutex<Option<medulla_server_api::txn::IsolationLevel>>,
    /// A bare `SET TRANSACTION ISOLATION LEVEL …` issued OUTSIDE an open
    /// transaction (CONCEPT:MEDULLA-KG.txn.serializable-zero-cost — NE-005, matching Postgres: it applies to the
    /// NEXT transaction only). Consumed (and cleared) by the next `BEGIN`.
    pub pending_isolation: parking_lot::Mutex<Option<medulla_server_api::txn::IsolationLevel>>,
    /// Predicate reads this OPEN transaction's own reads performed (CONCEPT:MEDULLA-KG.txn.serializable-zero-cost — NE-005
    /// auto predicate tracking), fingerprinted AT READ TIME (never deferred to
    /// commit — see [`medulla_server::txn::GraphTxnState::add_predicate_read`]'s
    /// doc for why the timing matters) and captured only while `txn_isolation`
    /// is `Serializable`. Merged directly into the freshly-built
    /// `GraphTxnState.predicate_reads` at commit (the wire session has no live
    /// `GraphTxnState` before then — its transaction is buffered, not staged)
    /// so a SQL `SERIALIZABLE` transaction gets GENUINE phantom protection for
    /// the read shape the engine's predicate machinery can express, instead of
    /// silently behaving like `Snapshot`. Reset by `begin_txn()`.
    pub serializable_predicate_reads:
        parking_lot::Mutex<Vec<(medulla_server_api::txn::PredicateRead, u64)>>,
    /// The OPEN transaction's table-store statement replay log (CONCEPT:MEDULLA-TXN.mixed-commit-intent — NE-004):
    /// one entry per buffered table DML/DDL statement (or decoded `COPY`
    /// batch), in order. Used ONLY when a transaction mixes graph-node ops
    /// with table ops, to durably record how to rebuild the table-side
    /// `TableTxn` on crash recovery (`medulla_table_catalog::TxnOp` is not `Serialize`).
    /// Reset by `begin_txn()`.
    pub txn_replay_log:
        parking_lot::Mutex<Vec<medulla_server_ops::api::query_txn::txn_intent::ReplayStep>>,
    /// Set once this connection has swept its owner's leftover commit-intent
    /// files (CONCEPT:MEDULLA-TXN.mixed-commit-intent — NE-004 crash recovery). Checked lazily on first use rather
    /// than at connection setup so it costs nothing on a connection that never
    /// touches a mixed transaction.
    pub recovered_intents: std::sync::atomic::AtomicBool,
    /// The cancellation token of the statement the wire is running, installed by
    /// [`WireSession::begin_statement`] and taken by [`WireSession::end_statement`]
    /// (MEDULLA-DURABLE-KERNEL-R035.5). Every read the statement runs carries it, so a
    /// wire cancel request stops the read at its next batch boundary. `None` between
    /// statements: a read outside a statement runs with a fresh token.
    statement_cancel: parking_lot::Mutex<Option<medulla_sql::sql::CancellationToken>>,
    /// The listener's registry of live sessions, passed by the listener to every session
    /// (MEDULLA-DURABLE-KERNEL-R035.3.2); `None` for a session no listener owns.
    activity_registry: parking_lot::Mutex<Option<Arc<activity::WireActivity>>>,
    /// This session's registered row; dropping the session removes it from the registry.
    activity_guard: parking_lot::Mutex<Option<activity::ActivityGuard>>,
    /// The graph this connection was bound to at startup: the wire's default graph,
    /// or the startup `database` [`WireProtocol::resolve_startup`] adopted.
    /// [`WireSession::reset_to_startup`] restores it (MEDULLA-DURABLE-KERNEL-R035.6).
    startup_graph: parking_lot::Mutex<String>,
}

/// Explicit, self-documenting choice of the version [`WireSession::commit_graph_methods_with_op`]
/// and [`WireSession::new_txn_state`] use as `GraphTxnState`'s OCC baseline
/// (CONCEPT:MEDULLA-KG.txn.serializable-zero-cost — NE-005 residue sweep, NE-071 / MEDULLA-OCC-SWEEP).
///
/// This boundary used to be a bare `begin_version: Option<u64>` resolved with
/// `begin_version.unwrap_or_else(|| core.version())`. That pattern is exactly
/// how the P0 this track closes happened: a caller that forgot to thread the
/// real BEGIN-time version (or a future caller that just writes `None`
/// because the compiler lets it) silently degraded to the CURRENT
/// (commit-time) version — precisely the value that makes
/// `GraphTxnState::validate`'s coarse guard (`core.version() ==
/// self.begin_version`) trivially true and skip both the read-set and the
/// serializable predicate re-check, unconditionally, with no error and no
/// log line. See [`WireSession::txn_begin_version`]'s doc for the full
/// mechanics.
///
/// There is no hidden default any more: every call site must name its case
/// explicitly, and only [`Self::resolve`] is allowed to turn this into the
/// `u64` `GraphTxnState` needs.
#[derive(Clone, Copy, Debug)]
pub enum TxnBeginVersion {
    /// A lone off-txn autocommit statement, or an internally-generated
    /// synthetic write (a crash-recovery replay, or a mixed-txn's
    /// compensating undo) — there is no earlier client-visible `BEGIN` to
    /// protect in either case, so the version AT THIS COMMIT is the correct
    /// (and only available) baseline. Legitimate, reviewed uses only — see
    /// each call site's own comment for why it qualifies.
    Autocommit,
    /// A real multi-statement transaction's ACTUAL begin-time version,
    /// captured exactly once, at the real `BEGIN`, into
    /// [`WireSession::txn_begin_version`] — carried through untouched, never
    /// re-derived here.
    Begin(u64),
}

impl TxnBeginVersion {
    /// Resolve to the `u64` `GraphTxnState::begin_version` needs. `Autocommit`
    /// legitimately reads `core.version()` now (there is nothing earlier to
    /// read); `Begin` always uses the already-captured value, whatever it is
    /// — never re-derived, never defaulted.
    fn resolve(self, core: &medulla_graph_core::graph::GraphCore) -> u64 {
        match self {
            TxnBeginVersion::Autocommit => core.version(),
            TxnBeginVersion::Begin(v) => v,
        }
    }
}

/// The lane of one mixed commit, by its operation id.
async fn lock_commit_intent(operation_id: uuid::Uuid) -> tokio::sync::OwnedMutexGuard<()> {
    static LOCKS: std::sync::OnceLock<Vec<Arc<tokio::sync::Mutex<()>>>> =
        std::sync::OnceLock::new();
    let key = operation_id.simple().to_string();
    medulla_server_api_knob_config::routed_write_coalescer::striped_lock(&LOCKS, &key).await
}

/// The engine finishes the commit of `intent`, which its session did not see end, for the caller
/// it was admitted for (MEDULLA-DURABLE-KERNEL-R034.2). `Ok` says that the intent has ended: both
/// stores have the commit, or neither.
pub async fn finish_commit_intent(
    state: &Arc<RwLock<ServerState>>,
    intent: medulla_server_ops::api::query_txn::txn_intent::CommitIntent,
    authority: CarrierAuthority,
) -> Result<(), String> {
    use medulla_kernel::kernel::dispatch_support::finish_admitted_write;
    use medulla_server_ops::api::{admin::saga, query_txn::txn_intent};
    let persist_dir = state
        .read()
        .await
        .persist_dir
        .clone()
        .ok_or_else(|| "a sealed SQL commit requires the persistence directory".to_string())?;
    let persist_dir = Path::new(&persist_dir);
    let operation_id = intent.operation_id();
    // At the start of the engine nobody has asked for the graph yet.
    let named = vec![intent.graph.clone()];
    let _open = medulla_server_api::api::reentry::open_graphs(state, named).await?;
    let session = WireSession::new(Arc::clone(state), intent.graph.clone());
    let actor = authority.agent_id().to_string();
    session
        .bind_authority(authority.clone(), &actor)
        .map_err(|error| error.message)?;
    // The engine names the intent itself; the sweep of the session is not needed.
    session
        .recovered_intents
        .store(true, std::sync::atomic::Ordering::Release);
    let work = session.resolve_commit_intent(
        &authority,
        persist_dir,
        intent,
        medulla_server_api::txn::IsolationLevel::Snapshot,
        TxnBeginVersion::Autocommit,
        None,
    );
    let answer =
        finish_admitted_write(saga::scope_admin_saga_authority(authority.clone(), work)).await;
    // A commit that was undone in the graph has ended too.
    match (
        answer,
        txn_intent::is_open(&authority, persist_dir, operation_id),
    ) {
        (_, false) => Ok(()),
        (Err(error), true) => Err(error.message),
        (Ok(()), true) => Err("the commit intent could not be removed".to_string()),
    }
}

/// End the commit of `intent`, which the engine could not finish, with `refusal`.
pub async fn give_up_commit_intent(
    state: &Arc<RwLock<ServerState>>,
    intent: &medulla_server_ops::api::query_txn::txn_intent::CommitIntent,
    authority: &CarrierAuthority,
    refusal: &str,
) -> Result<(), String> {
    use medulla_server_ops::api::query_txn::txn_intent;
    let operation_id = intent.operation_id();
    let _worker = lock_commit_intent(operation_id).await;
    let persist_dir = state
        .read()
        .await
        .persist_dir
        .clone()
        .ok_or_else(|| "a sealed SQL commit requires the persistence directory".to_string())?;
    let persist_dir = Path::new(&persist_dir);
    match txn_intent::is_open(authority, persist_dir, operation_id) {
        true => txn_intent::refuse_intent(authority, persist_dir, operation_id, refusal),
        false => Ok(()),
    }
}

impl WireSession {
    /// Resolve this session's captured BEGIN-time version for a REAL open
    /// transaction's commit (CONCEPT:MEDULLA-KG.txn.serializable-zero-cost — NE-071). `None` here means
    /// `begin_txn()`'s best-effort capture (see [`Self::txn_begin_version`]'s
    /// doc) could not resolve the pinned graph at `BEGIN` time — which almost
    /// always means the commit path's own `graph_core` lookup is about to
    /// fail with the exact same "graph not found" error anyway. Fail CLOSED
    /// instead of quietly falling back to `TxnBeginVersion::Autocommit`: that
    /// would silently reopen the exact P0 this track closes, for a genuine
    /// multi-statement transaction whose predicate/read-set state may span
    /// real client think-time. Surface a clear, typed error now instead.
    pub fn require_txn_begin_version(&self) -> WireResult<TxnBeginVersion> {
        match *self.txn_begin_version.lock() {
            Some(v) => Ok(TxnBeginVersion::Begin(v)),
            None => Err(user_err(
                "transaction has no captured BEGIN-time version snapshot (the pinned graph \
                 could not be resolved at BEGIN); roll back and retry the transaction",
            )),
        }
    }

    /// Build a fresh per-connection session. `default_graph` is the graph a new
    /// connection runs against until `SET graph`/startup overrides it. The session
    /// remains unusable until the wire binds an authenticated actor.
    pub fn new(state: Arc<RwLock<ServerState>>, default_graph: String) -> Self {
        Self::new_unbound(state, default_graph)
    }

    /// Name the mapping this session reads (the startup parameter `medulla.mapping`,
    /// `id@revision`). Idempotent: the first non-empty value stays for the connection.
    pub fn bind_mapping(&self, mapping: Option<String>) {
        let Some(mapping) = mapping.filter(|value| !value.is_empty()) else {
            return;
        };
        self.bound_mapping.lock().get_or_insert(mapping);
    }

    /// The mapping this session reads, when it is a projection session.
    pub fn bound_mapping(&self) -> Option<String> {
        self.bound_mapping.lock().clone()
    }

    fn new_unbound(state: Arc<RwLock<ServerState>>, default_graph: String) -> Self {
        Self {
            state,
            graph: parking_lot::Mutex::new(default_graph.clone()),
            startup_graph: parking_lot::Mutex::new(default_graph),
            startup_resolved: Default::default(),
            bound_mapping: Default::default(),
            native_protocol: Default::default(),
            native_scopes: Default::default(),
            login: Default::default(),
            actor: Default::default(),
            authority: Default::default(),
            attempt_nonce: Default::default(),
            txn: Default::default(),
            graph_txn: Default::default(),
            txn_graph: Default::default(),
            txn_failed: Default::default(),
            copy: Default::default(),
            #[cfg(feature = "query")]
            xmodal: Default::default(),
            txn_isolation: parking_lot::Mutex::new(
                medulla_server_api::txn::IsolationLevel::Snapshot,
            ),
            txn_begin_version: Default::default(),
            session_isolation_default: Default::default(),
            pending_isolation: Default::default(),
            serializable_predicate_reads: Default::default(),
            txn_replay_log: Default::default(),
            recovered_intents: Default::default(),
            statement_cancel: Default::default(),
            activity_registry: Default::default(),
            activity_guard: Default::default(),
        }
    }

    /// Name the listener registry this session registers its activity row in. Idempotent: the
    /// first registry stays for the connection.
    pub fn bind_activity(&self, registry: Arc<activity::WireActivity>) {
        self.activity_registry.lock().get_or_insert(registry);
    }

    /// Register this session's activity row under the backend-key `pid` the login set, as the
    /// verified authority's principal in its tenant. Idempotent, and a no-op for a session no
    /// listener registry was bound to.
    pub fn register_activity(&self, pid: i32) -> WireResult<()> {
        let Some(registry) = self.activity_registry.lock().clone() else {
            return Ok(());
        };
        let mut guard = self.activity_guard.lock();
        if guard.is_some() {
            return Ok(());
        }
        let authority = self.carrier_authority()?;
        let principal = self.verified_actor()?;
        *guard = Some(registry.register(
            pid,
            authority.tenant_scope().to_string(),
            principal,
            self.current_graph(),
        ));
        Ok(())
    }

    /// The registered rows this session's caller may read, as the catalog's session rows: the
    /// caller's tenant, and without `kg:admin` only the caller's own principal.
    fn visible_sessions(&self) -> Vec<medulla_sql_system_catalog::PgStatActivityRow> {
        let Some(registry) = self.activity_registry.lock().clone() else {
            return Vec::new();
        };
        let (Ok(authority), Ok(principal)) = (self.carrier_authority(), self.verified_actor())
        else {
            return Vec::new();
        };
        registry
            .visible_to(authority.tenant_scope(), &principal, authority.is_admin())
            .into_iter()
            .map(|row| medulla_sql_system_catalog::PgStatActivityRow {
                pid: row.pid,
                tenant: row.tenant,
                principal: row.principal,
                graph: row.graph,
                state: row.state,
                query_start_ms: row.query_start_ms,
                query: row.query,
            })
            .collect()
    }

    /// Install a fresh cancellation token for the statement about to run and return
    /// a handle to it (MEDULLA-DURABLE-KERNEL-R035.5). Every [`Self::run_read`] the
    /// statement reaches carries this token until [`Self::end_statement`].
    pub fn begin_statement(&self) -> medulla_sql::sql::CancellationToken {
        let token = medulla_sql::sql::CancellationToken::new();
        *self.statement_cancel.lock() = Some(token.clone());
        token
    }

    /// Take the running statement's cancellation token, ending the statement.
    pub fn end_statement(&self) -> Option<medulla_sql::sql::CancellationToken> {
        self.statement_cancel.lock().take()
    }

    /// Return the session to the state it had right after startup
    /// (MEDULLA-DURABLE-KERNEL-R035.6): the startup graph binding, no buffered
    /// statement or `COPY`, and no pending or session isolation setting. The caller
    /// refuses this inside an open transaction.
    pub fn reset_to_startup(&self) {
        *self.graph.lock() = self.startup_graph.lock().clone();
        let _ = self.take_txn();
        #[cfg(feature = "query")]
        let _ = self.take_xmodal();
        self.serializable_predicate_reads.lock().clear();
        self.txn_replay_log.lock().clear();
        *self.copy.lock() = None;
        *self.pending_isolation.lock() = None;
        *self.session_isolation_default.lock() = None;
    }

    /// The `StatementKind::DiscardAll` arm of [`WireProtocol::execute`]
    /// (MEDULLA-DURABLE-KERNEL-R035.6): refused with SQLSTATE `25001` inside an open
    /// transaction, else the session returns to its startup state.
    fn handle_discard_all(&self) -> WireResult<WireOutcome> {
        if self.in_txn() {
            return Err(WireError {
                code: "25001".to_string(),
                message: "DISCARD ALL cannot run inside a transaction block".to_string(),
            });
        }
        self.reset_to_startup();
        Ok(WireOutcome::command("DISCARD ALL"))
    }

    /// The token a read runs with: the running statement's, else a fresh one.
    fn statement_cancel_token(&self) -> medulla_sql::sql::CancellationToken {
        self.statement_cancel.lock().clone().unwrap_or_default()
    }

    /// `context` with the verdict whether it may administer, from the rights as they are now
    /// (MEDULLA-IDENTITY-R945).
    async fn judged(
        &self,
        context: medulla_server_api_knob_config::authority_context::VerifiedRequestContext,
    ) -> medulla_server_api_knob_config::authority_context::VerifiedRequestContext {
        let state = self.state.read().await;
        context.judged(|agent| state.isolation.has_admin_capability(agent))
    }

    /// The login this connection rests on, once it has signed in.
    pub fn session_login(&self) -> Option<crate::session_login::SessionLogin> {
        self.login.lock().clone()
    }

    /// Return when the login of this connection has ended (MEDULLA-IDENTITY-R789).
    pub async fn login_ended(&self) {
        crate::session_login::ended(&self.state, self.session_login()).await;
    }

    /// The refusal of a connection whose login has ended.
    pub fn session_revoked() -> WireError {
        WireError {
            code: "28000".to_string(),
            message: crate::session_login::session_revoked(),
        }
    }

    /// Refuse everything on a connection whose login has ended (MEDULLA-IDENTITY-R789).
    pub async fn refuse_ended_login(&self) -> WireResult<()> {
        let Some(login) = self.session_login() else {
            return Ok(());
        };
        if login.stands(&self.state.read().await.isolation) {
            Ok(())
        } else {
            medulla_kernel::metrics::process().access_denied();
            Err(Self::session_revoked())
        }
    }

    /// Run `work` of one statement until it ends or the login of the connection does. A login that
    /// ends stops the reads of the statement, and no row of it is sent; a write that is stored by
    /// then is answered as what it is.
    async fn while_logged_in(
        &self,
        work: impl Future<Output = WireResult<WireOutcome>>,
    ) -> WireResult<WireOutcome> {
        let own_token = self.statement_cancel.lock().is_none();
        if own_token {
            self.begin_statement();
        }
        let mut work = std::pin::pin!(work);
        let outcome = tokio::select! {
            biased;
            outcome = &mut work => outcome,
            () = self.login_ended() => {
                self.statement_cancel_token().cancel();
                match work.await {
                    Ok(WireOutcome::Rows(_)) | Err(_) => Err(Self::session_revoked()),
                    stored => stored,
                }
            }
        };
        if own_token {
            self.end_statement();
        }
        outcome
    }

    /// The authority the next statement runs with. A native login stands for the whole session, so
    /// an administrator's is judged again: after a withdrawal the session refuses to go on.
    async fn statement_authority(&self) -> WireResult<()> {
        let bound = self.carrier_authority()?;
        self.refuse_ended_login().await?;
        let native = self.native_protocol.lock().is_some();
        if native && bound.is_admin() {
            self.login_context().await?;
        }
        Ok(())
    }

    /// Verify and bind a current signed request for an auxiliary SQL carrier.
    /// The first request fixes the connection actor; later requests must carry
    /// the same verified actor and current graph.
    pub async fn authenticate_request(&self, request: &Request) -> WireResult<()> {
        let (secret, server) = {
            let state = self.state.read().await;
            (state.auth_secret.clone(), state.context.clone())
        };
        let context = medulla_server_auth::auth::verify_request(&server, &secret, request)
            .map_err(|message| {
                medulla_kernel::metrics::process().auth_failure();
                WireError {
                    code: "28000".to_string(),
                    message,
                }
            })?;
        let context = self.judged(context).await;
        let verified_authority = CarrierAuthority::from_verified(&context).map_err(|message| {
            medulla_kernel::metrics::process().access_denied();
            WireError {
                code: "28000".to_string(),
                message,
            }
        })?;

        let policy = medulla_capabilities::policy(&request.method);
        if !context.allows_method(policy.authz_action, policy.mutates) {
            medulla_kernel::metrics::process().access_denied();
            return Err(WireError {
                code: "42501".to_string(),
                message: context.scope_refusal(policy.authz_action),
            });
        }
        if request.graph != self.current_graph() {
            return Err(WireError {
                code: "3D000".to_string(),
                message: "signed request graph does not match the connection graph".to_string(),
            });
        }

        let verified_actor = context.agent_id();
        self.bind_authority(verified_authority, verified_actor)?;
        *self.attempt_nonce.lock() = context.attempt_nonce();
        Ok(())
    }

    /// Bind a native SQL connection to the wire login `record` it signed in with: the principal and
    /// the scopes are the record's, and the connection ends with it (MEDULLA-IDENTITY-R789).
    pub async fn bind_wire_login(
        &self,
        protocol: &str,
        record: &medulla_identity_core_types::identity::WireLoginRecord,
    ) -> WireResult<()> {
        let login = {
            let state = self.state.read().await;
            crate::session_login::SessionLogin::of(
                &state.isolation,
                Some(record),
                &record.principal,
            )
        };
        self.login.lock().get_or_insert(login);
        self.bind_authenticated_sql_actor(protocol, &record.principal, &record.scopes)
            .await
    }

    /// Bind the server-owned carrier for a native SQL connection after its
    /// protocol adapter has verified the mandatory SCRAM/HMAC password proof.
    pub async fn bind_authenticated_sql_actor(
        &self,
        protocol: &str,
        actor: &str,
        scopes: &[String],
    ) -> WireResult<()> {
        self.refuse_ended_login().await?;
        let (secret, server, login) = {
            let state = self.state.read().await;
            (
                state.auth_secret.clone(),
                state.context.clone(),
                crate::session_login::SessionLogin::of(&state.isolation, None, actor),
            )
        };
        self.login.lock().get_or_insert(login);
        let context = medulla_server_api_knob_config::authority_context::VerifiedRequestContext::authenticated_sql_wire_actor(
            &server, &secret, protocol, actor, scopes,
        )
        .map_err(|message| WireError {
            code: "28000".to_string(),
            message,
        })?;
        let context = self.judged(context).await;
        let authority = CarrierAuthority::from_verified(&context).map_err(|message| WireError {
            code: "28000".to_string(),
            message,
        })?;
        self.bind_authority(authority, context.agent_id())?;
        *self.native_protocol.lock() = Some(protocol.to_string());
        *self.native_scopes.lock() = scopes.to_vec();
        // A native SQL login has no signed request nonce. Clear a nonce left by
        // an earlier signed request on a reused session before any SQL batch is
        // compiled, so the next native operation cannot inherit another request's
        // attempt identity.
        *self.attempt_nonce.lock() = None;
        Ok(())
    }

    pub fn bind_authority(
        &self,
        verified_authority: CarrierAuthority,
        verified_actor: &str,
    ) -> WireResult<()> {
        if verified_actor.trim().is_empty() {
            medulla_kernel::metrics::process().access_denied();
            return Err(WireError {
                code: "28000".to_string(),
                message: "verified wire identity is required".to_string(),
            });
        }
        {
            let mut authority = self.authority.lock();
            match authority.as_ref() {
                Some(bound) if !Self::same_stable_authority(bound, &verified_authority) => {
                    return Err(WireError {
                        code: "28000".to_string(),
                        message: "verified authority cannot change within a connection".to_string(),
                    })
                }
                // Request nonce and idempotency key are attempt metadata. Keep
                // the stable connection identity pinned, but replace the
                // attempt-specific carrier for the operation being compiled.
                Some(_) => *authority = Some(verified_authority),
                None => *authority = Some(verified_authority),
            }
        }
        let mut actor = self.actor.lock();
        match actor.as_deref() {
            Some(bound) if bound != verified_actor => Err(WireError {
                code: "28000".to_string(),
                message: "verified actor cannot change within a connection".to_string(),
            }),
            Some(_) => Ok(()),
            None => {
                *actor = Some(verified_actor.to_string());
                Ok(())
            }
        }
    }

    /// Compare the authority fields that identify a connection. Request
    /// nonce and idempotency key belong to one attempt and must refresh on a
    /// persistent signed SQLite connection.
    fn same_stable_authority(left: &CarrierAuthority, right: &CarrierAuthority) -> bool {
        left.tenant_scope() == right.tenant_scope()
            && left.actor_scope() == right.actor_scope()
            && left.owner_scope() == right.owner_scope()
            && left.agent_id() == right.agent_id()
            && left.is_admin() == right.is_admin()
            && left.can_read() == right.can_read()
            && left.can_write() == right.can_write()
    }

    /// Return one stable opaque operation id for a signed request sequence.
    /// Native sessions have no attempt nonce and retain fresh server ids; signed
    /// explicit/mixed/CREATE commits use this derived id; mixed and CREATE
    /// intents persist it so a reconnecting owner can replay the same operation
    /// without the new request key changing the durable identity.
    fn request_operation_id(&self) -> WireResult<uuid::Uuid> {
        if self.attempt_nonce.lock().is_none() {
            return Ok(uuid::Uuid::new_v4());
        }
        let authority = self.carrier_authority()?;
        use sha2::{Digest, Sha256};
        let mut digest = Sha256::new();
        digest.update(b"epistemic-graph/wire-signed-operation\0");
        digest.update(authority.owner_scope().as_bytes());
        digest.update([0]);
        digest.update(authority.idempotency_key().as_bytes());
        let digest = digest.finalize();
        let mut bytes = [0_u8; 16];
        bytes.copy_from_slice(&digest[..16]);
        Ok(uuid::Uuid::from_bytes(bytes))
    }

    /// Dispatch one engine method as this connection's verified principal, through the same
    /// router chokepoint every other request enters (MEDULLA-DURABLE-KERNEL-R035.7.2).
    ///
    /// The verified context is rebuilt from the login that bound the session's carrier, and its
    /// carrier must be the one the session holds, so the method is authorized, row-scoped and
    /// audited exactly as a signed request from the same principal. There is no session-only
    /// shortcut: a refusal is the router's own refusal, returned as the response.
    pub async fn dispatch_method(
        &self,
        method: medulla_protocol_types::protocol::Method,
    ) -> WireResult<medulla_protocol_types_result_contract::support_04::Response> {
        let (context, actor) = self.login_context().await?;
        let request = medulla_protocol_types::protocol::Request {
            id: 0,
            graph: self.current_graph(),
            auth_token: String::new(),
            agent_id: Some(actor),
            method,
            trace_id: None,
        };
        Ok(medulla_server_api::api::reentry::dispatch_verified_request(
            &self.state,
            request,
            context,
        )
        .await)
    }

    /// Dispatch one engine method as the fixed engine service `service` holding `scopes`, through
    /// the same router chokepoint, on behalf of this verified connection
    /// (MEDULLA-DURABLE-KERNEL-R035.7.2). The connection must already carry a verified
    /// authority; every call gets a fresh idempotency key and attempt nonce, so two writes never
    /// replay one another. The service identity authorizes only the scopes named here.
    pub async fn dispatch_service_method(
        &self,
        service: &str,
        scopes: &[&str],
        method: medulla_protocol_types::protocol::Method,
    ) -> WireResult<medulla_protocol_types_result_contract::support_04::Response> {
        self.carrier_authority()?;
        let server = self.state.read().await.context.clone();
        let fixed =
            medulla_server_api_knob_config::authority_context::VerifiedRequestContext::authenticated_fixed_service_actor(
                &server, service, scopes,
            )
            .map_err(|message| WireError {
                code: "28000".to_string(),
                message,
            })?;
        let context =
            medulla_server_api_knob_config::authority_context::VerifiedRequestContext::from_verified_claims_with_nonce(
                fixed.claims().clone(),
                format!("{service}:{}", uuid::Uuid::new_v4()),
                Some(medulla_types_contract::contract::Nonce::minted()),
            );
        let request = medulla_protocol_types::protocol::Request {
            id: 0,
            graph: self.current_graph(),
            auth_token: String::new(),
            agent_id: Some(context.agent_id().to_string()),
            method,
            trace_id: None,
        };
        Ok(medulla_server_api::api::reentry::dispatch_verified_request(
            &self.state,
            request,
            context,
        )
        .await)
    }

    /// Whether the verified login holds `scope` exactly or through a wildcard of its domain.
    /// The coarse `kg:read` / `kg:write` aggregates never stand in for it.
    pub async fn holds_scope(&self, scope: &str) -> WireResult<bool> {
        Ok(self.login_context().await?.0.allows_action(scope))
    }

    /// The verified context of the login that bound this session, and its actor. The carrier
    /// derived from it must equal the one the session holds; a session never dispatches under
    /// an authority other than its own.
    async fn login_context(
        &self,
    ) -> WireResult<(
        medulla_server_api_knob_config::authority_context::VerifiedRequestContext,
        String,
    )> {
        let bound = self.carrier_authority()?;
        self.refuse_ended_login().await?;
        let actor = self.verified_actor()?;
        let protocol = self
            .native_protocol
            .lock()
            .clone()
            .ok_or_else(|| WireError {
                code: "28000".to_string(),
                message: "a native SQL login is required".to_string(),
            })?;
        let scopes = self.native_scopes.lock().clone();
        let (secret, server) = {
            let state = self.state.read().await;
            (state.auth_secret.clone(), state.context.clone())
        };
        let context =
            medulla_server_api_knob_config::authority_context::VerifiedRequestContext::authenticated_sql_wire_actor(
                &server, &secret, &protocol, &actor, &scopes,
            )
            .map_err(|message| WireError {
                code: "28000".to_string(),
                message,
            })?;
        let context = self.judged(context).await;
        let derived = CarrierAuthority::from_verified(&context).map_err(|message| WireError {
            code: "28000".to_string(),
            message,
        })?;
        if !Self::same_stable_authority(&bound, &derived) {
            return Err(WireError {
                code: "28000".to_string(),
                message: "verified authority cannot change within a connection".to_string(),
            });
        }
        Ok((context, actor))
    }

    pub fn carrier_authority(&self) -> WireResult<CarrierAuthority> {
        self.authority.lock().clone().ok_or_else(|| WireError {
            code: "28000".to_string(),
            message: "current signed tenant authority is required".to_string(),
        })
    }

    /// Resolve the actor bound by the same verified authority as the carrier.
    /// Transport sessions may exist before authentication, but no stateful
    /// operation may turn that absence into an empty ACL identity.
    fn verified_actor(&self) -> WireResult<String> {
        self.carrier_authority()?;
        self.actor
            .lock()
            .as_deref()
            .filter(|actor| !actor.trim().is_empty())
            .map(str::to_owned)
            .ok_or_else(|| WireError {
                code: "28000".to_string(),
                message: "verified wire identity is required".to_string(),
            })
    }

    /// The rows of `core` the verified actor may read, with the uncommitted writes `overlay` lays
    /// over them inside an open transaction.
    async fn readable_view(
        &self,
        core: &medulla_graph_core::graph::GraphCore,
        overlay: Option<impl FnOnce(&mut medulla_graph_core::graph::GraphView)>,
    ) -> WireResult<medulla_graph_core::graph::GraphView> {
        self.verified_actor()?;
        let mut view = core.analysis_snapshot();
        #[cfg(feature = "security")]
        {
            let carrier = self.carrier_authority()?;
            let state = self.state.read().await;
            let narrow = carrier.row_filter(&state.isolation, &view);
            match overlay {
                Some(overlay) => medulla_server_api_knob_config::read_scope::overlay_own_writes(
                    &mut view, narrow, overlay,
                ),
                None => narrow(&mut view),
            }
        }
        #[cfg(not(feature = "security"))]
        if let Some(overlay) = overlay {
            overlay(&mut view);
        }
        Ok(view)
    }

    /// The verified carrier authority plus the configured persistence directory —
    /// the two inputs every `sql_catalog_acl` entry point needs (CONCEPT:NE-046 —
    /// MEDULLA-WIRE-CATALOG). Resolving both together here keeps the "persistence
    /// directory is mandatory" error identical across every call site that used
    /// to read it out of [`Self::user_table_store`] individually.
    async fn catalog_authority(&self) -> WireResult<(CarrierAuthority, std::path::PathBuf)> {
        let authority = self.carrier_authority()?;
        let persist_dir = self.state.read().await.persist_dir.clone().ok_or_else(|| {
            user_err("owner-scoped SQL catalog requires the configured persistence directory")
        })?;
        Ok((authority, std::path::PathBuf::from(persist_dir)))
    }

    /// Resolve this connection's TENANT-shared SQL catalog (CONCEPT:NE-046 —
    /// MEDULLA-WIRE-CATALOG). A verified carrier and the
    /// served engine's configured persistence directory are both mandatory.
    ///
    /// This performs NO per-table authorization of its own — same contract
    /// [`medulla_server::sql_tables::tenant_table_store`] itself documents ("the
    /// physical-open layer answers `which file`, never `is this caller
    /// allowed`"). Every wire call site that reads/writes actual table DATA now
    /// routes through [`medulla_server::sql_catalog_acl`]'s per-op authorize
    /// functions instead of this accessor (see `commit_table_txn_with_op`,
    /// `run_read`, `start_copy`). The one remaining caller of this exact method
    /// is `src/server/pgwire/mod.rs`'s `on_copy_done`, which re-fetches a
    /// table's schema (metadata only, no row access) purely to decode incoming
    /// COPY bytes — reachable ONLY after `start_copy` (via the SAME `execute`
    /// dispatch pgwire's own COPY statement runs through) already authorized
    /// `Insert` on that exact table for this connection, so no unauthorized
    /// existence/schema probe is newly possible through it.
    pub async fn user_table_store(&self) -> WireResult<TableStore> {
        let (authority, persist_dir) = self.catalog_authority().await?;
        medulla_server_auth::sql_catalog_acl::require_source_authority().map_err(user_err)?;
        medulla_server_auth::sql_tables::tenant_table_store(authority.tenant_scope(), &persist_dir)
            .map_err(user_err)
    }

    /// Commit a decoded native-wire COPY batch through the same owner-scoped
    /// SQL MutationBatch kernel as ordinary table DML.
    pub async fn commit_copy_rows(
        &self,
        table: String,
        columns: Vec<String>,
        rows: Vec<Vec<serde_json::Value>>,
    ) -> WireResult<usize> {
        let count = rows.len();
        if self.in_txn() {
            // NE-004: a `COPY … FROM STDIN` batch arrives as raw wire frames,
            // never as a single literal SQL statement, so it cannot be
            // recorded in the replay log as `ReplayStep::Sql` the way an
            // ordinary buffered statement is — record its decoded shape
            // directly instead (see `ReplayStep::CopyRows`'s doc).
            self.txn_replay_log.lock().push(
                medulla_server_ops::api::query_txn::txn_intent::ReplayStep::CopyRows {
                    table: table.clone(),
                    columns: columns.clone(),
                    rows: rows.clone(),
                },
            );
            self.buffer(TxnOp::Insert {
                table,
                col_order: columns,
                rows,
            });
            return Ok(count);
        }
        let mut txn = TableTxn::new();
        txn.push(TxnOp::Insert {
            table,
            col_order: columns,
            rows,
        });
        let graph = self.current_graph();
        self.on_rights(self.commit_table_txn(&graph, "COPY", txn))
            .await
    }

    /// Buffer a user-table op into the open transaction (panics if none open — callers
    /// guard with [`WireProtocol::in_txn`]).
    fn buffer(&self, op: TxnOp) {
        if let Some(t) = self.txn.lock().as_mut() {
            t.push(op);
        }
    }

    /// Buffer a graph-node op into the open transaction's node buffer (CONCEPT:MEDULLA-KG.compute.kg-transaction-is-pinned).
    fn buffer_node(&self, op: NodeOp) {
        self.graph_txn.lock().ops.push(op);
    }

    /// Whether the OPEN transaction is in the ABORTED state (CONCEPT:MEDULLA-KG.compute.kg-transaction-is-pinned).
    fn txn_aborted(&self) -> bool {
        *self.txn_failed.lock()
    }

    /// Open a fresh transaction (CONCEPT:MEDULLA-KG.compute.kg-transaction-is-pinned): reset both buffers + the aborted
    /// flag and pin the txn to the current graph (a txn stays within one shard).
    fn begin_txn(&self) {
        *self.txn.lock() = Some(TableTxn::new());
        self.graph_txn.lock().ops.clear();
        *self.txn_failed.lock() = false;
        *self.txn_graph.lock() = Some(self.current_graph());
        #[cfg(feature = "query")]
        {
            *self.xmodal.lock() = XmodalStaged::default();
        }
        // NE-005: baseline reset — `execute()`'s `StatementKind::Begin` arm
        // immediately overwrites this with the resolved level (inline clause,
        // else `pending_isolation`, else the session default, else Snapshot).
        *self.txn_isolation.lock() = medulla_server_api::txn::IsolationLevel::Snapshot;
        *self.txn_begin_version.lock() = None;
        self.serializable_predicate_reads.lock().clear();
        self.txn_replay_log.lock().clear();
    }

    /// Drain the open transaction's staged CROSS-MODAL write-set (CONCEPT:MEDULLA-KG.txn.isolation-ryow-begin-set),
    /// leaving it empty. Called by `COMMIT` (to hand the modalities to the shared
    /// cross-modal commit) and `ROLLBACK` (drain-and-drop).
    #[cfg(feature = "query")]
    fn take_xmodal(&self) -> XmodalStaged {
        std::mem::take(&mut self.xmodal.lock())
    }

    /// End the OPEN transaction (CONCEPT:MEDULLA-KG.compute.kg-transaction-is-pinned): drop both buffers, the pinned
    /// graph, and the aborted flag. Shared by COMMIT and ROLLBACK. Returns the
    /// user-table `TableTxn` (if any) and the buffered node ops, so COMMIT can
    /// apply them.
    pub fn take_txn(&self) -> (Option<TableTxn>, Vec<NodeOp>) {
        let table = self.txn.lock().take();
        let nodes = std::mem::take(&mut self.graph_txn.lock().ops);
        *self.txn_graph.lock() = None;
        *self.txn_failed.lock() = false;
        (table, nodes)
    }

    /// Append a copy-in data frame's bytes into the per-connection copy buffer
    /// (CONCEPT:MEDULLA-KG.query.register-each-user-table). The wire's copy-data hook calls this; a frame with no COPY in
    /// progress is a protocol error.
    pub fn append_copy_data(&self, data: &[u8]) -> WireResult<()> {
        if let Some(state) = self.copy.lock().as_mut() {
            state.buf.extend_from_slice(data);
            Ok(())
        } else {
            Err(user_err("COPY data received with no COPY in progress"))
        }
    }

    /// Take the in-flight copy state (CONCEPT:MEDULLA-KG.query.register-each-user-table) at copy-done, leaving `None`.
    pub fn take_copy_state(&self) -> Option<CopyState> {
        self.copy.lock().take()
    }

    /// Resolve `SET graph = '<name>'` / `SET graph TO <name>`. Returns `Some(outcome)`
    /// when the statement IS a graph SET (handled here), else `None` (not ours).
    fn try_set_graph(&self, sql: &str) -> Option<WireResult<WireOutcome>> {
        let trimmed = sql.trim().trim_end_matches(';').trim();
        let lower = trimmed.to_ascii_lowercase();
        let rest = lower.strip_prefix("set ")?;
        // Accept `graph = x` or `graph to x`.
        let after = rest.strip_prefix("graph")?.trim_start();
        let value_part = after
            .strip_prefix('=')
            .or_else(|| after.strip_prefix("to "))
            .or_else(|| after.strip_prefix("to"))?;
        // Recover the original-case value from the trimmed statement by length.
        let value_raw = &trimmed[trimmed.len() - value_part.trim_start().len()..];
        let name = value_raw
            .trim()
            .trim_matches(['\'', '"'].as_ref())
            .to_string();
        if name.is_empty() {
            return Some(Err(user_err("SET graph requires a graph name")));
        }
        // CONCEPT:MEDULLA-KG.compute.kg-transaction-is-pinned / KG-2.207 — a transaction is pinned to ONE graph (redb
        // shard) at BEGIN; switching graphs mid-txn would split a supposedly-atomic
        // commit across shards, so reject it.
        if self.in_txn() {
            return Some(Err(user_err(
                "cannot SET graph inside a transaction (a transaction is scoped to one graph)",
            )));
        }
        *self.graph.lock() = name;
        Some(Ok(WireOutcome::command("SET")))
    }

    /// Resolve `SET SESSION CHARACTERISTICS AS TRANSACTION ISOLATION LEVEL …`
    /// (the session default for every future `BEGIN`) or `SET TRANSACTION
    /// ISOLATION LEVEL …` (CONCEPT:MEDULLA-KG.txn.serializable-zero-cost — NE-005: applies to the CURRENTLY open
    /// transaction if one exists, else to the NEXT `BEGIN` — matching
    /// Postgres). Neither has a `sqlparser` AST arm `medulla_sql::sql::classify`
    /// recognizes (no `Statement::SetTransaction`/`Statement::SetSessionParam`
    /// case — everything unmatched falls to its `other => Err(...)`
    /// catch-all), so — exactly like `try_set_graph` above — these are
    /// intercepted TEXTUALLY BEFORE the classifier ever sees them. Returns
    /// `Some(outcome)` when `sql` IS one of these two statements (handled
    /// here), else `None` (not ours).
    fn try_set_isolation(&self, sql: &str) -> Option<WireResult<WireOutcome>> {
        let trimmed = sql.trim().trim_end_matches(';').trim();
        let lower = trimmed.to_ascii_lowercase();

        if let Some(rest) =
            lower.strip_prefix("set session characteristics as transaction isolation level")
        {
            let level_text = &trimmed[trimmed.len() - rest.len()..];
            return Some(match parse_sql_isolation_level(level_text) {
                Ok(level) => {
                    *self.session_isolation_default.lock() = Some(level);
                    Ok(WireOutcome::command("SET"))
                }
                Err(e) => Err(e),
            });
        }
        if let Some(rest) = lower.strip_prefix("set transaction isolation level") {
            let level_text = &trimmed[trimmed.len() - rest.len()..];
            return Some(match parse_sql_isolation_level(level_text) {
                Ok(level) => {
                    if self.in_txn() {
                        *self.txn_isolation.lock() = level;
                    } else {
                        *self.pending_isolation.lock() = Some(level);
                    }
                    Ok(WireOutcome::command("SET"))
                }
                Err(e) => Err(e),
            });
        }
        None
    }

    /// `SET <parameter> {TO | =} <value>` for the session parameters a dump or restore client
    /// sends before it reads anything (MEDULLA-DURABLE-KERNEL-R035.2) — the full set is the
    /// `ACCEPTED` list below, which the PG 16 dump/restore statement corpus pins. The engine
    /// has one fixed rendering of each (ISO dates, one float format, no timeouts, no
    /// row-security bypass, no per-session storage options), so the statement is accepted and
    /// changes nothing; any other parameter keeps the classifier's refusal.
    fn try_set_session_parameter(sql: &str) -> Option<WireResult<WireOutcome>> {
        const ACCEPTED: &[&str] = &[
            "datestyle",
            "intervalstyle",
            "extra_float_digits",
            "synchronize_seqscans",
            "statement_timeout",
            "lock_timeout",
            "idle_in_transaction_session_timeout",
            "transaction_timeout",
            "row_security",
            "client_encoding",
            // MEDULLA-DURABLE-KERNEL-R035.2: the remaining session GUCs a PG 16
            // client sets on connect and at archive replay — every one of them a
            // statement the 16.15 dump/restore binaries carry, verified against
            // their statement corpus. The engine has no counterpart behaviour for
            // any of them, so — like the list above — it accepts the assignment
            // and answers the command tag; refusing one breaks a real session's
            // setup and with it every dump.
            "standard_conforming_strings",
            "check_function_bodies",
            "xmloption",
            "client_min_messages",
            "escape_string_warning",
            "quote_all_identifiers",
            "default_table_access_method",
            "default_tablespace",
        ];
        let trimmed = sql.trim().trim_end_matches(';').trim();
        let lower = trimmed.to_ascii_lowercase();
        if let Some(name) = lower.strip_prefix("reset ") {
            // `RESET <parameter>` returns a parameter to its default, which is what it holds.
            let name = name.trim();
            return (name == "search_path" || ACCEPTED.contains(&name))
                .then(|| Ok(WireOutcome::command("RESET")));
        }
        let rest = lower.strip_prefix("set ")?.trim_start();
        let rest = rest
            .strip_prefix("session ")
            .map_or(rest, |after| after.trim_start());
        let name: String = rest
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
            .collect();
        let after = rest[name.len()..].trim_start();
        let assigns = after.starts_with('=') || after.starts_with("to ");
        (assigns && ACCEPTED.contains(&name.as_str())).then(|| Ok(WireOutcome::command("SET")))
    }

    /// `SHOW <parameter>` — the read-side counterpart of
    /// [`Self::try_set_session_parameter`] (MEDULLA-DURABLE-KERNEL-R035.2): the dump,
    /// restore and discovery clients read back the session parameters they were told
    /// about at startup (the federation catalog probe's first statement is
    /// `SHOW server_version`). The answer comes from
    /// `EngineCapabilities::for_build(true, false, None).wire_parameters()` — the one
    /// source of `server_version` (MEDULLA-ENGINE-PARITY-R020.2) and the same table the
    /// startup `ParameterStatus` report carries, so `SHOW` never disagrees with the
    /// startup report. A name outside that closed table (e.g. `SHOW TABLES`, which the
    /// classifier serves as a read) falls through untouched.
    fn try_show_session_parameter(sql: &str) -> Option<WireResult<WireOutcome>> {
        use medulla_sql_lang::sql::typed_result::{PgColType, TypedColumn, TypedQueryResult};

        let trimmed = sql.trim().trim_end_matches(';').trim();
        let lower = trimmed.to_ascii_lowercase();
        let rest = lower.strip_prefix("show ")?.trim();
        let name: String = rest
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
            .collect();
        if name.is_empty() {
            return None;
        }
        let report =
            medulla_catalog_source_types::engine_capabilities::EngineCapabilities::for_build(
                true, false, None,
            );
        let (param_name, value) = report
            .wire_parameters()
            .into_iter()
            .find(|(p, _)| *p == name.as_str())?;
        Some(Ok(WireOutcome::Rows(TypedQueryResult {
            columns: vec![TypedColumn {
                name: param_name.to_string(),
                ty: PgColType::Text,
            }],
            rows: vec![vec![serde_json::Value::String(value)]],
            stale_matviews: Vec::new(),
        })))
    }

    /// The stateless session-parameter intercepts (the `SET`/`RESET`/`SHOW`
    /// family), in the order `execute_statement` consults them
    /// (MEDULLA-DURABLE-KERNEL-R035.2). Every path that looks at a statement
    /// BEFORE classifying it must consult them too: the extended protocol's
    /// Describe step classifies a prepared template and derives its result
    /// schema by PLANNING it, and a statement one of these answers is not a
    /// real read — `SHOW server_version` classifies as a read but no planner
    /// serves it, so Describe planning it is what refused the dump client's
    /// first probe. Pure: it changes no graph or session state (the
    /// graph-switching intercepts are stateful and stay in the execute path).
    pub fn session_parameter_intercept(&self, sql: &str) -> Option<WireResult<WireOutcome>> {
        Self::try_set_session_parameter(sql).or_else(|| Self::try_show_session_parameter(sql))
    }

    /// Clone the target graph's `Arc<GraphCore>` out of the registry (read lock),
    /// or a clean error if it doesn't exist or is still being paged in. It never opens a
    /// cold graph: [`Self::check_access`] does, after it asked the right. The right to read is
    /// asked here again, for the steps that come here without a statement, as a Describe does.
    pub(crate) async fn graph_core(
        &self,
        graph: &str,
    ) -> WireResult<Arc<medulla_graph_core::graph::GraphCore>> {
        let s = self.state.read().await;
        self.refuse_without_right(&s, graph, AccessLevel::Read)?;
        let Some(entry) = s.registry.loaded(graph).map_err(user_err)? else {
            return Err(user_err(format!("graph '{graph}' not found")));
        };
        // MEDULLA-FEDERATED-QUERY-R706.13: no statement of a wire applies the query policies of
        // the graph, and every one that reaches its rows takes them from here.
        #[cfg(feature = "security")]
        if entry.core.names_policy() {
            let (carrier, actor) = (self.carrier_authority()?, self.verified_actor()?);
            let refusal = (!s.isolation.is_system(&actor)).then(|| {
                medulla_exec_incremental::policy_doors::refusal(
                    &entry.core,
                    carrier.tenant_scope(),
                    &actor,
                )
            });
            if let Some(refusal) = refusal.flatten() {
                return Err(user_err(refusal));
            }
        }
        Ok(entry.core.clone())
    }

    /// Open `graph` when the catalog knows it and the process has not opened it yet, as every
    /// graph is after a restart; a no-op for an open or an unknown one.
    async fn open_cold_graph(&self, graph: &str) {
        medulla_server_graph_request_boundary::dispatch::shared::ensure_graph_resident(
            &self.state,
            graph,
        )
        .await;
    }

    /// Refuse the connection's actor without `access` to `graph`, by the function and in the words
    /// of the request boundary (MEDULLA-IDENTITY-R779.3): a graph nobody created and one an import
    /// is still writing are refused like a foreign one.
    fn refuse_without_right(
        &self,
        state: &medulla_server_api::state::ServerState,
        graph: &str,
        access: AccessLevel,
    ) -> WireResult<()> {
        let actor = self.verified_actor()?;
        let refusal =
            medulla_server_auth::access::graph_right_refusal(state, Some(&actor), graph, access);
        match refusal {
            None => Ok(()),
            // 42501 — insufficient_privilege, what PostgreSQL reports for a missing right.
            Some(message) => Err(WireError {
                code: "42501".to_owned(),
                message,
            }),
        }
    }

    /// Ask the right to `graph`, then open it when it is cold, as a native request does
    /// (CONCEPT:MEDULLA-KG.query.concept-13, CONCEPT:MEDULLA-KG.sharding.lazy-graph-catalog).
    async fn check_access(&self, graph: &str, access: AccessLevel) -> WireResult<()> {
        self.refuse_without_right(&*self.state.read().await, graph, access)?;
        self.open_cold_graph(graph).await;
        Ok(())
    }

    /// Execute a read (`SELECT`/`WITH`/…) over `graph` by reusing the EXACT
    /// DataFusion path `Method::Sql` uses: take the owned off-lock
    /// `analysis_snapshot()` and run the served, context-cached SQL exec on the
    /// blocking pool (DataFusion's executor must not run on a reactor worker).
    pub async fn run_read(&self, graph: &str, sql: String) -> WireResult<TypedQueryResult> {
        // MEDULLA-DURABLE-KERNEL-R035.4: an `EXPLAIN` is judged by the statement it wraps, so
        // `EXPLAIN ANALYZE` of a write is refused before anything runs. The refusal carries
        // the `READ_ONLY_SQL` prefix, which the one SQLSTATE table maps to `0A000`.
        if sql
            .trim_start()
            .get(..7)
            .is_some_and(|head| head.eq_ignore_ascii_case("explain"))
        {
            medulla_sql::sql::require_single_read(&sql).map_err(user_err)?;
        }
        let core = self.graph_core(graph).await?;
        let in_txn = self.in_txn();
        // CONCEPT:MEDULLA-KG.compute.kg-transaction-is-pinned — read-your-own-writes: overlay this connection's buffered
        // graph-node ops onto the snapshot so a SELECT (or a candidate-id / RETURNING
        // read) issued INSIDE an open transaction observes the transaction's own
        // uncommitted inserts/updates/deletes. Off-txn reads are byte-for-byte
        // unchanged (the buffer is empty).
        let snap = self
            .readable_view(
                &core,
                in_txn.then_some(|view: &mut _| self.apply_node_buffer(view)),
            )
            .await?;
        // CONCEPT:NE-046 (MEDULLA-WIRE-CATALOG) / CONCEPT:MEDULLA-KG.query.register-user-tables-alongside —
        // register the CALLER'S AUTHORIZED user tables alongside the graph
        // projection so a SELECT can read a user table, JOIN it to `nodes`/`edges`,
        // or both in ONE plan — but ONLY the tables `authority` may Select from. See
        // `authorized_read_store`'s own doc for why this materializes an ephemeral,
        // per-call store instead of handing DataFusion the raw tenant-shared
        // catalog directly.
        // RF-019: a maintained-ANN read narrows its table inside this projection,
        // row-level security applied inside the probe.
        let (authority, persist_dir) = self.catalog_authority().await?;
        // EH-066: the caller's decision record views, when the statement can see them.
        let (read_only, system) =
            match medulla_server_ops::api::admin::decide_seam(&self.state).await {
                Some(decide) => (
                    decide
                        .read_only_relations(&self.state, &authority, &sql)
                        .await,
                    decide.system_relations(&self.state, &authority).await,
                ),
                None => (None, None),
            };
        let statement = sql.clone();
        let request_graph = medulla_server_auth::sql_catalog_acl::RequestGraph {
            name: graph.to_string(),
            core: Arc::clone(&core),
        };
        let projection = medulla_kernel::kernel::dispatch_support::spawn_blocking(move || {
            medulla_server_auth::sql_catalog_acl::authorized_read_store_for_query(
                &authority,
                &persist_dir,
                &statement,
                read_only.as_deref(),
                &request_graph,
                None,
            )
            .map(|store| store.with_system_relations(system))
        })
        .await
        .map_err(|error| user_err(format!("authorized read-store build task failed: {error}")))?
        .map_err(user_err)?;

        // The served whole-`SessionContext` cache (`sql_tables::sql_context_cache`)
        // is deliberately NOT used here: it is keyed by owner-hash and amortizes a
        // `SessionContext` build ACROSS requests for a STABLE store, but `store`
        // above is rebuilt fresh on every call from the caller's CURRENT
        // grants/RLS — a stale cached context could serve a table set or rows this
        // call is no longer (or is newly) authorized for. A cache that stays
        // correct under changing grants is a real follow-up living in
        // `sql_tables.rs` (outside this track's owned files), not something to
        // fake here. Both the in-txn and off-txn cases share this SAME uncached
        // path now — an in-txn overlaid snapshot could never have used the
        // served-context cache anyway (its buffered writes aren't reflected in
        // `version()`).
        // The statement runs over `graph`, so `medulla_catalog.matviews` lists that
        // graph's views (MEDULLA-INCREMENTAL-VIEWS-R005.3).
        let statement_graph = graph.to_string();
        // MEDULLA-DURABLE-KERNEL-R035.5: the running statement's token, so a wire
        // cancel request stops this read at its next batch boundary.
        let cancel = self.statement_cancel_token();
        let read_sql = sql.clone();
        let sessions = self.visible_sessions();
        let mut result = medulla_kernel::kernel::dispatch_support::spawn_blocking(move || {
            medulla_sql::sql::exec_sql_typed_with_tables_in_graph_sessions(
                &snap,
                projection.store(),
                Some(&statement_graph),
                &sql,
                &cancel,
                &sessions,
            )
        })
        .await
        .map_err(|e| user_err(format!("query task failed: {e}")))?
        .map_err(|msg| {
            if msg.starts_with("READ_ONLY_CATALOG_VIEW") {
                user_err(msg)
            } else {
                user_err(format!("SQL error: {msg}"))
            }
        })?;
        // MEDULLA-ENGINE-PARITY-R014.2: a read over a stale materialized view names it.
        result.stale_matviews = self.stale_matviews_read(&read_sql).await;
        Ok(result)
    }

    /// Replay this connection's buffered graph-node ops onto `view` (CONCEPT:MEDULLA-KG.compute.kg-transaction-is-pinned),
    /// in statement order, so a read over `view` reflects the open transaction's own
    /// writes. Never touches the live `GraphCore`.
    fn apply_node_buffer(&self, view: &mut medulla_graph_core::graph::GraphView) {
        for op in &self.graph_txn.lock().ops {
            match op {
                NodeOp::Add { id, blob } => view.overlay_add_node(id.clone(), blob.clone()),
                NodeOp::Cas {
                    id,
                    conditions,
                    updates,
                } => {
                    view.overlay_compare_and_set_fields(id, conditions, updates);
                }
                NodeOp::Remove { id } => view.overlay_remove_node(id),
            }
        }
    }

    /// Build a read-your-own-writes overlaid snapshot of `graph` for the OPEN
    /// transaction (CONCEPT:MEDULLA-KG.compute.kg-transaction-is-pinned) — the live snapshot plus every buffered node op.
    /// Used to resolve RETURNING rows / ON CONFLICT checks against the txn's own
    /// uncommitted state.
    async fn overlaid_snapshot(
        &self,
        graph: &str,
    ) -> WireResult<medulla_graph_core::graph::GraphView> {
        let core = self.graph_core(graph).await?;
        self.readable_view(&core, Some(|view: &mut _| self.apply_node_buffer(view)))
            .await
    }

    /// Buffer the ordinary user-table statements whose complete write-set is
    /// already present in the classified plan. This is a commit-free leaf shared
    /// by live transactions and durable replay.
    fn try_buffer_table_statement(&self, kind: &StatementKind) -> WireResult<Option<WireOutcome>> {
        let (op, outcome) = match kind {
            StatementKind::CreateTable(plan) => (
                TxnOp::CreateTable {
                    schema: TableSchema::new(plan.name.clone(), to_store_columns(&plan.columns)?)
                        .with_constraints(plan.constraints.clone()),
                    if_not_exists: plan.if_not_exists,
                },
                WireOutcome::command("CREATE TABLE"),
            ),
            StatementKind::DropTable(plan) => (
                TxnOp::DropTable {
                    name: plan.name.clone(),
                    if_exists: plan.if_exists,
                },
                WireOutcome::command("DROP TABLE"),
            ),
            StatementKind::AlterTable(plan) => (
                alter_txn_op(plan.clone())?,
                WireOutcome::command("ALTER TABLE"),
            ),
            StatementKind::InsertTable(insert) => (
                TxnOp::Insert {
                    table: insert.table.clone(),
                    col_order: insert.columns.clone(),
                    rows: insert.rows.clone(),
                },
                WireOutcome::command_rows("INSERT", insert.rows.len()),
            ),
            StatementKind::UpdateTable(update) => (
                TxnOp::Update {
                    table: update.table.clone(),
                    set: update.set.clone(),
                    selector: update.selector.pred.clone(),
                },
                WireOutcome::command("UPDATE"),
            ),
            StatementKind::DeleteTable(delete) => (
                TxnOp::Delete {
                    table: delete.table.clone(),
                    selector: delete.selector.pred.clone(),
                },
                WireOutcome::command("DELETE"),
            ),
            StatementKind::CreateView(plan) => (
                TxnOp::CreateView {
                    name: plan.name.clone(),
                    select_sql: plan.select_sql.clone(),
                    or_replace: plan.or_replace,
                },
                WireOutcome::command("CREATE VIEW"),
            ),
            StatementKind::DropView(plan) => (
                TxnOp::DropView {
                    name: plan.name.clone(),
                    if_exists: plan.if_exists,
                },
                WireOutcome::command("DROP VIEW"),
            ),
            _ => return Ok(None),
        };
        self.buffer(op);
        Ok(Some(outcome))
    }

    /// Buffer catalog-extension statements into the current user-table
    /// transaction without reaching any commit or intent coordinator.
    fn try_buffer_catalog_statement(&self, kind: &StatementKind) -> Option<WireOutcome> {
        let (op, outcome) = match kind {
            StatementKind::CreateExtension {
                name,
                if_not_exists,
            } => (
                TxnOp::CreateExtension {
                    name: name.clone(),
                    if_not_exists: *if_not_exists,
                },
                WireOutcome::command("CREATE EXTENSION"),
            ),
            StatementKind::DropExtension { name, if_exists } => (
                TxnOp::DropExtension {
                    name: name.clone(),
                    if_exists: *if_exists,
                },
                WireOutcome::command("DROP EXTENSION"),
            ),
            StatementKind::CreateSequence { def, if_not_exists } => (
                TxnOp::CreateSequence {
                    def: def.clone(),
                    if_not_exists: *if_not_exists,
                },
                WireOutcome::command("CREATE SEQUENCE"),
            ),
            StatementKind::DropSequence { name, if_exists } => (
                TxnOp::DropSequence {
                    name: name.clone(),
                    if_exists: *if_exists,
                },
                WireOutcome::command("DROP SEQUENCE"),
            ),
            StatementKind::DropTrigger { name, table } => (
                TxnOp::DropTrigger {
                    table: table.clone(),
                    name: name.clone(),
                },
                WireOutcome::command("DROP TRIGGER"),
            ),
            StatementKind::CreateFunction(plan) => (
                TxnOp::CreateFunction {
                    function: plan.func.clone(),
                    or_replace: plan.or_replace,
                },
                WireOutcome::command("CREATE FUNCTION"),
            ),
            StatementKind::DropFunction(plan) => (
                TxnOp::DropFunction {
                    name: plan.name.clone(),
                    if_exists: plan.if_exists,
                },
                WireOutcome::command("DROP FUNCTION"),
            ),
            StatementKind::CreateAnnIndex(plan) => (
                TxnOp::IndexCatalog(IndexCatalogTxnOp::PutAnnIndex { plan: plan.clone() }),
                WireOutcome::command("CREATE INDEX"),
            ),
            StatementKind::CreateIndex(plan) => (
                TxnOp::IndexCatalog(IndexCatalogTxnOp::PutSecondaryIndex { plan: plan.clone() }),
                WireOutcome::command("CREATE INDEX"),
            ),
            StatementKind::CreateHypertable(plan) => (
                TxnOp::IndexCatalog(IndexCatalogTxnOp::PutHypertable { plan: plan.clone() }),
                WireOutcome::Rows(single_text_result(
                    "create_hypertable",
                    &format!("public.{}", plan.table),
                )),
            ),
            StatementKind::CreateContinuousAggregate(plan) => (
                TxnOp::CreateView {
                    name: plan.name.clone(),
                    select_sql: plan.select_sql.clone(),
                    or_replace: true,
                },
                WireOutcome::command("CREATE MATERIALIZED VIEW"),
            ),
            _ => return None,
        };
        self.buffer(op);
        Some(outcome)
    }

    /// Buffer any statement that contributes to the user-table transaction.
    /// The `INSERT … SELECT` arm resolves its read once, then joins the same
    /// commit-free leaf as every already-materialized table plan.
    async fn try_buffer_transaction_table_statement(
        &self,
        graph: &str,
        sql: &str,
        kind: &StatementKind,
    ) -> WireResult<Option<WireOutcome>> {
        if let StatementKind::InsertSelect(insert) = kind {
            let result = self.run_read(graph, insert.select_sql.clone()).await?;
            if result.columns.len() != insert.columns.len() {
                return Err(user_err(format!(
                    "INSERT … SELECT column count mismatch: {} target columns, {} selected",
                    insert.columns.len(),
                    result.columns.len()
                )));
            }
            let count = result.rows.len();
            self.buffer(TxnOp::Insert {
                table: insert.table.clone(),
                col_order: insert.columns.clone(),
                rows: result.rows,
            });
            return Ok(Some(WireOutcome::command_rows("INSERT", count)));
        }
        if matches!(
            kind,
            StatementKind::PropertyGraphDdlRequiresCatalogAdmission(_)
        ) {
            let authority = self.carrier_authority()?;
            let statement =
                medulla_sql_lang::sql::pgq::parse_property_graph_ddl(sql, authority.tenant_scope())
                    .map_err(user_err)?;
            let (op, tag) = PropertyGraphTxnOp::from_statement(statement, authority.agent_id());
            self.buffer(TxnOp::PropertyGraphDdl(op));
            return Ok(Some(WireOutcome::command(tag)));
        }
        if let StatementKind::CreateTrigger(plan) = kind {
            // The machine is resolved now, so an unknown id refuses
            // `TRIGGER_MACHINE_INVALID` at the statement; the trigger itself
            // installs with the transaction (MEDULLA-ENGINE-PARITY-R012.2).
            let (_, persist_dir) = self.catalog_authority().await?;
            let spec = medulla_table_store::tables::resolve_trigger_spec(
                &persist_dir,
                &plan.table,
                &plan.name,
                plan.timing,
                plan.events.clone(),
                &plan.machine_id,
            )
            .map_err(user_err)?;
            self.buffer(TxnOp::CreateTrigger { spec });
            return Ok(Some(WireOutcome::command("CREATE TRIGGER")));
        }
        if let Some(outcome) = self.try_buffer_table_statement(kind)? {
            return Ok(Some(outcome));
        }
        Ok(self.try_buffer_catalog_statement(kind))
    }

    /// The classify → read/write dispatch (CONCEPT:MEDULLA-KG.query.describe / MEDULLA-049), factored out
    /// of [`WireSession::execute`] so the caller can latch the aborted-txn state on a
    /// returned error. When `in_txn`, graph-node and user-table DML buffer instead of
    /// applying; otherwise behavior is the immediate path.
    async fn dispatch_kind(
        &self,
        graph: &str,
        sql: &str,
        kind: StatementKind,
        in_txn: bool,
    ) -> WireResult<WireOutcome> {
        match kind {
            StatementKind::Read | StatementKind::Explain => {
                let result = self.run_read(graph, sql.to_string()).await?;
                Ok(WireOutcome::Rows(result))
            }
            // ── graph-node DML (CONCEPT:MEDULLA-KG.compute.kg-transaction-is-pinned): buffer when in a txn ──────────────
            StatementKind::InsertNodes(ins) if in_txn => self.buffer_insert(graph, sql, ins).await,
            StatementKind::InsertNodes(ins) => self.run_insert(graph, sql, ins).await,
            StatementKind::UpdateNodes(upd) if in_txn => self.buffer_update(graph, sql, upd).await,
            StatementKind::UpdateNodes(upd) => self.run_update(graph, sql, upd).await,
            StatementKind::DeleteNodes(del) if in_txn => self.buffer_delete(graph, sql, del).await,
            StatementKind::DeleteNodes(del) => self.run_delete(graph, sql, del).await,
            // ── arbitrary user-defined relational tables (CONCEPT:MEDULLA-KG.query.register-user-tables-alongside/MEDULLA-020) ───
            StatementKind::CreateTable(plan) => self.run_create_table(graph, sql, plan).await,
            StatementKind::DropTable(plan) => self.run_drop_table(graph, sql, plan).await,
            // CONCEPT:MEDULLA-KG.query.register-user-tables-alongside ADD COLUMN + CONCEPT:MEDULLA-KG.query.rename-table-moves-catalog the rest — staged into the txn.
            StatementKind::AlterTable(plan) => self.run_alter_table(graph, sql, plan).await,
            StatementKind::InsertTable(ins) => self.run_insert_table(graph, sql, ins).await,
            StatementKind::InsertSelect(ins) => self.run_insert_select(graph, sql, ins).await,
            StatementKind::UpdateTable(upd) => self.run_update_table(graph, sql, upd).await,
            StatementKind::DeleteTable(del) => self.run_delete_table(graph, sql, del).await,
            // CONCEPT:MEDULLA-KG.query.insert-into-nodes-select — INSERT INTO nodes … SELECT (facade dispatch).
            StatementKind::InsertNodesSelect(ins) if in_txn => {
                self.buffer_insert_nodes_select(graph, sql, ins).await
            }
            StatementKind::InsertNodesSelect(ins) => {
                self.run_insert_nodes_select(graph, sql, ins).await
            }
            // CONCEPT:MEDULLA-KG.query.update-delete-from — UPDATE nodes … FROM … / DELETE FROM nodes … USING … .
            StatementKind::UpdateNodesJoin(upd) if in_txn => {
                self.buffer_update_nodes_join(graph, sql, upd).await
            }
            StatementKind::UpdateNodesJoin(upd) => {
                self.run_update_nodes_join(graph, sql, upd).await
            }
            StatementKind::DeleteNodesJoin(del) if in_txn => {
                self.buffer_delete_nodes_join(graph, sql, del).await
            }
            StatementKind::DeleteNodesJoin(del) => {
                self.run_delete_nodes_join(graph, sql, del).await
            }
            // CONCEPT:MEDULLA-KG.query.create-drop-view — CREATE/DROP VIEW over the durable view catalog.
            StatementKind::CreateView(plan) => self.run_create_view(graph, sql, plan).await,
            StatementKind::DropView(plan) => self.run_drop_view(graph, sql, plan).await,
            // CONCEPT:MEDULLA-KG.query.create-drop-extension-over — CREATE/DROP EXTENSION over the durable extension catalog.
            StatementKind::CreateExtension {
                name,
                if_not_exists,
            } => {
                self.run_create_extension(graph, sql, name, if_not_exists)
                    .await
            }
            StatementKind::DropExtension { name, if_exists } => {
                self.run_drop_extension(graph, sql, name, if_exists).await
            }
            // MEDULLA-ENGINE-PARITY-R013.2 — CREATE/DROP SEQUENCE over the durable allocator.
            StatementKind::CreateSequence { def, if_not_exists } => {
                self.run_create_sequence(graph, sql, def, if_not_exists)
                    .await
            }
            StatementKind::DropSequence { name, if_exists } => {
                self.run_drop_sequence(graph, sql, name, if_exists).await
            }
            // MEDULLA-ENGINE-PARITY-R012.2 — CREATE/DROP TRIGGER over a stored statechart.
            StatementKind::CreateTrigger(plan) => self.run_create_trigger(graph, sql, plan).await,
            StatementKind::DropTrigger { name, table } => {
                self.run_drop_trigger(graph, sql, table, name).await
            }
            // CONCEPT:MEDULLA-KG.query.create-drop-function — CREATE/DROP FUNCTION over the durable function catalog.
            StatementKind::CreateFunction(plan) => self.run_create_function(graph, sql, plan).await,
            StatementKind::DropFunction(plan) => self.run_drop_function(graph, sql, plan).await,
            // CONCEPT:MEDULLA-KG.query.real-ann-top-k — pgvector ANN index registration.
            StatementKind::CreateAnnIndex(plan) => {
                self.run_create_ann_index(graph, sql, plan).await
            }
            StatementKind::CreateIndex(plan) => self.run_create_index(graph, sql, plan).await,
            StatementKind::DropIndex { name, if_exists } => {
                self.run_drop_index(graph, sql, name, if_exists).await
            }
            // CONCEPT:MEDULLA-KG.query.continuous-aggregate-lowering — TimescaleDB hypertable + continuous aggregate.
            StatementKind::CreateHypertable(plan) => {
                self.run_create_hypertable(graph, sql, plan).await
            }
            StatementKind::CreateContinuousAggregate(plan) => {
                self.run_create_continuous_aggregate(graph, sql, plan).await
            }
            // MEDULLA-ENGINE-PARITY-R014.1 — CREATE/REFRESH/DROP MATERIALIZED VIEW.
            StatementKind::CreateMatView(plan) => self.run_create_matview(graph, sql, plan).await,
            StatementKind::RefreshMatView { name } => {
                self.run_refresh_matview(graph, sql, name).await
            }
            StatementKind::DropMatView { name, if_exists } => {
                self.run_drop_matview(graph, sql, name, if_exists).await
            }
            // `COPY … FROM STDIN` (CONCEPT:MEDULLA-KG.query.register-each-user-table): switch into copy-in mode; the
            // streamed rows are ingested by the wire's copy-done hook.
            StatementKind::CopyIn(plan) => self.start_copy(plan).await,
            // `COPY … TO STDOUT` (MEDULLA-ENGINE-PARITY-R006.1): a plain SELECT through
            // the authorized read path, encoded as copy lines.
            StatementKind::CopyOut(plan) => self.run_copy_out(graph, plan).await,
            // MEDULLA-DURABLE-KERNEL-R035.6 — handled before dispatch by `execute`; the
            // same session reset when a caller dispatches it directly.
            StatementKind::DiscardAll => self.handle_discard_all(),
            // MEDULLA-DURABLE-KERNEL-R035.2 — handled before dispatch by `execute` (the
            // engine holds no relation lock visible to SQL, R035.3); the same no-op
            // answer when a caller dispatches it directly.
            StatementKind::LockTable => Ok(WireOutcome::command("LOCK TABLE")),
            // SQL/PGQ, plus the transaction-control kinds handled before dispatch.
            StatementKind::Begin
            | StatementKind::Commit
            | StatementKind::Rollback
            | StatementKind::PropertyGraphDdlRequiresCatalogAdmission(_)
            | StatementKind::PropertyGraphPrivilegeRequiresCatalogAdmission(_)
            | StatementKind::GraphTableReadRequiresCatalogAdmission(_) => {
                self.dispatch_property_graph(graph, sql, kind, in_txn).await
            }
        }
    }

    /// The SQL/PGQ arm of [`Self::dispatch_kind`].
    ///
    /// Property-graph DDL is catalog DDL: the classifier deliberately carries no
    /// tenant, so the statement is reparsed here under the VERIFIED request
    /// scope and committed through the SAME owner-scoped catalog transaction and
    /// the SAME per-op authorization as `CREATE VIEW`. `GRAPH_TABLE` is a read:
    /// it resolves against the authoritative catalog, lowers to ordinary
    /// relational SQL, and then runs through the SAME authorized read path as
    /// any other `SELECT`, so it inherits per-base-relation Select authorization
    /// and row-level security unchanged.
    ///
    /// Transaction control never reaches here; it is handled before dispatch.
    async fn dispatch_property_graph(
        &self,
        graph: &str,
        sql: &str,
        kind: StatementKind,
        in_txn: bool,
    ) -> WireResult<WireOutcome> {
        if let Some(rejection) = property_graph_txn_rejection(&kind, in_txn) {
            return Err(user_err(rejection));
        }
        match kind {
            StatementKind::PropertyGraphDdlRequiresCatalogAdmission(_) => {
                self.run_property_graph_ddl(graph, sql).await
            }
            StatementKind::PropertyGraphPrivilegeRequiresCatalogAdmission(_) => {
                self.run_property_graph_privilege(graph, sql).await
            }
            StatementKind::GraphTableReadRequiresCatalogAdmission(query) => {
                let lowered = self.lower_graph_table_read(&query).await?;
                Ok(WireOutcome::Rows(self.run_read(graph, lowered).await?))
            }
            other => Err(user_err(format!(
                "statement kind {other:?} is not routable by the wire dispatcher"
            ))),
        }
    }

    /// `CREATE`/`ALTER`/`DROP PROPERTY GRAPH` over the durable catalog.
    async fn run_property_graph_ddl(&self, graph: &str, sql: &str) -> WireResult<WireOutcome> {
        let authority = self.carrier_authority()?;
        let tenant = authority.tenant_scope().to_string();
        let actor = authority.agent_id().to_string();
        let statement =
            medulla_sql_lang::sql::pgq::parse_property_graph_ddl(sql, &tenant).map_err(user_err)?;
        let (op, tag) = PropertyGraphTxnOp::from_statement(statement, &actor);
        let mut txn = TableTxn::new();
        txn.push(TxnOp::PropertyGraphDdl(op));
        self.commit_table_txn(graph, sql, txn).await?;
        Ok(WireOutcome::command(tag))
    }

    /// `GRANT|REVOKE SELECT ON PROPERTY GRAPH`, bound to the exact current
    /// object id before the ordinary SQL MutationBatch authorization/commit.
    async fn run_property_graph_privilege(
        &self,
        graph: &str,
        sql: &str,
    ) -> WireResult<WireOutcome> {
        let authority = self.carrier_authority()?;
        let tenant = authority.tenant_scope().to_string();
        let statement =
            medulla_sql_lang::sql::pgq::parse_property_graph_privilege(sql).map_err(user_err)?;
        let store = self.user_table_store().await?;
        let record = store
            .property_graph(&tenant, &statement.name)
            .map_err(user_err)?
            .ok_or_else(|| user_err(medulla_server_auth::sql_catalog_acl::ACCESS_DENIED))?;
        let (op, tag) =
            PropertyGraphTxnOp::from_privilege_statement(statement, tenant, record.object_id);
        let mut txn = TableTxn::new();
        txn.push(TxnOp::PropertyGraphDdl(op));
        self.commit_table_txn(graph, sql, txn).await?;
        Ok(WireOutcome::command(tag))
    }

    /// Resolve a `GRAPH_TABLE` read against the tenant property-graph catalog
    /// and lower it onto the relational SQL the ordinary read path runs.
    ///
    /// Resolution is authorized as the caller: `authorized_graph_table_sql`
    /// requires `Select` on every base relation the graph pins, and returns one
    /// indistinguishable denial for an absent graph, a foreign tenant, and a
    /// missing grant. This is the tenant-shared catalog, so a graph created
    /// over `Method::Sql` (whose catalog is per-principal) is not visible here.
    async fn lower_graph_table_read(
        &self,
        query: &medulla_sql_lang::sql::pgq::GraphTableQuery,
    ) -> WireResult<String> {
        let (authority, persist_dir) = self.catalog_authority().await?;
        let query = query.clone();
        medulla_kernel::kernel::dispatch_support::spawn_blocking(move || {
            medulla_server_auth::sql_catalog_acl::authorized_graph_table_sql(
                &authority,
                &persist_dir,
                &query,
            )
        })
        .await
        .map_err(|error| user_err(format!("SQL/PGQ catalog task failed: {error}")))?
        .map_err(user_err)
    }

    /// Route transaction-local table statements through the commit-free
    /// buffering leaf; all other statements continue through ordinary dispatch.
    async fn dispatch_buffered_or_kind(
        &self,
        graph: &str,
        sql: &str,
        kind: StatementKind,
        in_txn: bool,
    ) -> WireResult<WireOutcome> {
        if in_txn {
            if let Some(outcome) = self
                .try_buffer_transaction_table_statement(graph, sql, &kind)
                .await?
            {
                return Ok(outcome);
            }
        }
        self.dispatch_kind(graph, sql, kind, in_txn).await
    }

    /// `COMMIT` a wire transaction (CONCEPT:MEDULLA-KG.compute.kg-transaction-is-pinned).
    /// Graph-node and cross-modal operations commit through the graph
    /// MutationBatch kernel; user-table/catalog operations commit through the
    /// SQL MutationBatch kernel — two INDEPENDENT redb authorities. A
    /// transaction that mixes a CROSS-MODAL write with user-table ops is
    /// rejected before either commits (see the `has_table_ops && has_xmodal`
    /// guard below — that combination stays unimplemented). A transaction
    /// that mixes plain GRAPH-NODE ops with user-table ops is fully
    /// supported and atomic across the two stores (CONCEPT:MEDULLA-TXN.mixed-commit-intent — NE-004):
    /// [`Self::commit_mixed_txn`] commits them through a durable commit-intent
    /// record with idempotent crash recovery, never landing one durably
    /// without the other even across a process crash between the two commits.
    ///
    /// The mixed graph-node + user-table commit path of [`Self::run_commit`]
    /// (NE-004): a transaction that staged BOTH must land on both stores or
    /// neither, including across a crash between the two commits — routed
    /// through the durable commit-intent path instead of the plain sequential
    /// one.
    async fn commit_run_mixed_txn(
        &self,
        graph: Option<String>,
        node_ops: Vec<NodeOp>,
        table_txn: Option<TableTxn>,
    ) -> WireResult<WireOutcome> {
        let graph =
            graph.ok_or_else(|| user_err("transaction has node ops but no pinned graph"))?;
        let table_txn = table_txn
            .filter(|t| !t.ops.is_empty())
            .ok_or_else(|| user_err("internal error: has_table_ops without a table transaction"))?;
        self.commit_mixed_txn(&graph, node_ops, table_txn).await
    }

    /// The plain graph-node-only commit path of [`Self::run_commit`]: compile the
    /// buffered node ops into one authoritative batch and commit it. The commit
    /// kernel writes durable state before publishing RAM.
    async fn commit_run_node_ops(&self, graph: &str, node_ops: &[NodeOp]) -> WireResult<()> {
        let methods = Self::node_ops_to_methods(node_ops)?;
        let graph_isolation = *self.txn_isolation.lock();
        // A real open transaction — require the captured BEGIN-time version
        // rather than let a stale `None` silently defeat OCC (NE-071).
        let begin_version = self.require_txn_begin_version()?;
        self.commit_graph_methods_with_op(
            graph,
            GraphWrites::Statement(methods),
            self.request_operation_id()?,
            graph_isolation,
            begin_version,
            false,
        )
        .await
    }

    /// The aborted-txn arm of [`Self::run_commit`]: a COMMIT while the txn is
    /// aborted behaves as ROLLBACK (drop everything) — nothing is applied.
    fn run_commit_aborted_rollback(&self) -> Option<WireOutcome> {
        if !(self.in_txn() && self.txn_aborted()) {
            return None;
        }
        self.take_txn();
        #[cfg(feature = "query")]
        let _ = self.take_xmodal();
        Some(WireOutcome::TxnEnd { tag: "ROLLBACK" })
    }

    /// An aborted transaction (a statement inside it errored, CONCEPT:MEDULLA-KG.compute.kg-transaction-is-pinned) commits
    /// as a ROLLBACK — nothing is applied. A `COMMIT` with no open transaction is a
    /// no-op (Postgres-compatible).
    async fn run_commit(&self) -> WireResult<WireOutcome> {
        if let Some(outcome) = self.run_commit_aborted_rollback() {
            return Ok(outcome);
        }
        // The graph a txn was pinned to at BEGIN (node ops are scoped to it).
        let graph = self.txn_graph.lock().clone();
        // Drain the staged cross-modal write-set (CONCEPT:MEDULLA-KG.txn.isolation-ryow-begin-set) BEFORE the buffers.
        #[cfg(feature = "query")]
        let xmodal = self.take_xmodal();
        #[cfg(feature = "query")]
        let has_xmodal = !xmodal.is_empty();
        #[cfg(not(feature = "query"))]
        let has_xmodal = false;
        let (table_txn, node_ops) = self.take_txn();
        // Postgres-compatible no-op: COMMIT with no BEGIN.
        if table_txn.is_none() && node_ops.is_empty() && graph.is_none() && !has_xmodal {
            return Ok(WireOutcome::TxnEnd { tag: "COMMIT" });
        }

        let has_table_ops = table_txn
            .as_ref()
            .is_some_and(|transaction| !transaction.ops.is_empty());
        // Only the CROSS-MODAL + user-table combination is unimplemented: the
        // `has_xmodal` branch just below commits through the shared cross-modal
        // seam and returns before ever reaching the sequenced user-table commit
        // at the bottom of this function, so a staged `table_txn` would be
        // silently dropped. Plain graph-node ops + user-table ops are NOT
        // mutually exclusive — they are deliberately committed sequenced (see the
        // "ordinary mixed-store path" below), so this guard must not reject that
        // combination (it previously did, contradicting the sequencing code it
        // guards and the docs immediately below).
        run_commit_reject_mixed_xmodal(has_table_ops, has_xmodal)?;

        // ── MEDULLA-372 cross-modal COMMIT: when the txn staged any cross-modal modality
        // (vector / measurement / OWL / CONSTRUCT), hand the WHOLE txn — graph nodes
        // PLUS every cross-modal modality — to the SHARED RPC cross-modal commit so all
        // land atomically in ONE redb WriteTransaction (the SAME seam the RPC
        // TxnAddEmbedding/TxnAxiom/TxnConstruct path commits through). The user-table
        // ops (which the graph cross-modal commit does not cover) are then committed
        // sequenced, exactly like the ordinary mixed-store path. ──
        #[cfg(feature = "query")]
        if has_xmodal {
            return self
                .commit_xmodal_txn(graph.clone(), &node_ops, xmodal)
                .await;
        }

        let has_node_ops = !node_ops.is_empty();
        // NE-004: a transaction that staged BOTH graph-node ops AND user-table
        // ops must land on both stores or neither, including across a crash
        // between the two commits — route it through the durable
        // commit-intent path instead of the plain sequential one below.
        if has_node_ops && has_table_ops {
            return self
                .commit_run_mixed_txn(graph.clone(), node_ops, table_txn)
                .await;
        }

        // Graph store, then SQL catalog/table store — each independently, since
        // NE-004's mixed-commit-intent path above already handled the case where
        // both are present together.
        self.commit_run_sequential(graph, node_ops, has_node_ops, table_txn)
            .await
    }

    /// The tail of [`Self::run_commit`]'s ordinary (non-mixed) sequential path:
    /// commit buffered graph-node ops (if any) — the commit kernel writes durable
    /// state before publishing RAM — then buffered user-table ops (if any), which
    /// share one native redb transaction for rows, result, OCC/fence, idempotency,
    /// and outbox.
    async fn commit_run_sequential(
        &self,
        graph: Option<String>,
        node_ops: Vec<NodeOp>,
        has_node_ops: bool,
        table_txn: Option<TableTxn>,
    ) -> WireResult<WireOutcome> {
        if has_node_ops {
            let graph = graph
                .clone()
                .ok_or_else(|| user_err("transaction has node ops but no pinned graph"))?;
            self.commit_run_node_ops(&graph, &node_ops).await?;
        }
        if let Some(txn) = table_txn.filter(|transaction| !transaction.ops.is_empty()) {
            let graph = graph.unwrap_or_else(|| self.current_graph());
            self.commit_table_txn(&graph, "transaction", txn).await?;
        }
        Ok(WireOutcome::TxnEnd { tag: "COMMIT" })
    }

    /// MEDULLA-372 cross-modal COMMIT (the `has_xmodal` arm of [`Self::run_commit`]): when
    /// the txn staged any cross-modal modality (vector / measurement / OWL /
    /// CONSTRUCT), hand the WHOLE txn — graph nodes PLUS every cross-modal modality —
    /// to the SHARED RPC cross-modal commit so all land atomically in ONE redb
    /// `WriteTransaction` (the SAME seam the RPC TxnAddEmbedding/TxnAxiom/TxnConstruct
    /// path commits through). The user-table ops (which this does not cover) are then
    /// committed sequenced back in `run_commit`, exactly like the ordinary
    /// mixed-store path.
    #[cfg(feature = "query")]
    async fn commit_xmodal_txn(
        &self,
        graph: Option<String>,
        node_ops: &[NodeOp],
        xmodal: XmodalStaged,
    ) -> WireResult<WireOutcome> {
        let graph = graph.ok_or_else(|| user_err("cross-modal transaction has no pinned graph"))?;
        // `new_txn_state` resolves the pinned graph's core (surfacing a not-found).
        let mixed_isolation = *self.txn_isolation.lock();
        // This is a REAL open transaction (has staged cross-modal writes) — require
        // the captured BEGIN-time version rather than let a stale `None` silently
        // defeat OCC (NE-071).
        let mixed_begin_version = self.require_txn_begin_version()?;
        let mut ts = self
            .new_txn_state(&graph, mixed_isolation, mixed_begin_version)
            .await?;
        ts.write_set = Self::node_ops_to_methods(node_ops)?;
        ts.vectors = xmodal.vectors;
        #[cfg(feature = "tsdb")]
        {
            ts.measurements = xmodal
                .measurements
                .into_iter()
                .map(|measurement| self.scope_measurement(&graph, measurement))
                .collect::<WireResult<Vec<_>>>()?;
        }
        #[cfg(not(feature = "tsdb"))]
        if !xmodal.measurements.is_empty() {
            return Err(user_err(
                "time-series transaction requires the tsdb feature",
            ));
        }
        ts.axioms = xmodal.owl_methods;
        self.commit_txn_state(ts).await?;
        Ok(WireOutcome::TxnEnd { tag: "COMMIT" })
    }

    /// The `node_id` a buffered graph-node method targets (CONCEPT:MEDULLA-TXN.mixed-commit-intent — NE-004
    /// compensation). `Self::node_ops_to_methods` only ever produces `AddNode`
    /// / `CompareAndSetNodeFields` / `RemoveNode`, so those are the only
    /// variants this needs to recognize.
    fn method_node_id(method: &medulla_protocol_types::protocol::Method) -> Option<&str> {
        match method {
            medulla_protocol_types::protocol::Method::AddNode { node_id, .. }
            | medulla_protocol_types::protocol::Method::CompareAndSetNodeFields {
                node_id, ..
            }
            | medulla_protocol_types::protocol::Method::RemoveNode { node_id } => {
                Some(node_id.as_str())
            }
            _ => None,
        }
    }

    /// Snapshot the pre-txn durable state of every node `methods` targets, and
    /// build the inverse write that restores it (CONCEPT:MEDULLA-TXN.mixed-commit-intent — NE-004). MUST be called
    /// BEFORE the graph side commits, so it always sees the true
    /// pre-transaction image (a node present becomes an `AddNode` full
    /// overwrite restoring its EXACT prior property blob; a node absent
    /// becomes a `RemoveNode`). Only the FIRST (pre-txn) state per distinct
    /// node id is kept — a node touched by more than one buffered op in this
    /// txn only needs ONE restore step, order-independent across ids.
    pub async fn compensating_methods(
        &self,
        graph: &str,
        methods: &[medulla_protocol_types::protocol::Method],
    ) -> WireResult<Vec<medulla_protocol_types::protocol::Method>> {
        let core = self.graph_core(graph).await?;
        let mut seen = std::collections::HashSet::new();
        let mut compensating = Vec::new();
        for method in methods {
            let Some(node_id) = Self::method_node_id(method) else {
                continue;
            };
            if !seen.insert(node_id.to_string()) {
                continue;
            }
            match core.get_node_properties(node_id) {
                Some(bytes) => {
                    compensating.push(medulla_protocol_types::protocol::Method::AddNode {
                        node_id: node_id.to_string(),
                        properties_msgpack: bytes,
                    })
                }
                None => compensating.push(medulla_protocol_types::protocol::Method::RemoveNode {
                    node_id: node_id.to_string(),
                }),
            }
        }
        Ok(compensating)
    }

    /// Commit a transaction that staged BOTH graph-node ops AND user-table ops
    /// (CONCEPT:MEDULLA-TXN.mixed-commit-intent — NE-004). Graph and user tables live in two INDEPENDENT redb
    /// databases — a separate redb file per owner for tables (see
    /// `medulla_server::sql_tables`'s module doc; that per-owner catalog
    /// layout is a file this track does not own, and folding the two stores
    /// under one shared redb environment would mean changing it) — so a
    /// single shared `WriteTransaction` (option (a)) is not available here.
    /// Instead:
    ///
    ///   1. Snapshots the CURRENT durable state of every node the graph side
    ///      touches into `compensating_methods` — the exact inverse write.
    ///   2. Writes a durable, fsynced commit-intent record BEFORE either side
    ///      commits ([`medulla_server::api::query_txn::txn_intent::write_intent`]).
    ///   3. Commits the graph side, then the table side, both keyed by the
    ///      intent's own `operation_id` so either is idempotently replay-safe
    ///      (the SAME coordinator/idempotency keys `commit_cross_modal_txn` /
    ///      `TableStore::commit_txn_batch` already dedupe commits on).
    ///   4. On full success, deletes the intent — nothing left to recover.
    ///   5. On a CLEAN (non-crash) first-attempt table-commit rejection,
    ///      synchronously COMPENSATES (undoes the already-committed graph
    ///      write) before returning the error, so the caller observes ZERO
    ///      graph writes applied. A durable same-key table replay conflict is
    ///      returned without compensation because its graph phase may already
    ///      be the successful original commit.
    ///   6. On a CRASH between the two commits, the intent survives on disk;
    ///      the next `WireSession::recover_owner_intents_once` on this owner
    ///      resolves it the SAME way (steps 3-5) — self-healing, no torn
    ///      state, without needing the process to "restart" in any special
    ///      way — the very next statement this owner runs (on ANY
    ///      connection, including a freshly reconnected one after a real
    ///      process restart) triggers it.
    async fn commit_mixed_txn(
        &self,
        graph: &str,
        node_ops: Vec<NodeOp>,
        table_txn: TableTxn,
    ) -> WireResult<WireOutcome> {
        medulla_server_auth::sql_catalog_acl::require_source_authority().map_err(user_err)?;
        let methods = Self::node_ops_to_methods(&node_ops)?;
        let isolation = *self.txn_isolation.lock();
        // A real open transaction (mixed graph+table) — require the captured
        // BEGIN-time version rather than let a stale `None` silently defeat
        // OCC (NE-071).
        let begin_version = self.require_txn_begin_version()?;
        // MUST run before either commit: it reads the durable pre-txn state.
        let compensating = self.compensating_methods(graph, &methods).await?;
        let table_steps = std::mem::take(&mut *self.txn_replay_log.lock());
        let operation_id = self.request_operation_id()?;
        let intent = medulla_server_ops::api::query_txn::txn_intent::CommitIntent::new(
            graph.to_string(),
            operation_id,
            methods,
            compensating,
            table_steps,
            medulla_server_api::txn::now_ms(),
        );
        let authority = self.carrier_authority()?;
        let persist_dir_buf = self.state.read().await.persist_dir.clone();
        let persist_dir_buf = persist_dir_buf.ok_or_else(|| {
            user_err("mixed graph+table transactions require the configured persistence directory")
        })?;
        let persist_dir = std::path::Path::new(&persist_dir_buf);
        medulla_server_ops::api::query_txn::txn_intent::write_intent(
            &authority,
            persist_dir,
            &intent,
        )
        .map_err(user_err)?;
        // The live path already HAS the real, already-buffered `TableTxn` —
        // commit it directly rather than re-deriving it from the replay log
        // (that reconstruction is for RECOVERY, which has no live `TableTxn`
        // to work from).
        self.resolve_commit_intent(
            &authority,
            persist_dir,
            intent,
            isolation,
            begin_version,
            Some(table_txn),
        )
        .await?;
        Ok(WireOutcome::TxnEnd { tag: "COMMIT" })
    }

    /// Resolve one commit-intent to completion: replay the graph side
    /// (idempotent), then the table side (idempotent). On full success the
    /// intent is deleted. On a genuine first-attempt table-commit rejection,
    /// synchronously compensates the graph side (restores its pre-txn state)
    /// under a DETERMINISTIC child operation id, then deletes the intent and
    /// returns the ORIGINAL table error. A durable same-key table replay
    /// conflict returns without compensation because the graph phase may be
    /// the already-successful original commit. Used by BOTH the live
    /// synchronous COMMIT path ([`Self::commit_mixed_txn`]) and the lazy
    /// crash-recovery sweep ([`Self::recover_owner_intents_once`]), with
    /// recovery retaining uncertain graph errors for a later retry.
    async fn resolve_commit_intent(
        &self,
        authority: &CarrierAuthority,
        persist_dir: &Path,
        intent: medulla_server_ops::api::query_txn::txn_intent::CommitIntent,
        isolation: medulla_server_api::txn::IsolationLevel,
        begin_version: TxnBeginVersion,
        live_table_txn: Option<TableTxn>,
    ) -> WireResult<()> {
        let operation_id = intent.operation_id();
        let recovering = live_table_txn.is_none();
        // One worker at a time: the statement itself, another connection of its owner, or the
        // engine (MEDULLA-DURABLE-KERNEL-R034.2).
        let _worker = lock_commit_intent(operation_id).await;
        if recovering
            && !medulla_server_ops::api::query_txn::txn_intent::is_open(
                authority,
                persist_dir,
                operation_id,
            )
        {
            return Ok(());
        }
        let table_operation = intent.table_operation_descriptor().map_err(user_err)?;
        let forward = match recovering {
            true => GraphWrites::Recorded(intent.forward_methods.clone()),
            false => GraphWrites::Statement(intent.forward_methods.clone()),
        };
        // Phase 1: graph side. Idempotent — a crash-recovery replay of an
        // ALREADY-applied write is a safe no-op (same coordinator key).
        if let Err(e) = self
            .commit_graph_methods_with_op(
                &intent.graph,
                forward,
                operation_id,
                isolation,
                begin_version,
                false,
            )
            .await
        {
            // A live first attempt can discard its intent on a clean graph
            // rejection. Recovery has no proof that an error occurred before
            // the graph's durable commit boundary, so keep the intent for the
            // next sweep and retry the exact recipe instead of losing repair
            // state after an uncertain access/transient failure.
            if !recovering {
                let _ = medulla_server_ops::api::query_txn::txn_intent::delete_intent(
                    authority,
                    persist_dir,
                    operation_id,
                );
            }
            return Err(e);
        }
        // Phase 2: table side. Idempotent — same reasoning, keyed the same
        // way. The live caller already has the real buffered `TableTxn`
        // (`live_table_txn`); a recovery sweep does not, and rebuilds an
        // equivalent one by replaying `intent.table_steps`.
        let table_result = match live_table_txn {
            Some(table_txn) => {
                self.commit_table_txn_with_op(
                    &intent.graph,
                    &table_operation,
                    table_txn,
                    operation_id,
                    false,
                )
                .await
            }
            None => self.replay_table_steps_and_commit(&intent).await,
        };
        match table_result {
            Ok(_) => {
                let _ = medulla_server_ops::api::query_txn::txn_intent::delete_intent(
                    authority,
                    persist_dir,
                    operation_id,
                );
                Ok(())
            }
            Err(table_err) => {
                if is_durable_sql_replay_conflict(&table_err) {
                    // The graph phase was an exact replay, but the table
                    // receipt proves that this operation key belongs to a
                    // different durable table payload/owner. Do not run the
                    // compensating graph write: it would undo the already
                    // successful original mixed commit. This newly-created
                    // conflicting intent has no repair work of its own.
                    let _ = medulla_server_ops::api::query_txn::txn_intent::delete_intent(
                        authority,
                        persist_dir,
                        operation_id,
                    );
                    return Err(table_err);
                }
                // The physical SQL receipt already committed, but its ACL
                // owner repair did not. Keep the durable intent: deleting it
                // here would turn a recoverable cross-redb interruption into
                // a permanently unowned table.
                require_owner_repair_complete(&table_err)?;
                let compensate_id = intent.compensation_operation_id();
                if let Err(comp_err) = self
                    .commit_graph_methods_with_op(
                        &intent.graph,
                        GraphWrites::Recorded(intent.compensating_methods.clone()),
                        compensate_id,
                        medulla_server_api::txn::IsolationLevel::Snapshot,
                        // A synthetic, internally-generated UNDO write restoring
                        // exactly the pre-txn state snapshotted by
                        // `compensating_methods` — there is no client-visible
                        // BEGIN to protect; the current version is the only
                        // correct baseline (NE-071).
                        TxnBeginVersion::Autocommit,
                        false,
                    )
                    .await
                {
                    // Could not undo an already-applied graph write. Leave the
                    // intent file in place — the NEXT recovery sweep (this
                    // connection's next statement, or another connection for
                    // the same owner) retries this exact resolution, keeping
                    // the failure loudly visible instead of silently eating a
                    // torn state.
                    return Err(user_err(format!(
                        "table commit failed ({table_err}) and undoing the graph write ALSO \
                         failed ({comp_err}); the transaction remains unresolved and will be \
                         retried"
                    )));
                }
                let _ = medulla_server_ops::api::query_txn::txn_intent::delete_intent(
                    authority,
                    persist_dir,
                    operation_id,
                );
                Err(table_err)
            }
        }
    }

    /// Rebuild the table-side `TableTxn` by replaying `intent.table_steps`
    /// through the ordinary buffering dispatch, into an ISOLATED scratch
    /// buffer — never this connection's own live `self.txn` (which, at every
    /// call site, is already empty: the live COMMIT path drained it via
    /// `take_txn()` before building the intent, and a recovering session
    /// never opened a txn of its own) — then commits it under the intent's
    /// `operation_id`.
    pub async fn replay_table_steps_and_commit(
        &self,
        intent: &medulla_server_ops::api::query_txn::txn_intent::CommitIntent,
    ) -> WireResult<usize> {
        let saved = self.txn.lock().take();
        *self.txn.lock() = Some(TableTxn::new());
        let replay_result = self
            .replay_table_steps(&intent.graph, &intent.table_steps)
            .await;
        let rebuilt = self.txn.lock().take();
        *self.txn.lock() = saved;
        replay_result?;
        let rebuilt = rebuilt.unwrap_or_default();
        let operation = intent.table_operation_descriptor().map_err(user_err)?;
        self.commit_table_txn_with_op(
            &intent.graph,
            &operation,
            rebuilt,
            intent.operation_id(),
            false,
        )
        .await
    }

    /// Replay one recorded table-side step (CONCEPT:MEDULLA-TXN.mixed-commit-intent — NE-004) into the scratch `self.txn`
    /// buffer `replay_table_steps_and_commit` set up. A `Sql` step re-runs the
    /// original literal statement through the commit-free table-buffering leaf
    /// (re-deriving the exact same `TxnOp` without entering dispatch or creating
    /// another intent); a `CopyRows` step re-applies the decoded batch directly
    /// (a `COPY` has no equivalent SQL text to re-parse).
    pub async fn replay_table_steps(
        &self,
        graph: &str,
        steps: &[medulla_server_ops::api::query_txn::txn_intent::ReplayStep],
    ) -> WireResult<()> {
        for step in steps {
            self.replay_table_step(graph, step).await?;
        }
        Ok(())
    }

    async fn replay_table_step(
        &self,
        graph: &str,
        step: &medulla_server_ops::api::query_txn::txn_intent::ReplayStep,
    ) -> WireResult<()> {
        match step {
            medulla_server_ops::api::query_txn::txn_intent::ReplayStep::Sql(sql) => {
                let kind = medulla_sql_lang::sql::classify::classify(sql).map_err(user_err)?;
                self.try_buffer_transaction_table_statement(graph, sql, &kind)
                    .await?
                    .map(|_| ())
                    .ok_or_else(|| {
                        user_err("durable SQL replay step is not a table transaction operation")
                    })
            }
            medulla_server_ops::api::query_txn::txn_intent::ReplayStep::CopyRows {
                table,
                columns,
                rows,
            } => {
                self.buffer(TxnOp::Insert {
                    table: table.clone(),
                    col_order: columns.clone(),
                    rows: rows.clone(),
                });
                Ok(())
            }
        }
    }

    /// Lazily sweep this connection's owner directory for a leftover
    /// commit-intent left by a crash (CONCEPT:MEDULLA-TXN.mixed-commit-intent — NE-004 crash recovery), resolving each
    /// exactly like a live synchronous table-commit rejection would. Runs at
    /// most once per connection (cheap after the first call: a
    /// directory-listing miss when there is nothing to recover).
    async fn recover_owner_intents_once(&self) -> WireResult<()> {
        medulla_server_auth::sql_catalog_acl::require_source_authority().map_err(user_err)?;
        if self
            .recovered_intents
            .swap(true, std::sync::atomic::Ordering::AcqRel)
        {
            return Ok(());
        }
        // Clone the verified carrier inside its own scope. A `parking_lot`
        // guard is not `Send`; spelling the clone directly in the `let-else`
        // scrutinee lets the temporary live across the later state-read await,
        // which makes the `SqlExecutor::execute` future non-Send even though
        // recovery needs only the owned authority value.
        let authority = { self.authority.lock().clone() };
        let Some(authority) = authority else {
            // Not yet authenticated: nothing owned to check yet. Un-latch so
            // the FIRST call after authentication still sweeps.
            self.recovered_intents
                .store(false, std::sync::atomic::Ordering::Release);
            return Ok(());
        };
        let persist_dir_buf = self.state.read().await.persist_dir.clone();
        let Some(persist_dir_buf) = persist_dir_buf else {
            return Ok(());
        };
        let persist_dir = std::path::Path::new(&persist_dir_buf);
        for intent in
            medulla_server_ops::api::query_txn::txn_intent::list_intents(&authority, persist_dir)
        {
            // Recovery is completing (or undoing) an ALREADY-decided
            // transaction, not evaluating a fresh one — there is no NEW read
            // to protect, so `Snapshot` (no predicate re-check) is correct
            // here regardless of the crashed transaction's own isolation.
            // Likewise there is no LIVE client-visible BEGIN left to protect
            // (the original session is gone, possibly crashed) — the current
            // version is the correct baseline for this idempotent replay
            // (NE-071).
            if let Err(error) = self
                .resolve_commit_intent(
                    &authority,
                    persist_dir,
                    intent,
                    medulla_server_api::txn::IsolationLevel::Snapshot,
                    TxnBeginVersion::Autocommit,
                    None,
                )
                .await
            {
                self.recovered_intents
                    .store(false, std::sync::atomic::Ordering::Release);
                return Err(error);
            }
        }
        Ok(())
    }

    /// `COPY <table> [(cols…)] FROM STDIN` (CONCEPT:MEDULLA-KG.query.register-each-user-table): resolve the target schema,
    /// stash the copy state, and return a copy-in outcome so the wire streams rows.
    ///
    /// CONCEPT:NE-046 (MEDULLA-WIRE-CATALOG) — a COPY loads rows, so it is authorized for
    /// [`medulla_server::sql_catalog_acl::SqlPrivilege::Insert`] on `plan.table`
    /// through the SAME authorized-open path `run_insert_table` uses, HERE (before
    /// copy-in mode even begins) rather than only at the eventual
    /// `commit_copy_rows` → `commit_table_txn_with_op` commit. A denied/nonexistent
    /// table is reported with the SAME generic denial either way (never the old
    /// existence-leaking "table `X` does not exist"), and `on_copy_done`'s later
    /// schema re-fetch (`src/server/pgwire/mod.rs`, outside this track's owned
    /// files) is reachable only once this check has already passed for this
    /// connection.
    async fn start_copy(&self, plan: CopyPlan) -> WireResult<WireOutcome> {
        let (authority, persist_dir) = self.catalog_authority().await?;
        let table = plan.table.clone();
        let schema = medulla_kernel::kernel::dispatch_support::spawn_blocking(move || {
            medulla_server_auth::sql_catalog_acl::open_authorized_table(
                &authority,
                &persist_dir,
                &table,
                medulla_server_auth::sql_catalog_acl::SqlPrivilege::Insert,
            )
            .and_then(|authorized| authorized.schema())
        })
        .await
        .map_err(|e| user_err(format!("copy schema task failed: {e}")))?
        .map_err(user_err)?;
        // Resolve the insert column list: the COPY column list, or all columns in order.
        let columns: Vec<String> = if plan.columns.is_empty() {
            schema.columns().iter().map(|c| c.name.clone()).collect()
        } else {
            plan.columns.clone()
        };
        let ncols = columns.len();
        // pg copy format code: 0 = text/csv, 1 = binary.
        let fmt_code: i8 = if plan.format == CopyFormat::Binary {
            1
        } else {
            0
        };
        *self.copy.lock() = Some(CopyState {
            table: plan.table,
            columns,
            format: plan.format,
            delimiter: plan.delimiter,
            header: plan.header,
            buf: Vec::new(),
        });
        Ok(WireOutcome::CopyIn {
            format_code: fmt_code,
            num_columns: ncols,
        })
    }

    /// `COPY <table> [(cols)] TO STDOUT` (MEDULLA-ENGINE-PARITY-R006.1). The rows
    /// come from `SELECT <cols> FROM <table>` through [`Self::run_read`], so the
    /// caller's ACL and masking apply exactly as they do to a plain `SELECT`.
    async fn run_copy_out(&self, graph: &str, plan: CopyPlan) -> WireResult<WireOutcome> {
        let quote = |name: &str| format!("\"{}\"", name.replace('\"', "\"\""));
        let projection = if plan.columns.is_empty() {
            "*".to_string()
        } else {
            plan.columns
                .iter()
                .map(|c| quote(c))
                .collect::<Vec<_>>()
                .join(", ")
        };
        let select = format!("SELECT {projection} FROM {}", quote(&plan.table));
        let result = self.run_read(graph, select).await?;
        let names: Vec<&str> = result.columns.iter().map(|c| c.name.as_str()).collect();
        let lines = copy_out::encode(&plan, &names, &result.rows);
        Ok(WireOutcome::CopyOut {
            format_code: 0,
            num_columns: names.len(),
            lines,
        })
    }

    /// `CREATE TABLE` (CONCEPT:MEDULLA-KG.query.register-user-tables-alongside): record the schema in the durable redb table
    /// catalog. The whole DDL commits (commit-before-ack) before the tag is returned.
    async fn run_create_table(
        &self,
        graph: &str,
        sql: &str,
        plan: CreateTablePlan,
    ) -> WireResult<WireOutcome> {
        let columns = to_store_columns(&plan.columns)?;
        let mut txn = TableTxn::new();
        txn.push(TxnOp::CreateTable {
            schema: TableSchema::new(plan.name, columns).with_constraints(plan.constraints),
            if_not_exists: plan.if_not_exists,
        });
        self.commit_table_txn(graph, sql, txn).await?;
        Ok(WireOutcome::command("CREATE TABLE"))
    }

    /// `DROP TABLE` (CONCEPT:MEDULLA-KG.query.register-user-tables-alongside): remove the catalog entry + every row.
    async fn run_drop_table(
        &self,
        graph: &str,
        sql: &str,
        plan: DropTablePlan,
    ) -> WireResult<WireOutcome> {
        let mut txn = TableTxn::new();
        txn.push(TxnOp::DropTable {
            name: plan.name,
            if_exists: plan.if_exists,
        });
        self.commit_table_txn(graph, sql, txn).await?;
        Ok(WireOutcome::command("DROP TABLE"))
    }

    /// CONCEPT:MEDULLA-KG.query.create-drop-view — `CREATE [OR REPLACE] VIEW name AS SELECT …`: persist the view
    /// text in the durable view catalog (commit-before-ack); `build_ctx` expands it on read.
    async fn run_create_view(
        &self,
        graph: &str,
        sql: &str,
        plan: CreateViewPlan,
    ) -> WireResult<WireOutcome> {
        let mut txn = TableTxn::new();
        txn.push(TxnOp::CreateView {
            name: plan.name,
            select_sql: plan.select_sql,
            or_replace: plan.or_replace,
        });
        self.commit_table_txn(graph, sql, txn).await?;
        Ok(WireOutcome::command("CREATE VIEW"))
    }

    /// CONCEPT:MEDULLA-KG.query.create-drop-view — `DROP VIEW [IF EXISTS] name`.
    async fn run_drop_view(
        &self,
        graph: &str,
        sql: &str,
        plan: DropViewPlan,
    ) -> WireResult<WireOutcome> {
        let mut txn = TableTxn::new();
        txn.push(TxnOp::DropView {
            name: plan.name,
            if_exists: plan.if_exists,
        });
        self.commit_table_txn(graph, sql, txn).await?;
        Ok(WireOutcome::command("DROP VIEW"))
    }

    /// CONCEPT:MEDULLA-KG.query.create-drop-extension-over — `CREATE EXTENSION [IF NOT EXISTS] name`: record the enablement
    /// in the durable extension catalog (commit-before-ack) so a client's setup script
    /// proceeds; the extension's concrete surface lands in its own later item.
    async fn run_create_extension(
        &self,
        graph: &str,
        sql: &str,
        name: String,
        if_not_exists: bool,
    ) -> WireResult<WireOutcome> {
        let mut txn = TableTxn::new();
        txn.push(TxnOp::CreateExtension {
            name,
            if_not_exists,
        });
        self.commit_table_txn(graph, sql, txn).await?;
        Ok(WireOutcome::command("CREATE EXTENSION"))
    }

    /// MEDULLA-ENGINE-PARITY-R013.2 — `CREATE SEQUENCE [IF NOT EXISTS] name …`.
    async fn run_create_sequence(
        &self,
        graph: &str,
        sql: &str,
        def: medulla_tables::sequence::Sequence,
        if_not_exists: bool,
    ) -> WireResult<WireOutcome> {
        let mut txn = TableTxn::new();
        txn.push(TxnOp::CreateSequence { def, if_not_exists });
        self.commit_table_txn(graph, sql, txn).await?;
        Ok(WireOutcome::command("CREATE SEQUENCE"))
    }

    /// MEDULLA-ENGINE-PARITY-R013.2 — `DROP SEQUENCE [IF EXISTS] name`.
    async fn run_drop_sequence(
        &self,
        graph: &str,
        sql: &str,
        name: String,
        if_exists: bool,
    ) -> WireResult<WireOutcome> {
        let mut txn = TableTxn::new();
        txn.push(TxnOp::DropSequence { name, if_exists });
        self.commit_table_txn(graph, sql, txn).await?;
        Ok(WireOutcome::command("DROP SEQUENCE"))
    }

    /// MEDULLA-ENGINE-PARITY-R012.2 — `CREATE TRIGGER name … EXECUTE MACHINE id`.
    /// The machine is read from the statechart store; an unknown id refuses
    /// `TRIGGER_MACHINE_INVALID` before anything is written.
    async fn run_create_trigger(
        &self,
        graph: &str,
        sql: &str,
        plan: medulla_sql_lang::sql::trigger_ddl::CreateTriggerPlan,
    ) -> WireResult<WireOutcome> {
        let (_, persist_dir) = self.catalog_authority().await?;
        let spec = medulla_table_store::tables::resolve_trigger_spec(
            &persist_dir,
            &plan.table,
            &plan.name,
            plan.timing,
            plan.events,
            &plan.machine_id,
        )
        .map_err(user_err)?;
        let mut txn = TableTxn::new();
        txn.push(TxnOp::CreateTrigger { spec });
        self.commit_table_txn(graph, sql, txn).await?;
        Ok(WireOutcome::command("CREATE TRIGGER"))
    }

    /// MEDULLA-ENGINE-PARITY-R012.2 — `DROP TRIGGER name ON table`.
    async fn run_drop_trigger(
        &self,
        graph: &str,
        sql: &str,
        table: String,
        name: String,
    ) -> WireResult<WireOutcome> {
        let mut txn = TableTxn::new();
        txn.push(TxnOp::DropTrigger { table, name });
        self.commit_table_txn(graph, sql, txn).await?;
        Ok(WireOutcome::command("DROP TRIGGER"))
    }

    /// CONCEPT:MEDULLA-KG.query.create-drop-extension-over — `DROP EXTENSION [IF EXISTS] name`.
    async fn run_drop_extension(
        &self,
        graph: &str,
        sql: &str,
        name: String,
        if_exists: bool,
    ) -> WireResult<WireOutcome> {
        let mut txn = TableTxn::new();
        txn.push(TxnOp::DropExtension { name, if_exists });
        self.commit_table_txn(graph, sql, txn).await?;
        Ok(WireOutcome::command("DROP EXTENSION"))
    }

    /// CONCEPT:MEDULLA-KG.query.create-drop-function — `CREATE [OR REPLACE] FUNCTION … LANGUAGE sql`: persist the SQL
    /// stored function in the durable function catalog (commit-before-ack). A later
    /// `SELECT fn(args)` / `FROM fn(args)` expands it during the read path.
    async fn run_create_function(
        &self,
        graph: &str,
        sql: &str,
        plan: CreateFunctionPlan,
    ) -> WireResult<WireOutcome> {
        let mut txn = TableTxn::new();
        txn.push(TxnOp::CreateFunction {
            function: plan.func,
            or_replace: plan.or_replace,
        });
        self.commit_table_txn(graph, sql, txn).await?;
        Ok(WireOutcome::command("CREATE FUNCTION"))
    }

    /// CONCEPT:MEDULLA-KG.query.create-drop-function — `DROP FUNCTION [IF EXISTS] name`.
    async fn run_drop_function(
        &self,
        graph: &str,
        sql: &str,
        plan: DropFunctionPlan,
    ) -> WireResult<WireOutcome> {
        let mut txn = TableTxn::new();
        txn.push(TxnOp::DropFunction {
            name: plan.name,
            if_exists: plan.if_exists,
        });
        self.commit_table_txn(graph, sql, txn).await?;
        Ok(WireOutcome::command("DROP FUNCTION"))
    }

    /// CONCEPT:MEDULLA-KG.query.real-ann-top-k — persist a pgvector ANN index definition
    /// through the authoritative SQL MutationBatch kernel before acknowledging it.
    async fn run_create_ann_index(
        &self,
        graph: &str,
        sql: &str,
        plan: AnnIndexPlan,
    ) -> WireResult<WireOutcome> {
        let mut txn = TableTxn::new();
        txn.push(TxnOp::IndexCatalog(IndexCatalogTxnOp::PutAnnIndex { plan }));
        self.commit_table_txn(graph, sql, txn).await?;
        Ok(WireOutcome::command("CREATE INDEX"))
    }

    /// `CREATE [UNIQUE] INDEX` over ordinary columns
    /// (MEDULLA-ENGINE-PARITY-R010.2), through the same authorized catalog
    /// transaction as the ANN registration.
    async fn run_create_index(
        &self,
        graph: &str,
        sql: &str,
        plan: IndexPlan,
    ) -> WireResult<WireOutcome> {
        let mut txn = TableTxn::new();
        txn.push(TxnOp::IndexCatalog(IndexCatalogTxnOp::PutSecondaryIndex {
            plan,
        }));
        self.commit_table_txn(graph, sql, txn).await?;
        Ok(WireOutcome::command("CREATE INDEX"))
    }

    /// `DROP INDEX [IF EXISTS] name` (EH-352): resolve the index to its table,
    /// then drop it through the same authorized catalog transaction as CREATE.
    async fn run_drop_index(
        &self,
        graph: &str,
        sql: &str,
        name: String,
        if_exists: bool,
    ) -> WireResult<WireOutcome> {
        let (authority, persist_dir) = self.catalog_authority().await?;
        let visible = medulla_server_auth::sql_catalog_acl::alterable_index_table(
            &authority,
            &persist_dir,
            &name,
        );
        let Some(table) = visible.map_err(user_err)? else {
            if if_exists {
                return Ok(WireOutcome::command("DROP INDEX"));
            }
            return Err(user_err(format!("index `{name}` does not exist")));
        };
        let mut txn = TableTxn::new();
        txn.push(TxnOp::IndexCatalog(IndexCatalogTxnOp::DropIndex {
            table,
            name,
        }));
        self.commit_table_txn(graph, sql, txn).await?;
        Ok(WireOutcome::command("DROP INDEX"))
    }

    /// CONCEPT:MEDULLA-KG.query.continuous-aggregate-lowering — persist native
    /// hypertable metadata after validating the table and timestamp column.
    async fn run_create_hypertable(
        &self,
        graph: &str,
        sql: &str,
        plan: HypertablePlan,
    ) -> WireResult<WireOutcome> {
        let text = format!("public.{}", plan.table);
        let mut txn = TableTxn::new();
        txn.push(TxnOp::IndexCatalog(IndexCatalogTxnOp::PutHypertable {
            plan,
        }));
        self.commit_table_txn(graph, sql, txn).await?;
        Ok(WireOutcome::Rows(single_text_result(
            "create_hypertable",
            &text,
        )))
    }

    /// CONCEPT:MEDULLA-KG.query.continuous-aggregate-lowering — lower a continuous
    /// aggregate onto the authoritative durable view catalog.
    async fn run_create_continuous_aggregate(
        &self,
        graph: &str,
        sql: &str,
        plan: ContinuousAggPlan,
    ) -> WireResult<WireOutcome> {
        let mut txn = TableTxn::new();
        txn.push(TxnOp::CreateView {
            name: plan.name,
            select_sql: plan.select_sql,
            or_replace: true,
        });
        self.commit_table_txn(graph, sql, txn).await?;
        Ok(WireOutcome::command("CREATE MATERIALIZED VIEW"))
    }

    /// A scalar cell coerced to the string node-id form the engine stores.
    fn cell_to_node_id(v: &serde_json::Value) -> WireResult<String> {
        match v {
            serde_json::Value::String(s) => Ok(s.clone()),
            serde_json::Value::Number(n) => Ok(n.to_string()),
            serde_json::Value::Bool(b) => Ok(b.to_string()),
            serde_json::Value::Null => Err(user_err("resolved a NULL `id` for a node write")),
            other => Err(user_err(format!("`id` must be a scalar, got {other}"))),
        }
    }

    /// One row of [`Self::run_insert_nodes_select`]'s SELECT result → either a new
    /// node (`AddNode`) or, under `ON CONFLICT DO UPDATE`, a field patch
    /// (`CompareAndSetNodeFields`) — applied to the overlay `view` immediately (so a
    /// later row in the same batch sees it) — plus the RETURNING projection when
    /// requested. `Ok(None)` is `ON CONFLICT DO NOTHING` on an already-present node:
    /// skip, no method, no RETURNING row.
    #[allow(clippy::type_complexity, clippy::too_many_arguments)]
    fn insert_nodes_select_row(
        row: &[serde_json::Value],
        columns: &[String],
        on_conflict: Option<&OnConflict>,
        returning: bool,
        id_pos: usize,
        view: &mut medulla_graph_core::graph::GraphView,
        cond_blob: &[u8],
        empty: &serde_json::Map<String, serde_json::Value>,
    ) -> WireResult<
        Option<(
            medulla_protocol_types::protocol::Method,
            Option<(String, serde_json::Map<String, serde_json::Value>)>,
        )>,
    > {
        let node_id = Self::cell_to_node_id(&row[id_pos])?;
        let mut props = serde_json::Map::new();
        for (i, col) in columns.iter().enumerate() {
            if i != id_pos {
                props.insert(col.clone(), row[i].clone());
            }
        }
        Self::insert_node_row(
            node_id,
            props,
            on_conflict,
            returning,
            view,
            cond_blob,
            empty,
        )
    }

    /// The write of one inserted node under its `ON CONFLICT` clause, for a `VALUES` row and for
    /// a row of a `SELECT`; see [`Self::insert_nodes_select_row`].
    #[allow(clippy::type_complexity)]
    fn insert_node_row(
        node_id: String,
        props: serde_json::Map<String, serde_json::Value>,
        on_conflict: Option<&OnConflict>,
        returning: bool,
        view: &mut medulla_graph_core::graph::GraphView,
        cond_blob: &[u8],
        empty: &serde_json::Map<String, serde_json::Value>,
    ) -> WireResult<
        Option<(
            medulla_protocol_types::protocol::Method,
            Option<(String, serde_json::Map<String, serde_json::Value>)>,
        )>,
    > {
        // ON CONFLICT — conflict key is the node id.
        if view.has_node(&node_id) {
            match on_conflict.map(|oc| &oc.action) {
                Some(OnConflictAction::DoNothing) => return Ok(None),
                Some(OnConflictAction::DoUpdate(set)) => {
                    let upd_blob = rmp_serde::to_vec_named(&serde_json::Value::Object(set.clone()))
                        .map_err(|e| user_err(format!("encode CAS updates: {e}")))?;
                    let method =
                        medulla_protocol_types::protocol::Method::CompareAndSetNodeFields {
                            node_id: node_id.clone(),
                            conditions_msgpack: cond_blob.to_vec(),
                            updates_msgpack: upd_blob,
                        };
                    view.overlay_compare_and_set_fields(&node_id, empty, set);
                    let affected = returning.then(|| (node_id, set.clone()));
                    return Ok(Some((method, affected)));
                }
                None => {
                    return Err(user_err(medulla_sql_lang::sql::classify::node_id_exists(
                        &node_id,
                    )))
                }
            }
        }
        let blob = rmp_serde::to_vec_named(&serde_json::Value::Object(props.clone()))
            .map_err(|e| user_err(format!("encode node properties: {e}")))?;
        let method = medulla_protocol_types::protocol::Method::AddNode {
            node_id: node_id.clone(),
            properties_msgpack: blob.clone(),
        };
        view.overlay_add_node(node_id.clone(), blob);
        let affected = returning.then_some((node_id, props));
        Ok(Some((method, affected)))
    }

    /// CONCEPT:MEDULLA-KG.query.insert-into-nodes-select — `INSERT INTO nodes (cols…) SELECT …`: run the SELECT through the
    /// read path, then materialize each row as a node (the `id` column → node id, the rest
    /// → properties), honoring `ON CONFLICT` (CONCEPT:MEDULLA-KG.query.delete-returning-sees-row). RETURNING optional.
    async fn run_insert_nodes_select(
        &self,
        graph: &str,
        sql: &str,
        ins: InsertNodesSelect,
    ) -> WireResult<WireOutcome> {
        // Destructured up front (rather than borrowed piecemeal below) because
        // `select_sql` is consumed by `run_read` — a partial move of one field
        // forbids a later `&ins` whole-struct borrow, so every field this
        // function needs is bound to its own local here instead.
        let InsertNodesSelect {
            columns,
            select_sql,
            returning,
            on_conflict,
        } = ins;
        let result = self.run_read(graph, select_sql).await?;
        if result.columns.len() != columns.len() {
            return Err(user_err(format!(
                "INSERT INTO nodes … SELECT column count mismatch: {} target columns, {} selected",
                columns.len(),
                result.columns.len()
            )));
        }
        let id_pos = columns
            .iter()
            .position(|c| c.eq_ignore_ascii_case("id"))
            .ok_or_else(|| user_err("INSERT INTO nodes … SELECT must include the `id` column"))?;
        let ids = result
            .rows
            .iter()
            .map(|row| Self::cell_to_node_id(&row[id_pos]))
            .collect::<WireResult<Vec<_>>>()?;
        let mut view = self.insert_view(graph, on_conflict.is_some(), &ids).await?;
        let empty = serde_json::Map::new();
        let cond_blob = rmp_serde::to_vec_named(&serde_json::Value::Object(empty.clone()))
            .map_err(|e| user_err(format!("encode CAS conditions: {e}")))?;
        let mut affected: Vec<(String, serde_json::Map<String, serde_json::Value>)> = Vec::new();
        let returning_cols = if returning {
            Some(self.returning_cols(graph, sql).await?)
        } else {
            None
        };
        let mut methods = Vec::with_capacity(result.rows.len());
        let mut n = 0usize;
        for row in result.rows {
            if let Some((method, affected_row)) = Self::insert_nodes_select_row(
                &row,
                &columns,
                on_conflict.as_ref(),
                returning,
                id_pos,
                &mut view,
                &cond_blob,
                &empty,
            )? {
                methods.push(method);
                if let Some(a) = affected_row {
                    affected.push(a);
                }
                n += 1;
            }
        }
        self.commit_graph_methods(graph, methods).await?;
        if let Some((cols, types)) = returning_cols {
            Ok(WireOutcome::Rows(returning_result(
                &affected, &cols, &types,
            )))
        } else {
            Ok(WireOutcome::command_rows("INSERT", n))
        }
    }

    /// CONCEPT:MEDULLA-KG.query.update-delete-from — `UPDATE nodes SET … FROM … WHERE …`: the classifier rendered a
    /// resolution `SELECT nodes.id, <set-exprs…> FROM …`; each row gives the matched id
    /// plus its per-row SET values. Applied via the serializable merge under the guard.
    async fn run_update_nodes_join(
        &self,
        graph: &str,
        sql: &str,
        upd: UpdateNodesJoin,
    ) -> WireResult<WireOutcome> {
        let result = self.run_read(graph, upd.resolve_sql).await?;
        if result.columns.len() != upd.set_targets.len() + 1 {
            return Err(user_err(format!(
                "UPDATE … FROM resolution shape mismatch: expected id + {} set columns, got {}",
                upd.set_targets.len(),
                result.columns.len()
            )));
        }
        let empty = serde_json::Map::new();
        let cond_blob = rmp_serde::to_vec_named(&serde_json::Value::Object(empty.clone()))
            .map_err(|e| user_err(format!("encode CAS conditions: {e}")))?;
        let mut affected: Vec<(String, serde_json::Map<String, serde_json::Value>)> = Vec::new();
        let returning = if upd.returning {
            Some(self.returning_cols(graph, sql).await?)
        } else {
            None
        };
        let mut methods = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for row in result.rows {
            let id = Self::cell_to_node_id(&row[0])?;
            if !seen.insert(id.clone()) {
                continue; // a join can resolve the same id twice — apply once
            }
            let mut updates = serde_json::Map::new();
            for (i, col) in upd.set_targets.iter().enumerate() {
                updates.insert(col.clone(), row[i + 1].clone());
            }
            let upd_blob = rmp_serde::to_vec_named(&serde_json::Value::Object(updates.clone()))
                .map_err(|e| user_err(format!("encode CAS updates: {e}")))?;
            methods.push(
                medulla_protocol_types::protocol::Method::CompareAndSetNodeFields {
                    node_id: id.clone(),
                    conditions_msgpack: cond_blob.clone(),
                    updates_msgpack: upd_blob,
                },
            );
            if upd.returning {
                affected.push((id, updates));
            }
        }
        let n = methods.len();
        self.commit_graph_methods(graph, methods).await?;
        if let Some((cols, types)) = returning {
            Ok(WireOutcome::Rows(returning_result(
                &affected, &cols, &types,
            )))
        } else {
            Ok(WireOutcome::command_rows("UPDATE", n))
        }
    }

    /// CONCEPT:MEDULLA-KG.query.update-delete-from — `DELETE FROM nodes USING … WHERE …`: the classifier rendered a
    /// resolution `SELECT nodes.id FROM … USING …`; remove each resolved node.
    async fn run_delete_nodes_join(
        &self,
        graph: &str,
        sql: &str,
        del: DeleteNodesJoin,
    ) -> WireResult<WireOutcome> {
        let result = self.run_read(graph, del.resolve_sql).await?;
        let mut affected: Vec<(String, serde_json::Map<String, serde_json::Value>)> = Vec::new();
        let returning = if del.returning {
            Some(self.returning_cols(graph, sql).await?)
        } else {
            None
        };
        let mut seen = std::collections::HashSet::new();
        let mut methods = Vec::new();
        for row in result.rows {
            let id = Self::cell_to_node_id(&row[0])?;
            if !seen.insert(id.clone()) {
                continue;
            }
            if del.returning {
                let props = self.node_props(graph, &id).await?;
                affected.push((id.clone(), props));
            }
            methods.push(medulla_protocol_types::protocol::Method::RemoveNode {
                node_id: id.clone(),
            });
        }
        let n = methods.len();
        self.commit_graph_methods(graph, methods).await?;
        if let Some((cols, types)) = returning {
            Ok(WireOutcome::Rows(returning_result(
                &affected, &cols, &types,
            )))
        } else {
            Ok(WireOutcome::command_rows("DELETE", n))
        }
    }

    /// `ALTER TABLE …` (CONCEPT:MEDULLA-KG.query.register-user-tables-alongside ADD COLUMN + CONCEPT:MEDULLA-KG.query.rename-table-moves-catalog DROP/RENAME COLUMN,
    /// RENAME TABLE, ALTER COLUMN TYPE, DROP CONSTRAINT). Lowered to a single buffered
    /// [`TxnOp`] and applied in one redb write txn (atomic row migration).
    async fn run_alter_table(
        &self,
        graph: &str,
        sql: &str,
        plan: AlterTablePlan,
    ) -> WireResult<WireOutcome> {
        let op = alter_txn_op(plan)?;
        let mut txn = TableTxn::new();
        txn.push(op);
        self.commit_table_txn(graph, sql, txn).await?;
        Ok(WireOutcome::command("ALTER TABLE"))
    }

    /// `INSERT INTO <user_table> … VALUES …` (CONCEPT:MEDULLA-KG.query.register-user-tables-alongside). Commit-before-ack.
    async fn run_insert_table(
        &self,
        graph: &str,
        sql: &str,
        ins: InsertTable,
    ) -> WireResult<WireOutcome> {
        let mut txn = TableTxn::new();
        txn.push(TxnOp::Insert {
            table: ins.table,
            col_order: ins.columns,
            rows: ins.rows,
        });
        let n = self.commit_table_txn(graph, sql, txn).await?;
        Ok(WireOutcome::command_rows("INSERT", n))
    }

    /// `INSERT INTO <user_table> (cols…) SELECT …` (CONCEPT:MEDULLA-KG.query.register-user-tables-alongside). Runs the SELECT
    /// through the SAME DataFusion path (so it can JOIN user tables AND the graph),
    /// then durably inserts the projected rows. The SELECT result column COUNT must
    /// match the insert column list.
    async fn run_insert_select(
        &self,
        graph: &str,
        sql: &str,
        ins: InsertSelect,
    ) -> WireResult<WireOutcome> {
        let result = self.run_read(graph, ins.select_sql).await?;
        if result.columns.len() != ins.columns.len() {
            return Err(user_err(format!(
                "INSERT … SELECT column count mismatch: {} target columns, {} selected",
                ins.columns.len(),
                result.columns.len()
            )));
        }
        let mut txn = TableTxn::new();
        txn.push(TxnOp::Insert {
            table: ins.table,
            col_order: ins.columns,
            rows: result.rows,
        });
        let n = self.commit_table_txn(graph, sql, txn).await?;
        Ok(WireOutcome::command_rows("INSERT", n))
    }

    /// `UPDATE <user_table> SET … WHERE <predicate>` (CONCEPT:MEDULLA-KG.query.register-user-tables-alongside, compound
    /// predicate CONCEPT:MEDULLA-KG.query.compound-predicate-decode). The store evaluates the predicate per row inside
    /// its redb write transaction (serializable).
    async fn run_update_table(
        &self,
        graph: &str,
        sql: &str,
        upd: UpdateTable,
    ) -> WireResult<WireOutcome> {
        let mut txn = TableTxn::new();
        txn.push(TxnOp::Update {
            table: upd.table,
            set: upd.set,
            selector: upd.selector.pred,
        });
        let n = self.commit_table_txn(graph, sql, txn).await?;
        Ok(WireOutcome::command_rows("UPDATE", n))
    }

    /// `DELETE FROM <user_table> WHERE <predicate>` (CONCEPT:MEDULLA-KG.query.register-user-tables-alongside, compound
    /// predicate CONCEPT:MEDULLA-KG.query.compound-predicate-decode).
    async fn run_delete_table(
        &self,
        graph: &str,
        sql: &str,
        del: DeleteTable,
    ) -> WireResult<WireOutcome> {
        let mut txn = TableTxn::new();
        txn.push(TxnOp::Delete {
            table: del.table,
            selector: del.selector.pred,
        });
        let n = self.commit_table_txn(graph, sql, txn).await?;
        Ok(WireOutcome::command_rows("DELETE", n))
    }

    /// Resolve the candidate node ids a WHERE selects. `Id` is the fast path (one id,
    /// only included if the node exists). `Predicate` (CONCEPT:MEDULLA-KG.query.compound-predicate-decode) re-runs the
    /// WHERE text through the SAME DataFusion read path as a `SELECT id FROM nodes
    /// WHERE …`, so any compound `AND`/`OR`/`IN`/`BETWEEN`/range predicate the read
    /// surface understands resolves the candidate set. These ids are then re-checked
    /// under the write guard (`compare_and_set_fields_if`/`remove_node_if`) for
    /// serializable semantics, so a row that changed between the read and the write is
    /// skipped.
    async fn matched_ids(&self, graph: &str, selector: &WhereEq) -> WireResult<Vec<String>> {
        match selector {
            WhereEq::Id(id) => {
                let view = self.overlaid_snapshot(graph).await?;
                Ok(if view.has_node(id) {
                    vec![id.clone()]
                } else {
                    Vec::new()
                })
            }
            WhereEq::Predicate { where_sql, .. } => {
                let sql = format!("SELECT id FROM nodes WHERE {where_sql}");
                let result = self.run_read(graph, sql).await?;
                let id_col = result
                    .columns
                    .iter()
                    .position(|c| c.name.eq_ignore_ascii_case("id"))
                    .ok_or_else(|| user_err("predicate read did not return an `id` column"))?;
                let mut out = Vec::with_capacity(result.rows.len());
                for row in result.rows {
                    match row.get(id_col) {
                        Some(serde_json::Value::String(s)) => out.push(s.clone()),
                        Some(serde_json::Value::Number(n)) => out.push(n.to_string()),
                        _ => {}
                    }
                }
                Ok(out)
            }
        }
    }

    /// The rows an `INSERT INTO nodes` of `ids` is judged against
    /// (MEDULLA-UNIFIED-DATA-PLANE-R941). With an `ON CONFLICT` clause they are all the caller may
    /// read. Without one they are read only when one of the ids is taken, inside a transaction:
    /// the commit judges a single statement. A signed request may repeat one that is stored, which
    /// the commit alone can tell, so it judges the stored rows of that one too.
    async fn insert_view(
        &self,
        graph: &str,
        on_conflict: bool,
        ids: &[String],
    ) -> WireResult<medulla_graph_core::graph::GraphView> {
        if !on_conflict {
            let written = {
                let buffer = self.graph_txn.lock();
                let written: std::collections::HashSet<&str> =
                    buffer.ops.iter().map(NodeOp::id).collect();
                ids.iter().any(|id| written.contains(id.as_str()))
            };
            let judged_here = self.in_txn() && self.attempt_nonce.lock().is_none();
            let core = self.graph_core(graph).await?;
            let taken = judged_here && ids.iter().any(|id| core.has_node(id));
            if !written && !taken {
                return Ok(medulla_graph_core::graph::GraphView::default());
            }
        }
        self.overlaid_snapshot(graph).await
    }

    /// Refuse the commit when an id that `txn` inserts is taken by a row the caller may read, and
    /// make the others part of what the commit compares, so of two writers with one id one
    /// creates the node (MEDULLA-UNIFIED-DATA-PLANE-R941). A row the caller may not read is left
    /// to the rule of the graph for such rows. A repeat of a commit that is stored passes, and the
    /// commit answers it.
    async fn refuse_taken_ids(
        &self,
        core: &medulla_graph_core::graph::GraphCore,
        txn: &mut medulla_server_api::txn::GraphTxnState,
        coordinator_id: &str,
    ) -> WireResult<()> {
        use medulla_server_api::txn::NodeFingerprint;
        let mut taken = Vec::new();
        for id in inserted_ids(&txn.write_set) {
            match txn.read_set.get(&id) {
                Some(NodeFingerprint::Absent) => {}
                None if !core.has_node(&id) => {
                    txn.read_set.insert(id, NodeFingerprint::Absent);
                }
                _ => taken.push(id),
            }
        }
        if taken.is_empty() {
            return Ok(());
        }
        let view = self
            .readable_view(core, None::<fn(&mut medulla_graph_core::graph::GraphView)>)
            .await?;
        let Some(id) = taken.into_iter().find(|id| view.has_node(id)) else {
            return Ok(());
        };
        if self.attempt_nonce.lock().is_some() {
            let batch_id = medulla_server_api::batch_compile::opaque_coordinator_key(
                "crossmodal",
                &txn.graph,
                coordinator_id,
            );
            let persistence = self.state.read().await.persistence.clone();
            if let Some(persistence) = persistence {
                let graph = medulla_kernel::persist::sanitize(&txn.graph);
                let stored = persistence.read_mutation_batch(&graph, &batch_id).await;
                if stored.map_err(user_err)?.is_some() {
                    return Ok(());
                }
            }
        }
        Err(user_err(medulla_sql_lang::sql::classify::node_id_exists(
            &id,
        )))
    }

    /// Read the current decoded property object for a node (post-write, for
    /// RETURNING). Missing/undecodable → an empty object.
    async fn node_props(
        &self,
        graph: &str,
        id: &str,
    ) -> WireResult<serde_json::Map<String, serde_json::Value>> {
        let core = self.graph_core(graph).await?;
        match core.get_node_properties(id) {
            Some(blob) => {
                Ok(medulla_types::msgpack::decode_property_object(&blob).unwrap_or_default())
            }
            None => Ok(serde_json::Map::new()),
        }
    }

    /// The RETURNING projection columns for `sql` (in the SAME deterministic order
    /// the Describe step reports) PLUS the graph's `name → PgColType` schema map used
    /// to type them. Both are computed from the SAME inputs the Describe path uses, so
    /// a `RETURNING` write's rows always match the described schema in both column
    /// NAMES and TYPES. Resolves `RETURNING *` against the known property columns
    /// (sorted for determinism).
    pub async fn returning_cols(
        &self,
        graph: &str,
        sql: &str,
    ) -> WireResult<(Vec<String>, std::collections::HashMap<String, PgColType>)> {
        let type_map = self.column_types(graph).await?;
        let cols = if medulla_sql_lang::sql::classify::returning_columns(sql).is_some() {
            returning_projection(sql, &[])
        } else {
            let mut prop_cols: Vec<String> = type_map.keys().cloned().collect();
            prop_cols.sort(); // deterministic `RETURNING *` order
            returning_projection(sql, &prop_cols)
        };
        Ok((cols, type_map))
    }

    // ── buffered graph-node DML inside an open transaction (CONCEPT:MEDULLA-KG.compute.kg-transaction-is-pinned) ──────
    // These mirror the immediate `run_*` node-DML methods but BUFFER a `NodeOp`
    // instead of applying it — the buffer is replayed atomically at COMMIT
    // (`run_commit`). Candidate-id / SELECT resolution runs immediately over a
    // read-your-own-writes overlay (`run_read` overlays the buffer when in a txn),
    // so an in-txn statement sees earlier statements' buffered writes. RETURNING is
    // resolved against the post-buffer overlaid snapshot.

    /// Buffered `INSERT INTO nodes …` (CONCEPT:MEDULLA-KG.compute.kg-transaction-is-pinned).
    async fn buffer_insert(
        &self,
        graph: &str,
        sql: &str,
        ins: InsertNodes,
    ) -> WireResult<WireOutcome> {
        let mut n = 0usize;
        let mut affected: Vec<(String, serde_json::Map<String, serde_json::Value>)> = Vec::new();
        let ids: Vec<String> = ins.rows.iter().map(|node| node.node_id.clone()).collect();
        let mut view = self
            .insert_view(graph, ins.on_conflict.is_some(), &ids)
            .await?;
        let empty = serde_json::Map::new();
        for node in ins.rows {
            let row = self.buffer_node_row(
                node.node_id,
                node.properties,
                ins.on_conflict.as_ref(),
                ins.returning,
                &mut view,
                &empty,
            )?;
            if let Some(row) = row {
                affected.extend(row);
                n += 1;
            }
        }
        if ins.returning {
            let (cols, types) = self.returning_cols(graph, sql).await?;
            Ok(WireOutcome::Rows(returning_result(
                &affected, &cols, &types,
            )))
        } else {
            Ok(WireOutcome::command_rows("INSERT", n))
        }
    }

    /// Buffered `UPDATE nodes SET … WHERE …` (CONCEPT:MEDULLA-KG.compute.kg-transaction-is-pinned). Candidate ids resolve
    /// over the RYOW overlay; each becomes an unconditional-merge `Cas`. RETURNING
    /// reads back the post-update rows from the overlaid snapshot (which now includes
    /// the just-buffered merges).
    async fn buffer_update(
        &self,
        graph: &str,
        sql: &str,
        upd: UpdateNodes,
    ) -> WireResult<WireOutcome> {
        let ids = self.matched_ids(graph, &upd.selector).await?;
        let updates = upd.set;
        for id in &ids {
            self.buffer_node(NodeOp::Cas {
                id: id.clone(),
                conditions: serde_json::Map::new(),
                updates: updates.clone(),
            });
        }
        let n = ids.len();
        if upd.returning {
            let view = self.overlaid_snapshot(graph).await?;
            let mut affected = Vec::with_capacity(ids.len());
            for id in &ids {
                affected.push((id.clone(), view.node_row_object(id).unwrap_or_default()));
            }
            let (cols, types) = self.returning_cols(graph, sql).await?;
            Ok(WireOutcome::Rows(returning_result(
                &affected, &cols, &types,
            )))
        } else {
            Ok(WireOutcome::command_rows("UPDATE", n))
        }
    }

    /// Buffered `DELETE FROM nodes WHERE …` (CONCEPT:MEDULLA-KG.compute.kg-transaction-is-pinned). RETURNING captures the
    /// rows from the overlaid snapshot BEFORE the removes are buffered (they are gone
    /// after).
    async fn buffer_delete(
        &self,
        graph: &str,
        sql: &str,
        del: DeleteNodes,
    ) -> WireResult<WireOutcome> {
        let ids = self.matched_ids(graph, &del.selector).await?;
        let returning = if del.returning {
            let view = self.overlaid_snapshot(graph).await?;
            let affected: Vec<(String, serde_json::Map<String, serde_json::Value>)> = ids
                .iter()
                .map(|id| (id.clone(), view.node_row_object(id).unwrap_or_default()))
                .collect();
            Some((affected, self.returning_cols(graph, sql).await?))
        } else {
            None
        };
        for id in &ids {
            self.buffer_node(NodeOp::Remove { id: id.clone() });
        }
        let n = ids.len();
        match returning {
            Some((affected, (cols, types))) => Ok(WireOutcome::Rows(returning_result(
                &affected, &cols, &types,
            ))),
            None => Ok(WireOutcome::command_rows("DELETE", n)),
        }
    }

    /// One row of [`Self::buffer_insert_nodes_select`]'s SELECT result: buffers the
    /// node write (`NodeOp::Add`/`NodeOp::Cas`) and advances the local overlay `view`
    /// so a later row in the same statement — or a later statement in the same txn —
    /// sees it. Outer `Ok(None)` is `ON CONFLICT DO NOTHING` on an already-present
    /// node: skip, nothing buffered, no RETURNING row. Outer `Some` carries the
    /// RETURNING projection (inner `None` when `ins.returning` is false).
    #[allow(clippy::too_many_arguments, clippy::type_complexity)]
    fn buffer_insert_nodes_select_row(
        &self,
        row: &[serde_json::Value],
        columns: &[String],
        on_conflict: Option<&OnConflict>,
        returning: bool,
        id_pos: usize,
        view: &mut medulla_graph_core::graph::GraphView,
        empty: &serde_json::Map<String, serde_json::Value>,
    ) -> WireResult<Option<Option<(String, serde_json::Map<String, serde_json::Value>)>>> {
        let node_id = Self::cell_to_node_id(&row[id_pos])?;
        let mut props = serde_json::Map::new();
        for (i, col) in columns.iter().enumerate() {
            if i != id_pos {
                props.insert(col.clone(), row[i].clone());
            }
        }
        self.buffer_node_row(node_id, props, on_conflict, returning, view, empty)
    }

    /// Buffer one inserted node under its `ON CONFLICT` clause, for a `VALUES` row and for a row
    /// of a `SELECT`; see [`Self::buffer_insert_nodes_select_row`].
    #[allow(clippy::type_complexity)]
    fn buffer_node_row(
        &self,
        node_id: String,
        props: serde_json::Map<String, serde_json::Value>,
        on_conflict: Option<&OnConflict>,
        returning: bool,
        view: &mut medulla_graph_core::graph::GraphView,
        empty: &serde_json::Map<String, serde_json::Value>,
    ) -> WireResult<Option<Option<(String, serde_json::Map<String, serde_json::Value>)>>> {
        if view.has_node(&node_id) {
            match on_conflict.map(|oc| &oc.action) {
                Some(OnConflictAction::DoNothing) => return Ok(None),
                Some(OnConflictAction::DoUpdate(set)) => {
                    self.buffer_node(NodeOp::Cas {
                        id: node_id.clone(),
                        conditions: empty.clone(),
                        updates: set.clone(),
                    });
                    view.overlay_compare_and_set_fields(&node_id, empty, set);
                    return Ok(Some(returning.then(|| (node_id, set.clone()))));
                }
                None => {
                    return Err(user_err(medulla_sql_lang::sql::classify::node_id_exists(
                        &node_id,
                    )))
                }
            }
        }
        let blob = rmp_serde::to_vec_named(&serde_json::Value::Object(props.clone()))
            .map_err(|e| user_err(format!("encode node properties: {e}")))?;
        self.buffer_node(NodeOp::Add {
            id: node_id.clone(),
            blob: blob.clone(),
        });
        view.overlay_add_node(node_id.clone(), blob);
        Ok(Some(returning.then_some((node_id, props))))
    }

    /// Buffered `INSERT INTO nodes … SELECT …` (CONCEPT:MEDULLA-KG.compute.kg-transaction-is-pinned). The SELECT resolves
    /// over the RYOW overlay; `ON CONFLICT` is evaluated against the txn's own evolving
    /// buffered state (a local overlaid view advanced per row), so a conflict against a
    /// row inserted earlier in the SAME transaction is honored.
    async fn buffer_insert_nodes_select(
        &self,
        graph: &str,
        sql: &str,
        ins: InsertNodesSelect,
    ) -> WireResult<WireOutcome> {
        // Destructured up front — see `run_insert_nodes_select`'s comment: `select_sql`
        // is consumed by `run_read`, and a partial move forbids a later `&ins`
        // whole-struct borrow.
        let InsertNodesSelect {
            columns,
            select_sql,
            returning,
            on_conflict,
        } = ins;
        let result = self.run_read(graph, select_sql).await?;
        if result.columns.len() != columns.len() {
            return Err(user_err(format!(
                "INSERT INTO nodes … SELECT column count mismatch: {} target columns, {} selected",
                columns.len(),
                result.columns.len()
            )));
        }
        let id_pos = columns
            .iter()
            .position(|c| c.eq_ignore_ascii_case("id"))
            .ok_or_else(|| user_err("INSERT INTO nodes … SELECT must include the `id` column"))?;
        // A local overlaid view, advanced as we buffer, so ON CONFLICT sees this
        // statement's own buffered writes (and the txn's earlier ones).
        let ids = result
            .rows
            .iter()
            .map(|row| Self::cell_to_node_id(&row[id_pos]))
            .collect::<WireResult<Vec<_>>>()?;
        let mut view = self.insert_view(graph, on_conflict.is_some(), &ids).await?;
        let empty = serde_json::Map::new();
        let mut affected: Vec<(String, serde_json::Map<String, serde_json::Value>)> = Vec::new();
        let mut n = 0usize;
        for row in result.rows {
            if let Some(affected_row) = self.buffer_insert_nodes_select_row(
                &row,
                &columns,
                on_conflict.as_ref(),
                returning,
                id_pos,
                &mut view,
                &empty,
            )? {
                if let Some(a) = affected_row {
                    affected.push(a);
                }
                n += 1;
            }
        }
        if returning {
            let (cols, types) = self.returning_cols(graph, sql).await?;
            Ok(WireOutcome::Rows(returning_result(
                &affected, &cols, &types,
            )))
        } else {
            Ok(WireOutcome::command_rows("INSERT", n))
        }
    }

    /// Buffered `UPDATE nodes SET … FROM … WHERE …` (CONCEPT:MEDULLA-KG.compute.kg-transaction-is-pinned). The resolution
    /// SELECT resolves over the RYOW overlay; each matched id becomes an
    /// unconditional-merge `Cas`. Duplicate ids from the join are applied once.
    async fn buffer_update_nodes_join(
        &self,
        graph: &str,
        sql: &str,
        upd: UpdateNodesJoin,
    ) -> WireResult<WireOutcome> {
        let result = self.run_read(graph, upd.resolve_sql).await?;
        if result.columns.len() != upd.set_targets.len() + 1 {
            return Err(user_err(format!(
                "UPDATE … FROM resolution shape mismatch: expected id + {} set columns, got {}",
                upd.set_targets.len(),
                result.columns.len()
            )));
        }
        let mut affected: Vec<(String, serde_json::Map<String, serde_json::Value>)> = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for row in result.rows {
            let id = Self::cell_to_node_id(&row[0])?;
            if !seen.insert(id.clone()) {
                continue; // a join can resolve the same id twice — apply once
            }
            let mut updates = serde_json::Map::new();
            for (i, col) in upd.set_targets.iter().enumerate() {
                updates.insert(col.clone(), row[i + 1].clone());
            }
            self.buffer_node(NodeOp::Cas {
                id: id.clone(),
                conditions: serde_json::Map::new(),
                updates: updates.clone(),
            });
            affected.push((id, updates));
        }
        let n = affected.len();
        if upd.returning {
            let (cols, types) = self.returning_cols(graph, sql).await?;
            Ok(WireOutcome::Rows(returning_result(
                &affected, &cols, &types,
            )))
        } else {
            Ok(WireOutcome::command_rows("UPDATE", n))
        }
    }

    /// Buffered `DELETE FROM nodes USING … WHERE …` (CONCEPT:MEDULLA-KG.compute.kg-transaction-is-pinned). RETURNING
    /// captures rows from the overlaid snapshot before the removes are buffered.
    async fn buffer_delete_nodes_join(
        &self,
        graph: &str,
        sql: &str,
        del: DeleteNodesJoin,
    ) -> WireResult<WireOutcome> {
        let result = self.run_read(graph, del.resolve_sql).await?;
        let mut ids: Vec<String> = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for row in result.rows {
            let id = Self::cell_to_node_id(&row[0])?;
            if seen.insert(id.clone()) {
                ids.push(id);
            }
        }
        let returning = if del.returning {
            let view = self.overlaid_snapshot(graph).await?;
            let affected: Vec<(String, serde_json::Map<String, serde_json::Value>)> = ids
                .iter()
                .map(|id| (id.clone(), view.node_row_object(id).unwrap_or_default()))
                .collect();
            Some((affected, self.returning_cols(graph, sql).await?))
        } else {
            None
        };
        for id in &ids {
            self.buffer_node(NodeOp::Remove { id: id.clone() });
        }
        let n = ids.len();
        match returning {
            Some((affected, (cols, types))) => Ok(WireOutcome::Rows(returning_result(
                &affected, &cols, &types,
            ))),
            None => Ok(WireOutcome::command_rows("DELETE", n)),
        }
    }

    async fn run_insert(
        &self,
        graph: &str,
        sql: &str,
        ins: InsertNodes,
    ) -> WireResult<WireOutcome> {
        let mut affected: Vec<(String, serde_json::Map<String, serde_json::Value>)> = Vec::new();
        let returning = if ins.returning {
            Some(self.returning_cols(graph, sql).await?)
        } else {
            None
        };
        let ids: Vec<String> = ins.rows.iter().map(|node| node.node_id.clone()).collect();
        let mut view = self
            .insert_view(graph, ins.on_conflict.is_some(), &ids)
            .await?;
        let empty = serde_json::Map::new();
        let cond_blob = rmp_serde::to_vec_named(&serde_json::Value::Object(empty.clone()))
            .map_err(|e| user_err(format!("encode CAS conditions: {e}")))?;
        let mut methods = Vec::with_capacity(ins.rows.len());
        for node in ins.rows {
            let row = Self::insert_node_row(
                node.node_id,
                node.properties,
                ins.on_conflict.as_ref(),
                ins.returning,
                &mut view,
                &cond_blob,
                &empty,
            )?;
            if let Some((method, row)) = row {
                methods.push(method);
                affected.extend(row);
            }
        }
        let n = methods.len();
        self.commit_graph_methods(graph, methods).await?;
        if let Some((cols, types)) = returning {
            Ok(WireOutcome::Rows(returning_result(
                &affected, &cols, &types,
            )))
        } else {
            Ok(WireOutcome::command_rows("INSERT", n))
        }
    }

    /// `UPDATE nodes SET … WHERE …` (CONCEPT:MEDULLA-KG.query.follow-up). Resolves the matched ids,
    /// then for each runs `compare_and_set_fields` with EMPTY conditions (an
    /// unconditional merge of the SET map — a single atomic read-modify-write per
    /// node under the topology write guard) and durably records the resulting
    /// `CompareAndSetNodeFields` method (the same durable Method a CAS dispatch
    /// records). With `RETURNING`, the post-update rows are returned.
    async fn run_update(
        &self,
        graph: &str,
        sql: &str,
        upd: UpdateNodes,
    ) -> WireResult<WireOutcome> {
        let ids = self.matched_ids(graph, &upd.selector).await?;
        let conditions = serde_json::Map::new();
        let updates = upd.set;
        let cond_blob = rmp_serde::to_vec_named(&serde_json::Value::Object(conditions.clone()))
            .map_err(|e| user_err(format!("encode CAS conditions: {e}")))?;
        let upd_blob = rmp_serde::to_vec_named(&serde_json::Value::Object(updates.clone()))
            .map_err(|e| user_err(format!("encode CAS updates: {e}")))?;
        let returning = if upd.returning {
            Some(self.returning_cols(graph, sql).await?)
        } else {
            None
        };
        let methods = ids
            .iter()
            .map(
                |id| medulla_protocol_types::protocol::Method::CompareAndSetNodeFields {
                    node_id: id.clone(),
                    conditions_msgpack: cond_blob.clone(),
                    updates_msgpack: upd_blob.clone(),
                },
            )
            .collect();
        let n = ids.len();
        self.commit_graph_methods(graph, methods).await?;
        if let Some((cols, types)) = returning {
            let mut affected = Vec::with_capacity(n);
            for id in ids {
                let props = self.node_props(graph, &id).await?;
                affected.push((id, props));
            }
            Ok(WireOutcome::Rows(returning_result(
                &affected, &cols, &types,
            )))
        } else {
            Ok(WireOutcome::command_rows("UPDATE", n))
        }
    }

    /// `DELETE FROM nodes WHERE …` (CONCEPT:MEDULLA-KG.query.follow-up). Resolves the matched ids
    /// (capturing each node's properties FIRST when RETURNING is requested, since
    /// the row is gone after removal), removes each via `remove_node` (the same
    /// write path `Method::RemoveNode` dispatch uses) under its one-shot txn, and
    /// durably records each `RemoveNode`.
    async fn run_delete(
        &self,
        graph: &str,
        sql: &str,
        del: DeleteNodes,
    ) -> WireResult<WireOutcome> {
        let ids = self.matched_ids(graph, &del.selector).await?;
        // Snapshot properties AND resolve the RETURNING projection BEFORE removal
        // (both read live node data, which is gone after the delete).
        let mut affected: Vec<(String, serde_json::Map<String, serde_json::Value>)> = Vec::new();
        let returning_cols = if del.returning {
            for id in &ids {
                let props = self.node_props(graph, id).await?;
                affected.push((id.clone(), props));
            }
            Some(self.returning_cols(graph, sql).await?)
        } else {
            None
        };
        let methods = ids
            .iter()
            .map(|id| medulla_protocol_types::protocol::Method::RemoveNode {
                node_id: id.clone(),
            })
            .collect();
        let n = ids.len();
        self.commit_graph_methods(graph, methods).await?;
        if let Some((cols, types)) = returning_cols {
            Ok(WireOutcome::Rows(returning_result(
                &affected, &cols, &types,
            )))
        } else {
            Ok(WireOutcome::command_rows("DELETE", n))
        }
    }

    /// Commit graph methods through the universal cross-modal MutationBatch kernel,
    /// under `Snapshot` isolation and a fresh `operation_id` — the ordinary
    /// off-txn single-statement path. See [`Self::commit_graph_methods_with_op`]
    /// for the isolation-aware, replay-safe variant the multi-statement `COMMIT`
    /// paths use.
    async fn commit_graph_methods(
        &self,
        graph: &str,
        methods: Vec<medulla_protocol_types::protocol::Method>,
    ) -> WireResult<()> {
        let use_caller_key = { self.attempt_nonce.lock().is_some() };
        self.commit_graph_methods_with_op(
            graph,
            GraphWrites::Statement(methods),
            uuid::Uuid::new_v4(),
            medulla_server_api::txn::IsolationLevel::Snapshot,
            // Off-txn single-statement autocommit — no earlier client-visible
            // BEGIN to protect (NE-071).
            TxnBeginVersion::Autocommit,
            use_caller_key,
        )
        .await
    }

    /// Commit graph methods through the universal cross-modal MutationBatch kernel.
    /// The kernel stages against authority, commits graph rows/result/outbox in one
    /// redb transaction, and only then publishes the serving projection.
    ///
    /// Native retries use the SAME generated `operation_id`; signed explicit
    /// and mixed retries use the deterministic id derived from their verified
    /// commit key. Signed autocommit requests derive the coordinator key from
    /// that caller key directly, so a fresh nonce replays without a second
    /// apply.
    ///
    /// `isolation` (CONCEPT:MEDULLA-KG.txn.serializable-zero-cost — NE-005): when `Serializable`, this drains and
    /// attaches this connection's [`WireSession::serializable_predicate_reads`]
    /// (each already fingerprinted AT READ TIME — see `execute()`'s read
    /// hook) so the commit gets genuine phantom protection for the reads this
    /// txn actually performed, instead of silently behaving like `Snapshot`.
    ///
    /// `begin_version` (CONCEPT:MEDULLA-KG.txn.serializable-zero-cost — NE-005 correctness, NE-071): the wire
    /// transaction's REAL begin-time `core.version()` (see
    /// [`WireSession::txn_begin_version`]'s doc) — pass
    /// [`TxnBeginVersion::Begin`] with the captured value for a
    /// multi-statement `COMMIT`, or [`TxnBeginVersion::Autocommit`] for a
    /// lone autocommit statement (which has no earlier "begin" to protect,
    /// so the current version is the correct baseline). No bare `Option`
    /// any more — see [`TxnBeginVersion`]'s doc for why.
    pub async fn commit_graph_methods_with_op(
        &self,
        graph: &str,
        writes: GraphWrites,
        operation_id: uuid::Uuid,
        isolation: medulla_server_api::txn::IsolationLevel,
        begin_version: TxnBeginVersion,
        use_caller_key: bool,
    ) -> WireResult<()> {
        let (methods, by_statement) = match writes {
            GraphWrites::Statement(methods) => (methods, true),
            GraphWrites::Recorded(methods) => (methods, false),
        };
        if methods.is_empty() {
            return Ok(());
        }
        if methods
            .iter()
            .any(|method| !medulla_server_api::mutation_apply::is_durable_mutation(method))
        {
            return Err(user_err(
                "wire graph batch contains a non-durable operation",
            ));
        }
        let core = self.graph_core(graph).await?;
        let authority = self.carrier_authority()?;
        let request_id = u64::from_be_bytes(
            operation_id.as_bytes()[..8]
                .try_into()
                .expect("UUID prefix is eight bytes"),
        );
        let attempt_nonce = *self.attempt_nonce.lock();
        let mut txn = medulla_server_api::txn::GraphTxnState::new(
            &core,
            medulla_server_api::txn::NewTxnArgs {
                graph: graph.to_string(),
                tenant_scope: authority.tenant_scope().to_string(),
                begin_version: begin_version.resolve(&core),
                isolation,
                predicate: None,
                agent: authority.owner_scope().to_string(),
                now_ms: medulla_server_api::txn::now_ms(),
            },
        );
        if isolation == medulla_server_api::txn::IsolationLevel::Serializable {
            // Already fingerprinted at read time (`execute()`'s read hook) —
            // extend directly, never recompute (recomputing here, right
            // before `validate()` re-checks it, would compare a baseline
            // against itself and protect nothing).
            let captured = std::mem::take(&mut *self.serializable_predicate_reads.lock());
            txn.predicate_reads.extend(captured);
        }
        for method in methods {
            txn.stage(&core, method, medulla_server_api::txn::now_ms());
        }
        // Signed autocommit requests carry the caller's stable retry key. Use
        // it for direct signed autocommit; native SQL and explicit transaction
        // intents use the operation id supplied by their caller.
        let coordinator_seed = if use_caller_key {
            authority.idempotency_key().to_string()
        } else {
            operation_id.simple().to_string()
        };
        let coordinator_id = medulla_server_api::batch_compile::opaque_coordinator_key(
            "wire-graph-owner",
            authority.owner_scope(),
            &coordinator_seed,
        );
        if by_statement {
            self.refuse_taken_ids(&core, &mut txn, &coordinator_id)
                .await?;
        }
        // `commit_cross_modal_txn`'s "Re-check Write access at commit" evaluates
        // `caller` against `IsolationLayer::check_access`, which is keyed by
        // `AgentIdentity.agent_id` (the SAME identity space `execute()`'s own
        // pre-check at the top of this dispatch uses via `verified_actor()` /
        // `bind_authenticated_sql_actor`'s `agent_id` param). `actor_scope()` is a
        // durable-ownership hash for an UNRELATED purpose (opaque KV/coordinator
        // namespacing) and is never a registered RBAC identity, so passing it here
        // made every wire-native graph-node commit fail this recheck whenever
        // `security` is on and no raft consensus is active (`consensus_apply_is_authorized`
        // is false, so the recheck always runs).
        let api = self.txn_api().await?;
        let work = api.commit_cross_modal_txn_with_nonce(
            &self.state,
            request_id,
            Some(authority.agent_id()),
            &coordinator_id,
            txn,
            attempt_nonce,
        );
        // The record names the caller of the session, also when the engine finishes the commit.
        let work = medulla_server_ops::api::admin::saga::scope_admin_saga_authority(
            authority.clone(),
            work,
        );
        match work.await {
            Ok(true) => Ok(()),
            Ok(false) => Err(WireError {
                code: "40001".to_string(),
                message: "wire graph transaction conflicted; retry the statement".to_string(),
            }),
            // The durable replay kernel already returns success for an exact
            // prior operation. A conflict therefore means the same caller key
            // was presented with a different payload or authority and must
            // remain an error.
            Err(message) => Err(user_err(message)),
        }
    }

    /// Commit one user-table/catalog transaction through the SQL-native
    /// MutationBatch kernel. A transaction containing `CREATE TABLE` first
    /// persists the same replay intent used by mixed transactions, so a crash
    /// after the physical catalog commit but before ACL owner registration is
    /// repaired on the owner's next authenticated connection.
    async fn commit_table_txn(
        &self,
        graph: &str,
        operation: &str,
        txn: TableTxn,
    ) -> WireResult<usize> {
        self.commit_table_txn_dispatch(graph, operation, txn).await
    }

    async fn commit_table_txn_dispatch(
        &self,
        graph: &str,
        operation: &str,
        txn: TableTxn,
    ) -> WireResult<usize> {
        if !table_txn_contains_create(&txn) {
            let use_caller_key = { self.attempt_nonce.lock().is_some() };
            return self
                .commit_table_txn_with_op(
                    graph,
                    operation,
                    txn,
                    uuid::Uuid::new_v4(),
                    use_caller_key,
                )
                .await;
        }
        medulla_server_auth::sql_catalog_acl::require_source_authority().map_err(user_err)?;

        let table_steps = if operation == "transaction" {
            std::mem::take(&mut *self.txn_replay_log.lock())
        } else {
            vec![
                medulla_server_ops::api::query_txn::txn_intent::ReplayStep::Sql(
                    operation.to_string(),
                ),
            ]
        };
        if table_steps.is_empty() {
            return Err(user_err("CREATE TABLE commit has no durable replay recipe"));
        }
        let operation_id = self.request_operation_id()?;
        let intent = medulla_server_ops::api::query_txn::txn_intent::CommitIntent::new(
            graph.to_string(),
            operation_id,
            Vec::new(),
            Vec::new(),
            table_steps,
            medulla_server_api::txn::now_ms(),
        );
        let authority = self.carrier_authority()?;
        let persist_dir = self
            .state
            .read()
            .await
            .persist_dir
            .clone()
            .ok_or_else(|| user_err("CREATE TABLE recovery requires configured persistence"))?;
        let persist_dir = std::path::Path::new(&persist_dir);
        medulla_server_ops::api::query_txn::txn_intent::write_intent(
            &authority,
            persist_dir,
            &intent,
        )
        .map_err(user_err)?;
        self.resolve_commit_intent(
            &authority,
            persist_dir,
            intent,
            medulla_server_api::txn::IsolationLevel::Snapshot,
            TxnBeginVersion::Autocommit,
            Some(txn),
        )
        .await?;
        Ok(0)
    }

    /// Commit one user-table/catalog transaction through the SQL-native
    /// MutationBatch kernel. The supplied operation descriptor is hashed by the
    /// compiler and is never stored as plaintext coordinator metadata.
    ///
    /// Native and recovery commits use the SAME `operation_id` on every retry
    /// (CONCEPT:MEDULLA-TXN.mixed-commit-intent — NE-004). Signed direct autocommit
    /// requests use their verified caller key; signed CREATE intents persist a
    /// deterministic operation id derived from that key. Both paths feed the
    /// `TableStore::commit_txn_batch` replay identity.
    async fn commit_table_txn_with_op(
        &self,
        graph: &str,
        operation: &str,
        txn: TableTxn,
        operation_id: uuid::Uuid,
        use_caller_key: bool,
    ) -> WireResult<usize> {
        if txn.ops.is_empty() {
            return Ok(0);
        }
        let (authority, persist_dir) = self.catalog_authority().await?;
        medulla_server_auth::sql_catalog_acl::require_source_authority().map_err(user_err)?;
        let request_id = u64::from_be_bytes(
            operation_id.as_bytes()[..8]
                .try_into()
                .expect("UUID prefix is eight bytes"),
        );
        let attempt_nonce = *self.attempt_nonce.lock();
        let idempotency_key = if use_caller_key {
            authority.idempotency_key().to_string()
        } else {
            // Native pgwire/mysql/mssql sessions use server-generated operation
            // IDs. Their session-level carrier key cannot be reused per SQL
            // statement, so preserve the existing generated identity.
            String::new()
        };
        let batch_seed = if use_caller_key {
            idempotency_key.clone()
        } else {
            operation_id.simple().to_string()
        };
        let batch_id = medulla_server_api::batch_compile::opaque_coordinator_key(
            "wire-sql-owner",
            authority.owner_scope(),
            &batch_seed,
        );
        let idempotency_key = if use_caller_key {
            idempotency_key
        } else {
            batch_id.clone()
        };
        let tenant = authority.tenant_scope().to_string();
        let graph = graph.to_string();
        let principal = authority.actor_scope().to_string();
        let operation = medulla_protocol_types::protocol::Method::Sql {
            query: operation.to_string(),
            params_msgpack: Vec::new(),
        };
        let store = medulla_server_auth::sql_tables::tenant_table_store(&tenant, &persist_dir)
            .map_err(user_err)?;
        let commit = (
            store,
            txn,
            (
                tenant,
                graph,
                principal,
                operation,
                batch_id,
                idempotency_key,
                request_id,
                operation_id,
                attempt_nonce,
            ),
        );
        let result = medulla_kernel::kernel::dispatch_support::spawn_blocking(move || {
            commit_table_txn_blocking(authority, persist_dir, commit)
        })
        .await
        .map_err(|error| user_err(format!("SQL MutationBatch task failed: {error}")))?;
        result.map_err(user_err)
    }

    /// Build a `column name → PgColType` map for the current graph by sampling node
    /// property blobs (CONCEPT:MEDULLA-KG.query.describe describe support). Used to resolve the type
    /// of a parameter that sits opposite a property column (`WHERE rank > $1`), and
    /// to type a RETURNING result column, WITHOUT a DataFusion round-trip. Schema-
    /// on-read: the first non-null value seen for a column wins (matching the
    /// inference `exec_sql_typed` does). `id` is always TEXT.
    pub async fn column_types(
        &self,
        graph: &str,
    ) -> WireResult<std::collections::HashMap<String, PgColType>> {
        // The names and types of columns are data of the rows: only readable rows name them.
        let view = self.overlaid_snapshot(graph).await?;
        let mut map: std::collections::HashMap<String, PgColType> =
            std::collections::HashMap::new();
        map.insert("id".to_string(), PgColType::Text);
        for blob in view.node_properties.values() {
            let Ok(obj) = medulla_types::msgpack::decode_property_object(blob) else {
                continue;
            };
            for (k, v) in obj {
                if v.is_null() {
                    continue;
                }
                map.entry(k).or_insert_with(|| col_type_of(&v));
            }
        }
        Ok(map)
    }

    /// The wire types of the columns of the user table `table`, for typing a prepared statement's
    /// parameters; `None` when the table does not exist or the caller cannot read the catalog.
    /// Only the scalar kinds that map one to one to a wire type are listed.
    pub async fn user_table_column_types(
        &self,
        table: &str,
    ) -> Option<std::collections::HashMap<String, PgColType>> {
        use medulla_tables::schema::ColumnType;
        let store = self.user_table_store().await.ok()?;
        let schema = store.get_schema(table).ok()??;
        Some(
            schema
                .columns()
                .iter()
                .filter_map(|column| {
                    let ty = match column.ty {
                        ColumnType::Int | ColumnType::BigInt => PgColType::Int8,
                        ColumnType::Float | ColumnType::Double => PgColType::Float8,
                        ColumnType::Bool => PgColType::Bool,
                        ColumnType::Text => PgColType::Text,
                        _ => return None,
                    };
                    Some((column.name.clone(), ty))
                })
                .collect(),
        )
    }

    // ── pgwire CROSS-MODAL transaction seam (CONCEPT:MEDULLA-KG.txn.isolation-ryow-begin-set) ──────────────────────
    // The PGWIRE TEXT entrypoint for the MEDULLA-359..363 in-txn cross-modal seam. These
    // recognize the cross-modal verbs (`UQL …`, `SET EMBEDDING FOR …`, `INSERT INTO
    // series …`, `SPARQL UPDATE …`, `SPARQL CONSTRUCT …`) and route them onto the
    // EXISTING RPC machinery — the `src/server/txn.rs` `GraphTxnState` staging fields +
    // the extracted `run_unified` overlay + `commit_cross_modal_txn` — so a psql/DBeaver
    // `BEGIN … <mutate> … <UQL read> … COMMIT` gets read-your-own-writes across
    // OWL+vector+graph and commits every modality atomically. No plan/txn logic is
    // duplicated here; the wire is a thin parser/router. Because it lives on the SHARED
    // `WireSession` core it lights up for the whole MEDULLA-074 multi-wire family.

    /// Lower buffered graph-node ops (CONCEPT:MEDULLA-KG.compute.kg-transaction-is-pinned) to the durable `Method`s that both
    /// the in-txn UQL overlay and the cross-modal COMMIT consume, so the NodeOp→Method
    /// mapping is never re-derived.
    #[cfg(feature = "query")]
    pub fn node_ops_to_methods(
        node_ops: &[NodeOp],
    ) -> WireResult<Vec<medulla_protocol_types::protocol::Method>> {
        let mut methods = Vec::with_capacity(node_ops.len());
        for op in node_ops {
            match op {
                NodeOp::Add { id, blob } => {
                    methods.push(medulla_protocol_types::protocol::Method::AddNode {
                        node_id: id.clone(),
                        properties_msgpack: blob.clone(),
                    })
                }
                NodeOp::Cas {
                    id,
                    conditions,
                    updates,
                } => {
                    let cond_blob =
                        rmp_serde::to_vec_named(&serde_json::Value::Object(conditions.clone()))
                            .map_err(|e| user_err(format!("encode CAS conditions: {e}")))?;
                    let upd_blob =
                        rmp_serde::to_vec_named(&serde_json::Value::Object(updates.clone()))
                            .map_err(|e| user_err(format!("encode CAS updates: {e}")))?;
                    methods.push(
                        medulla_protocol_types::protocol::Method::CompareAndSetNodeFields {
                            node_id: id.clone(),
                            conditions_msgpack: cond_blob,
                            updates_msgpack: upd_blob,
                        },
                    );
                }
                NodeOp::Remove { id } => {
                    methods.push(medulla_protocol_types::protocol::Method::RemoveNode {
                        node_id: id.clone(),
                    })
                }
            }
        }
        Ok(methods)
    }

    /// Detect a cross-modal verb (CONCEPT:MEDULLA-KG.txn.isolation-ryow-begin-set). Cheap prefix classification only —
    /// the heavy parse (vector literal, series tuple, SPARQL) happens in
    /// [`WireSession::exec_crossmodal`] so a parse error becomes a clean `WireError`.
    #[cfg(feature = "query")]
    fn detect_crossmodal(sql: &str) -> Option<XmodalStmt> {
        let trimmed = sql.trim().trim_end_matches(';').trim();
        let lower = trimmed.to_ascii_lowercase();
        if lower == "uql" || lower.starts_with("uql ") {
            return Some(XmodalStmt::Uql(trimmed[3..].trim_start().to_string()));
        }
        if lower.starts_with("set embedding") {
            return Some(XmodalStmt::SetEmbedding(trimmed.to_string()));
        }
        if lower.starts_with("insert into series") {
            return Some(XmodalStmt::InsertSeries(trimmed.to_string()));
        }
        #[cfg(feature = "sparql")]
        {
            // `SPARQL UPDATE <update>` must be checked before the generic `SPARQL <query>`.
            if lower.starts_with("sparql update ") {
                return Some(XmodalStmt::SparqlUpdate(
                    trimmed["sparql update".len()..].trim_start().to_string(),
                ));
            }
            if lower.starts_with("sparql ") {
                return Some(XmodalStmt::SparqlConstruct(
                    trimmed["sparql".len()..].trim_start().to_string(),
                ));
            }
        }
        None
    }

    /// Access level a cross-modal verb needs: a UQL read needs Read, every cross-modal
    /// write needs Write.
    #[cfg(feature = "query")]
    fn crossmodal_access(stmt: &XmodalStmt) -> AccessLevel {
        match stmt {
            XmodalStmt::Uql(_) => AccessLevel::Read,
            _ => AccessLevel::Write,
        }
    }

    /// Execute a detected cross-modal verb (CONCEPT:MEDULLA-KG.txn.isolation-ryow-begin-set). A UQL read runs over the
    /// RYOW overlay (in a txn) or the committed snapshot (off-txn); a cross-modal write
    /// stages into the open txn's [`XmodalStaged`] buffer, or — off-txn — auto-commits as
    /// ONE atomic cross-modal statement so the seam is seamless at both surfaces.
    #[cfg(feature = "query")]
    async fn exec_crossmodal(
        &self,
        graph: &str,
        stmt: XmodalStmt,
        in_txn: bool,
    ) -> WireResult<WireOutcome> {
        match stmt {
            XmodalStmt::Uql(text) => self.exec_uql(graph, &text, in_txn).await,
            XmodalStmt::SetEmbedding(sql) => {
                let (id, vec) = parse_set_embedding(&sql)?;
                if in_txn {
                    self.xmodal.lock().vectors.push((id, vec));
                    Ok(WireOutcome::command("SET EMBEDDING"))
                } else {
                    let mut ts = self
                        .new_txn_state(
                            graph,
                            medulla_server_api::txn::IsolationLevel::Snapshot,
                            // Off-txn single-statement autocommit — no earlier
                            // client-visible BEGIN to protect (NE-071).
                            TxnBeginVersion::Autocommit,
                        )
                        .await?;
                    ts.vectors.push((id, vec));
                    self.commit_txn_state(ts).await?;
                    Ok(WireOutcome::command("SET EMBEDDING"))
                }
            }
            XmodalStmt::InsertSeries(sql) => {
                #[cfg(not(feature = "tsdb"))]
                {
                    let _ = sql;
                    Err(user_err("time-series operations require the tsdb feature"))
                }
                #[cfg(feature = "tsdb")]
                {
                    let m = parse_insert_series(&sql)?;
                    if in_txn {
                        // Keep the local series id for read-your-own-writes; commit
                        // converts it once through the verified authority below.
                        self.carrier_authority()?;
                        self.xmodal.lock().measurements.push(m);
                        Ok(WireOutcome::command_rows("INSERT", 1))
                    } else {
                        let mut ts = self
                            .new_txn_state(
                                graph,
                                medulla_server_api::txn::IsolationLevel::Snapshot,
                                // Off-txn single-statement autocommit — no earlier
                                // client-visible BEGIN to protect (NE-071).
                                TxnBeginVersion::Autocommit,
                            )
                            .await?;
                        ts.measurements.push(self.scope_measurement(graph, m)?);
                        self.commit_txn_state(ts).await?;
                        Ok(WireOutcome::command_rows("INSERT", 1))
                    }
                }
            }
            #[cfg(feature = "sparql")]
            XmodalStmt::SparqlUpdate(update) => {
                let methods =
                    medulla_server_ops::api::query_txn::txn_support::sparql_update_to_methods(
                        &update,
                    )
                    .map_err(user_err)?;
                self.stage_or_commit_owl(graph, methods, in_txn).await
            }
            #[cfg(feature = "sparql")]
            XmodalStmt::SparqlConstruct(query) => {
                let core = self.graph_core(graph).await?;
                let committed = None::<fn(&mut medulla_graph_core::graph::GraphView)>;
                let view = self.readable_view(&core, committed).await?;
                let methods =
                    medulla_server_ops::api::query_txn::txn_support::construct_view_to_methods(
                        &view, &query,
                    )
                    .map_err(user_err)?;
                self.stage_or_commit_owl(graph, methods, in_txn).await
            }
        }
    }

    /// Stage (in a txn) or auto-commit (off-txn) OWL/CONSTRUCT-lowered graph methods.
    /// The commit lays them over the graph as it is then and marks the schema nodes they name
    /// (MEDULLA-FEDERATED-QUERY-R752.6).
    #[cfg(feature = "sparql")]
    async fn stage_or_commit_owl(
        &self,
        graph: &str,
        methods: Vec<medulla_protocol_types::protocol::Method>,
        in_txn: bool,
    ) -> WireResult<WireOutcome> {
        if in_txn {
            self.xmodal.lock().owl_methods.extend(methods);
            Ok(WireOutcome::command("SPARQL"))
        } else {
            let mut ts = self
                .new_txn_state(
                    graph,
                    medulla_server_api::txn::IsolationLevel::Snapshot,
                    // Off-txn single-statement autocommit — no earlier
                    // client-visible BEGIN to protect (NE-071).
                    TxnBeginVersion::Autocommit,
                )
                .await?;
            ts.axioms.extend(methods);
            self.commit_txn_state(ts).await?;
            Ok(WireOutcome::command("SPARQL"))
        }
    }

    /// The installed transaction seam, or an internal error when none is installed.
    async fn txn_api(&self) -> WireResult<Arc<dyn medulla_server_ops::api::query_txn::TxnApi>> {
        medulla_server_ops::api::query_txn::txn_seam(&self.state)
            .await
            .ok_or_else(|| user_err("INTERNAL: transaction seam is not installed"))
    }

    /// The installed query seam, or an internal error when none is installed.
    #[cfg(feature = "query")]
    async fn query_api(&self) -> WireResult<Arc<dyn medulla_server_ops::api::query_txn::QueryApi>> {
        medulla_server_ops::api::query_txn::query_seam(&self.state)
            .await
            .ok_or_else(|| user_err("INTERNAL: query seam is not installed"))
    }

    /// Run a UQL unified cross-modal read over the current graph (CONCEPT:MEDULLA-KG.txn.isolation-ryow-begin-set). In a
    /// txn the committed snapshot is OVERLAID with the txn's staged graph writes (the
    /// wire node buffer + lowered OWL/CONSTRUCT methods) and staged vectors, giving
    /// read-your-own-writes; off-txn it reads the committed store (the overlay is empty).
    /// Reuses the EXTRACTED `run_unified` executor + `overlay_write_set`/`semantic_overlay`
    /// — no plan logic duplicated. In-txn tsdb read-your-own-writes (CONCEPT:MEDULLA-KG.query.txn-tsdb-read-your) is
    /// wired too: the txn's staged, uncommitted `measurements` are overlaid into `Op::TsScan`
    /// via a `StagedSeries` so an in-txn UQL reads its own points; off-txn `TsScan` reads
    /// committed series only.
    #[cfg(feature = "query")]
    async fn exec_uql(&self, graph: &str, text: &str, in_txn: bool) -> WireResult<WireOutcome> {
        // The query time is the engine clock's reading for this request, handed to the parser
        // so `VALID AS OF <n> <unit>` is a function of the text and that reading.
        let now_secs =
            medulla_kernel::kernel::dispatch_support::authoritative_now_ms() as f64 / 1_000.0;
        let plan = medulla_uql::parse_at(text, now_secs).map_err(|e| user_err(e.render(text)))?;
        #[cfg(feature = "tsdb")]
        let tsdb_scope =
            if medulla_server_ops::api::query_txn::query_support::plan_needs_tsdb(&plan.ops) {
                let authority = self.carrier_authority()?;
                Some((
                    authority.tenant_scope().to_string(),
                    authority.namespace("timeseries-graph", graph),
                ))
            } else {
                None
            };
        let core = self.graph_core(graph).await?;
        let (overlay_methods, owl_methods, vectors) = if in_txn {
            let methods = Self::node_ops_to_methods(&self.graph_txn.lock().ops)?;
            let xmodal = self.xmodal.lock();
            (methods, xmodal.owl_methods.clone(), xmodal.vectors.clone())
        } else {
            (Vec::new(), Vec::new(), Vec::new())
        };
        // CONCEPT:MEDULLA-KG.query.txn-tsdb-read-your — build the in-txn staged-series RYOW overlay from the wire txn's
        // staged, uncommitted measurements (empty off-txn ⇒ committed series only).
        #[cfg(feature = "tsdb")]
        let staged_series = {
            let mut staged = medulla_exec_incremental::exec::StagedSeries::new();
            if in_txn {
                for m in &self.xmodal.lock().measurements {
                    staged.push_points(&m.series, m.points.iter().cloned());
                }
            }
            staged
        };
        let overlay = |view: &mut _| {
            use medulla_server_ops::api::query_txn::query_support::{
                overlay_staged_triples, overlay_write_set,
            };
            overlay_write_set(view, &overlay_methods);
            overlay_staged_triples(view, owl_methods);
        };
        let view = self.readable_view(&core, in_txn.then_some(overlay)).await?;
        #[cfg(feature = "tsdb")]
        let tsdb = self.state.read().await.tsdb_store.clone();
        #[cfg(feature = "tsdb")]
        let (tsdb_tenant, tsdb_graph) = match tsdb_scope {
            Some((tenant, graph)) => (Some(tenant), Some(graph)),
            None => (None, None),
        };
        // CONCEPT:MEDULLA-KG.query.closure-backed-source — the session's owner-scoped foreign
        // registry (EH-373): a wire-path `FOREIGN "<name>"` / `Named` `ForeignScan` leg
        // resolves only sources the session's verified principal registered or was
        // explicitly granted (EH-378).
        #[cfg(feature = "federation")]
        let foreign = {
            let carrier = self.carrier_authority().ok();
            let s = self.state.read().await;
            s.foreign_sources()
                .resolve_for_plan(&plan.ops, carrier.as_ref(), &s.isolation)
                .map_err(user_err)?
        };
        // CONCEPT:MEDULLA-KG.query.served-vector-index-binding / served-text-index-binding — push the
        // vector + lexical legs into the LIVE persistent indexes via a guard/adapter built
        // INSIDE the off-lock closure, instead of pre-cloning the whole `SemanticStore` here
        // (see `handlers::query`'s `UnifiedQuery` arm for the full rationale). The
        // `semantic_overlay` clone is paid ONLY when the txn actually staged embeddings.
        let core_for_ctx = core.clone();
        let query_api = self.query_api().await?;
        let rows = medulla_kernel::kernel::dispatch_support::spawn_blocking(move || {
            query_api.run_unified_staged_rows(
                plan,
                &view,
                &core_for_ctx,
                &vectors,
                #[cfg(feature = "federation")]
                medulla_server_ops::api::query_txn::foreign_catalog::bound_registry(&foreign),
                #[cfg(feature = "tsdb")]
                medulla_server_ops::api::query_txn::query_support::TsdbLegBind {
                    tsdb: tsdb.as_deref(),
                    tsdb_tenant: tsdb_tenant.as_deref(),
                    tsdb_graph: tsdb_graph.as_deref(),
                    staged_series: Some(&staged_series),
                },
            )
        })
        .await
        .map_err(|e| user_err(format!("UQL task failed: {e}")))?
        .map_err(|msg| user_err(format!("UQL error: {msg}")))?;
        Ok(WireOutcome::Rows(uql_rows_to_result(rows)))
    }

    /// Build a fresh single-statement [`medulla_server::txn::GraphTxnState`] pinned to
    /// `graph` for an off-txn cross-modal auto-commit (CONCEPT:MEDULLA-KG.txn.isolation-ryow-begin-set).
    ///
    /// `isolation` (CONCEPT:MEDULLA-KG.txn.serializable-zero-cost — NE-005): the OPEN wire transaction's resolved
    /// level for the has-xmodal `COMMIT` path, or `Snapshot` for an off-txn
    /// single-statement auto-commit (a lone statement is already fully
    /// protected by the per-node OCC check regardless of declared level —
    /// there is no cross-statement anomaly window to widen). When
    /// `Serializable`, this drains and attaches this connection's
    /// [`WireSession::serializable_predicate_reads`] (each already
    /// fingerprinted AT READ TIME) so a SQL `SERIALIZABLE` transaction gets
    /// genuine phantom protection instead of silently behaving like
    /// `Snapshot`.
    ///
    /// `begin_version` (NE-071): [`TxnBeginVersion::Begin`] with the
    /// captured value for the has-xmodal `COMMIT` path, or
    /// [`TxnBeginVersion::Autocommit`] for an off-txn single statement — no
    /// bare `Option`, see [`TxnBeginVersion`]'s doc.
    #[cfg(feature = "query")]
    async fn new_txn_state(
        &self,
        graph: &str,
        isolation: medulla_server_api::txn::IsolationLevel,
        begin_version: TxnBeginVersion,
    ) -> WireResult<medulla_server_api::txn::GraphTxnState> {
        let core = self.graph_core(graph).await?;
        let authority = self.carrier_authority()?;
        let mut ts = medulla_server_api::txn::GraphTxnState::new(
            &core,
            medulla_server_api::txn::NewTxnArgs {
                graph: graph.to_string(),
                tenant_scope: authority.tenant_scope().to_string(),
                begin_version: begin_version.resolve(&core),
                isolation,
                predicate: None,
                agent: authority.owner_scope().to_string(),
                now_ms: medulla_server_api::txn::now_ms(),
            },
        );
        if isolation == medulla_server_api::txn::IsolationLevel::Serializable {
            let captured = std::mem::take(&mut *self.serializable_predicate_reads.lock());
            ts.predicate_reads.extend(captured);
        }
        Ok(ts)
    }

    #[cfg(all(feature = "query", feature = "tsdb"))]
    fn scope_measurement(
        &self,
        graph: &str,
        mut measurement: medulla_server_api::txn::StagedMeasurement,
    ) -> WireResult<medulla_server_api::txn::StagedMeasurement> {
        let authority = self.carrier_authority()?;
        measurement.series = medulla_tsdb::store::SeriesKey::new(
            authority.tenant_scope(),
            authority.namespace("timeseries-graph", graph),
            measurement.series,
        )
        .encode();
        Ok(measurement)
    }

    /// Commit an assembled [`medulla_server::txn::GraphTxnState`] through the SHARED RPC
    /// cross-modal commit (CONCEPT:MEDULLA-KG.txn.isolation-ryow-begin-set) — the SAME `commit_cross_modal_txn` the RPC
    /// `Method::Commit` drives, so graph + vector + OWL modalities land atomically in ONE
    /// authoritative redb transaction. Used by both
    /// the off-txn auto-commit and the wire `COMMIT` of a cross-modal txn.
    #[cfg(feature = "query")]
    async fn commit_txn_state(
        &self,
        mut ts: medulla_server_api::txn::GraphTxnState,
    ) -> WireResult<()> {
        let authority = self.carrier_authority()?;
        let coordinator_id = medulla_server_api::batch_compile::opaque_coordinator_key(
            "wire-crossmodal-owner",
            authority.owner_scope(),
            &uuid::Uuid::new_v4().simple().to_string(),
        );
        let core = self.graph_core(&ts.graph).await?;
        self.refuse_taken_ids(&core, &mut ts, &coordinator_id)
            .await?;
        // See the identical note in `commit_graph_methods` above: the RBAC recheck
        // inside `commit_cross_modal_txn` is keyed by `agent_id`, not `actor_scope`.
        // Copy the nonce before constructing the async commit future. Passing a
        // dereference of `attempt_nonce.lock()` directly into an awaited call
        // retains the non-Send parking_lot guard for the duration of that await.
        let attempt_nonce = { *self.attempt_nonce.lock() };
        let committed = self
            .txn_api()
            .await?
            .commit_cross_modal_txn_with_nonce(
                &self.state,
                0,
                Some(authority.agent_id()),
                &coordinator_id,
                ts,
                attempt_nonce,
            )
            .await
            .map_err(user_err)?;
        if !committed {
            return Err(user_err("cross-modal transaction conflict"));
        }
        Ok(())
    }

    /// The pgwire CROSS-MODAL transaction seam (CONCEPT:MEDULLA-KG.txn.isolation-ryow-begin-set) of [`Self::execute`]:
    /// recognize the cross-modal verbs BEFORE the SQL classifier (a UQL query / a
    /// `SET EMBEDDING` / an `INSERT INTO series` / a `SPARQL …` statement is not SQL)
    /// and route them onto the committed RPC seam, wrapped in the same aborted-txn
    /// gate, ACL check, and aborted-latch-on-error the SQL dispatch applies. `None`
    /// when `sql` is not a recognized cross-modal statement (the caller falls through
    /// to the ordinary SQL classifier).
    #[cfg(feature = "query")]
    async fn try_execute_crossmodal(
        &self,
        graph: &str,
        sql: &str,
    ) -> Option<WireResult<WireOutcome>> {
        let stmt = Self::detect_crossmodal(sql)?;
        // A cross-modal write is a write too (MEDULLA-UNIFIED-DATA-PLANE-R026.4.2).
        if let Some(mapping) = self.bound_mapping() {
            if !matches!(Self::crossmodal_access(&stmt), AccessLevel::Read) {
                return Some(Err(projection::projection_read_only_error(&mapping)));
            }
        }
        if self.in_txn() && self.txn_aborted() {
            return Some(Err(aborted_txn_err()));
        }
        if let Err(e) = self
            .check_access(graph, Self::crossmodal_access(&stmt))
            .await
        {
            return Some(Err(e));
        }
        let in_txn = self.in_txn();
        let result = self.exec_crossmodal(graph, stmt, in_txn).await;
        if in_txn && result.is_err() {
            *self.txn_failed.lock() = true;
        }
        Some(result)
    }

    /// The `StatementKind::Begin` arm of [`Self::execute`].
    async fn handle_begin(&self, sql: &str, graph: &str) -> WireResult<WireOutcome> {
        self.begin_txn();
        // NE-005: resolve this txn's isolation level — an inline `BEGIN …
        // ISOLATION LEVEL …` clause wins; otherwise a prior bare `SET TRANSACTION
        // ISOLATION LEVEL …` (Postgres: applies to the NEXT transaction only);
        // otherwise the session default; otherwise `Snapshot`.
        let resolved = match parse_begin_isolation_clause(sql) {
            Some(Ok(level)) => level,
            Some(Err(e)) => {
                // Malformed/unsupported clause: the transaction never really
                // opened — undo `begin_txn()`'s state and reject with a typed
                // error (never silently accept an isolation level we cannot
                // provide).
                self.take_txn();
                #[cfg(feature = "query")]
                let _ = self.take_xmodal();
                return Err(e);
            }
            None => self
                .pending_isolation
                .lock()
                .take()
                .or_else(|| *self.session_isolation_default.lock())
                .unwrap_or(medulla_server_api::txn::IsolationLevel::Snapshot),
        };
        *self.txn_isolation.lock() = resolved;
        // Capture the REAL begin-time version now, before any statement runs —
        // see `txn_begin_version`'s doc for why this must not be re-derived at
        // commit time. Best-effort: a not-found graph here just leaves it
        // `None`, and the later commit path's own `graph_core` call surfaces
        // the real error.
        let readable = self.check_access(graph, AccessLevel::Read).await;
        if let (Ok(()), Ok(core)) = (readable, self.graph_core(graph).await) {
            *self.txn_begin_version.lock() = Some(core.version());
        }
        // MEDULLA-ENGINE-PARITY-R002.2: pin the user-table snapshot at BEGIN to
        // the store's commit sequence, so COMMIT validates the transaction's
        // footprint against every commit made since. Best-effort like the
        // capture above: a session without a table store commits unpinned.
        if let Ok(store) = self.user_table_store().await {
            if let Some(txn) = self.txn.lock().as_mut() {
                txn.pin(store.commit_seq());
            }
        }
        Ok(WireOutcome::TxnStart)
    }

    /// The `StatementKind::Rollback` arm of [`Self::execute`]: drop both buffers +
    /// the cross-modal staging + the RYOW overlay (nothing was applied in-memory),
    /// and always end the block.
    fn handle_rollback(&self) -> WireOutcome {
        self.take_txn();
        #[cfg(feature = "query")]
        let _ = self.take_xmodal();
        self.serializable_predicate_reads.lock().clear();
        self.txn_replay_log.lock().clear();
        WireOutcome::TxnEnd { tag: "ROLLBACK" }
    }

    /// NE-005 auto predicate tracking, the read-and-Serializable half of
    /// [`Self::execute`]'s in-txn gate: a `Serializable` transaction's OWN reads seed
    /// the predicate read-set the commit-time check protects — see
    /// [`extract_label_predicates`]'s doc for exactly what shape this captures (and
    /// does not). Fingerprinted RIGHT NOW, before the read itself runs — the
    /// "captured at begin" baseline `validate()` re-checks at commit MUST be from
    /// read time, never recomputed later (a baseline captured seconds — or even
    /// microseconds — before `validate()` re-checks it protects nothing; see
    /// `GraphTxnState::add_predicate_read`'s doc). A no-op outside `Serializable` or
    /// when the read matches no label predicate.
    async fn track_serializable_predicate_read(&self, graph: &str, sql: &str) {
        if *self.txn_isolation.lock() != medulla_server_api::txn::IsolationLevel::Serializable {
            return;
        }
        let labels = extract_label_predicates(sql);
        if labels.is_empty() {
            return;
        }
        let Ok(core) = self.graph_core(graph).await else {
            return;
        };
        let mut captured = self.serializable_predicate_reads.lock();
        for label in labels {
            let predicate = medulla_server_api::txn::PredicateRead::Label(label);
            let fp = predicate.fingerprint(&core);
            captured.push((predicate, fp));
        }
    }

    /// The engine-ACL check of [`Self::execute`]: a read needs Read access, any DML
    /// needs Write.
    async fn check_access_for_kind(&self, graph: &str, kind: &StatementKind) -> WireResult<()> {
        let access = match kind {
            // A `GRAPH_TABLE` statement is a read over base relations, and is
            // authorized exactly like any other read.
            StatementKind::Read
            | StatementKind::Explain
            | StatementKind::GraphTableReadRequiresCatalogAdmission(_) => AccessLevel::Read,
            _ => AccessLevel::Write,
        };
        self.check_access(graph, access).await
    }

    /// The tail of [`Self::execute`]: dispatch the classified statement, latching
    /// the transaction into the aborted state on any error so subsequent
    /// statements are rejected with 25P02 (CONCEPT:MEDULLA-KG.compute.kg-transaction-is-pinned), and — on
    /// success — recording this statement's literal SQL into the replay log when it
    /// buffered a NEW table op (NE-004: compared against the table-op count before
    /// dispatch, so a crash-recovered mixed transaction can rebuild its `TableTxn`).
    async fn execute_dispatch_and_finish(
        &self,
        graph: &str,
        sql: &str,
        kind: StatementKind,
        in_txn: bool,
    ) -> WireResult<WireOutcome> {
        let table_ops_before = if in_txn {
            self.txn.lock().as_ref().map(|t| t.ops.len()).unwrap_or(0)
        } else {
            0
        };
        // CONCEPT:MEDULLA-OS.observability.slow-query-descriptor — slow-query timing for the wire SQL path (psql/BI/ORM).
        // `None` (zero cost) unless MEDULLA_SLOW_QUERY_MS is set.
        let slow = medulla_kernel::slow_query::describe_sql(sql);
        let slow_start = slow.as_ref().map(|_| std::time::Instant::now());

        let result = self
            .dispatch_buffered_or_kind(graph, sql, kind, in_txn)
            .await;
        if let (Some(slow), Some(start)) = (slow, slow_start) {
            slow.log_if_slow(start.elapsed());
        }
        if in_txn && result.is_ok() {
            let table_ops_after = self.txn.lock().as_ref().map(|t| t.ops.len()).unwrap_or(0);
            if table_ops_after > table_ops_before {
                self.txn_replay_log.lock().push(
                    medulla_server_ops::api::query_txn::txn_intent::ReplayStep::Sql(
                        sql.to_string(),
                    ),
                );
            }
        }
        if in_txn && result.is_err() {
            *self.txn_failed.lock() = true;
        }
        result
    }
}

/// A detected cross-modal wire statement (CONCEPT:MEDULLA-KG.txn.isolation-ryow-begin-set) — the parser/router output of
/// [`WireSession::detect_crossmodal`]. Carries the raw statement text; the heavy parse
/// happens in [`WireSession::exec_crossmodal`].
#[cfg(feature = "query")]
enum XmodalStmt {
    /// `UQL <plan text>` — a unified cross-modal read (RYOW in a txn).
    Uql(String),
    /// `SET EMBEDDING FOR <id> = <vector>` — stage/commit a vector upsert.
    SetEmbedding(String),
    /// `INSERT INTO series (id, ts, value) VALUES (…)` — stage/commit a measurement.
    InsertSeries(String),
    /// `SPARQL UPDATE <update>` — stage/commit OWL axioms (INSERT DATA lowered to methods).
    #[cfg(feature = "sparql")]
    SparqlUpdate(String),
    /// `SPARQL <CONSTRUCT/DESCRIBE query>` — stage/commit the CONSTRUCT'd triples.
    #[cfg(feature = "sparql")]
    SparqlConstruct(String),
}

/// Graph privilege DCL remains outside multi-statement transactions because
/// its replay form must retain the object id resolved at authorization time;
/// replaying raw name-only SQL could grant a DROP/recreated replacement.
/// Property-graph DDL itself is buffered through the ordinary TableTxn path.
#[cfg(feature = "query")]
fn property_graph_txn_rejection(kind: &StatementKind, in_txn: bool) -> Option<&'static str> {
    match (kind, in_txn) {
        (StatementKind::PropertyGraphPrivilegeRequiresCatalogAdmission(_), true) => {
            Some("SQL/PGQ property-graph privileges cannot be buffered into a multi-statement transaction")
        }
        _ => None,
    }
}

/// Project a unified-query result (`[(id, score)]`) into a two-column typed row set
/// (`id TEXT`, `score FLOAT8`) so the wire encodes it exactly like any other read.
#[cfg(feature = "query")]
fn uql_rows_to_result(rows: Vec<medulla_types::unified_row::UnifiedRow>) -> TypedQueryResult {
    let columns = vec![
        TypedColumn {
            name: "id".to_string(),
            ty: PgColType::Text,
        },
        TypedColumn {
            name: "score".to_string(),
            ty: PgColType::Float8,
        },
    ];
    let rows = rows
        .into_iter()
        .map(|medulla_types::unified_row::UnifiedRow { id, score, .. }| {
            vec![
                serde_json::Value::String(id),
                match score {
                    Some(s) => serde_json::json!(s),
                    None => serde_json::Value::Null,
                },
            ]
        })
        .collect();
    TypedQueryResult {
        columns,
        rows,
        stale_matviews: Vec::new(),
    }
}

/// Parse `SET EMBEDDING FOR <id> = <vector>` (CONCEPT:MEDULLA-KG.txn.isolation-ryow-begin-set) into `(node_id, embedding)`.
/// `<id>` and `<vector>` may be single/double-quoted; `<vector>` is a `[a, b, c]` literal.
#[cfg(feature = "query")]
fn parse_set_embedding(sql: &str) -> WireResult<(String, Vec<f32>)> {
    let lower = sql.to_ascii_lowercase();
    let for_pos = lower
        .find(" for ")
        .ok_or_else(|| user_err("SET EMBEDDING requires `FOR <id> = <vector>`"))?;
    let after_for = &sql[for_pos + 5..];
    let eq_pos = after_for
        .find('=')
        .ok_or_else(|| user_err("SET EMBEDDING requires `= <vector>`"))?;
    let id = after_for[..eq_pos]
        .trim()
        .trim_matches(['\'', '"'].as_ref())
        .to_string();
    if id.is_empty() {
        return Err(user_err("SET EMBEDDING requires a node id"));
    }
    let vec_part = after_for[eq_pos + 1..]
        .trim()
        .trim_matches(['\'', '"'].as_ref());
    let mut out = Vec::new();
    for tok in vec_part
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .split(',')
    {
        let t = tok.trim();
        if t.is_empty() {
            continue;
        }
        out.push(
            t.parse::<f32>()
                .map_err(|_| user_err(format!("invalid embedding component '{t}'")))?,
        );
    }
    if out.is_empty() {
        return Err(user_err("embedding vector is empty"));
    }
    Ok((id, out))
}

/// Parse `INSERT INTO series (cols) VALUES (vals)` (CONCEPT:MEDULLA-KG.txn.isolation-ryow-begin-set) into a
/// [`medulla_server::txn::StagedMeasurement`] — one point. Columns `id`/`series`,
/// `ts`/`time`, `value`/`val` (any order); values may be quoted.
#[cfg(feature = "query")]
fn parse_insert_series(sql: &str) -> WireResult<medulla_server_api::txn::StagedMeasurement> {
    let lower = sql.to_ascii_lowercase();
    let values_pos = lower
        .find("values")
        .ok_or_else(|| user_err("INSERT INTO series requires VALUES"))?;
    let paren_slice = |s: &str, what: &str| -> WireResult<String> {
        let open = s
            .find('(')
            .ok_or_else(|| user_err(format!("INSERT INTO series: missing {what}")))?;
        let close = s[open..]
            .find(')')
            .ok_or_else(|| user_err(format!("INSERT INTO series: unterminated {what}")))?
            + open;
        Ok(s[open + 1..close].to_string())
    };
    let cols_raw = paren_slice(&sql[..values_pos], "column list")?;
    let vals_raw = paren_slice(&sql[values_pos..], "VALUES tuple")?;
    let cols: Vec<String> = cols_raw
        .split(',')
        .map(|c| c.trim().to_ascii_lowercase())
        .collect();
    let vals: Vec<&str> = vals_raw.split(',').map(|v| v.trim()).collect();
    if cols.len() != vals.len() {
        return Err(user_err("INSERT INTO series column/value count mismatch"));
    }
    let (mut id, mut ts, mut value): (Option<String>, Option<i64>, Option<f64>) =
        (None, None, None);
    for (c, v) in cols.iter().zip(vals.iter()) {
        let cleaned = v.trim_matches(['\'', '"'].as_ref());
        match c.as_str() {
            "id" | "series" => id = Some(cleaned.to_string()),
            "ts" | "time" | "timestamp" => {
                ts = Some(
                    cleaned
                        .parse::<i64>()
                        .map_err(|_| user_err(format!("invalid series ts '{cleaned}'")))?,
                )
            }
            "value" | "val" => {
                value = Some(
                    cleaned
                        .parse::<f64>()
                        .map_err(|_| user_err(format!("invalid series value '{cleaned}'")))?,
                )
            }
            other => {
                return Err(user_err(format!(
                    "unknown series column '{other}' (expected id, ts, value)"
                )))
            }
        }
    }
    Ok(medulla_server_api::txn::StagedMeasurement {
        series: id.ok_or_else(|| user_err("INSERT INTO series requires an `id` column"))?,
        n_fields: 1,
        bucket_ns: 3_600_000_000_000,
        field_names: vec!["f0".to_string()],
        points: vec![(
            ts.ok_or_else(|| user_err("INSERT INTO series requires a `ts` column"))?,
            vec![value.ok_or_else(|| user_err("INSERT INTO series requires a `value` column"))?],
        )],
    })
}

#[async_trait]
impl WireProtocol for WireSession {
    fn current_graph(&self) -> String {
        self.graph.lock().clone()
    }

    fn in_txn(&self) -> bool {
        self.txn.lock().is_some()
    }

    fn actor(&self) -> Option<String> {
        self.actor.lock().clone()
    }

    /// One-time, on the first query: adopt the wire's startup `database` as the
    /// target graph (priority 1). The startup `user` is used only to distinguish
    /// libpq's implicit `database=user` default; it never establishes authority.
    ///
    /// The graph adoption is skipped if a `SET graph` already chose one, if the param
    /// is absent, or if it equals the user name (libpq's default when `dbname` is
    /// unset — not a deliberate pick). Identity is established exclusively through
    /// `authenticate_request` or `bind_authenticated_sql_actor`; execution rejects an
    /// actor-only connection. Idempotent.
    fn resolve_startup(&self, user: Option<String>, database: Option<String>) {
        use std::sync::atomic::Ordering;
        if self.startup_resolved.swap(true, Ordering::AcqRel) {
            return;
        }
        let db = match database {
            Some(ref d) if !d.is_empty() => d,
            _ => return,
        };
        // libpq defaults `database` to the user name when `dbname` is unset; that
        // is not a deliberate graph pick, so leave the server default in place.
        if user.as_deref() == Some(db.as_str()) {
            return;
        }
        *self.graph.lock() = db.clone();
        *self.startup_graph.lock() = db.clone();
    }

    /// The shared SQL execution core for every wire (CONCEPT:MEDULLA-KG.compute.subsystems-reference / KG-2.197).
    /// `sql` is already a complete literal statement (any wire-specific parameter form
    /// has been substituted before calling). Classifies and routes:
    ///   * `SET graph = …` → connection-scoped graph switch.
    ///   * a read → the DataFusion path, returned as a typed row set.
    ///   * a write → the GraphTxn + durability path; a `RETURNING` write yields a row
    ///     set, otherwise a command tag.
    ///   * transaction control (`BEGIN`/`COMMIT`/`ROLLBACK`) → a txn-status change.
    async fn execute(&self, sql: &str) -> WireResult<WireOutcome> {
        self.execute_with_kind(sql, None).await
    }
}

impl WireSession {
    /// The body [`WireProtocol::execute`] runs for a statement already classified as a
    /// `Read`, with the classification step skipped (MEDULLA-ENGINE-PARITY-R006.4): the
    /// pgwire extended query reuses one cached classification of the prepared template, so
    /// the substituted statement is not classified again. Every other check (carrier
    /// authority, graph selection, ACL, transaction overlay) runs exactly as in `execute`.
    pub async fn execute_read(&self, sql: &str) -> WireResult<WireOutcome> {
        self.execute_with_kind(sql, Some(StatementKind::Read)).await
    }

    /// One statement through the shared pipeline, recorded in this session's activity row
    /// (MEDULLA-DURABLE-KERNEL-R035.3.2): `Active` while it runs, `Idle` or
    /// `IdleInTransaction` when it finishes.
    async fn execute_with_kind(
        &self,
        sql: &str,
        known_kind: Option<StatementKind>,
    ) -> WireResult<WireOutcome> {
        if let Some(guard) = self.activity_guard.lock().as_ref() {
            guard.begin_statement(&self.current_graph(), sql);
        }
        let outcome = medulla_server_auth::access::one_entry_for_each_use(
            self.while_logged_in(self.on_rights(self.execute_statement(sql, known_kind))),
        )
        .await;
        if let Some(guard) = self.activity_guard.lock().as_ref() {
            guard.end_statement(self.in_txn());
        }
        outcome
    }

    /// Run `work` of one statement on the rights its actor holds now: a commit in it is refused
    /// when the actor lost one of them while it waited (MEDULLA-IDENTITY-R760.29).
    async fn on_rights<T>(&self, work: impl Future<Output = WireResult<T>>) -> WireResult<T> {
        let rights = match self.verified_actor() {
            Ok(actor) => {
                medulla_server_api::request_scope::admitted_rights(&self.state, &actor, None).await
            }
            // The work itself refuses a session nobody logged in to.
            Err(_) => None,
        };
        let (answer, unreadable) = medulla_server_api::request_scope::watched_on(rights, async {
            with_stored_steps(work.await)
        })
        .await;
        if unreadable {
            return Err(user_err(
                medulla_server_api::request_scope::VECTORS_UNREADABLE,
            ));
        }
        answer
    }

    /// One statement through the shared pipeline; `known_kind` is a classification the
    /// caller already holds, `None` classifies `sql` here.
    async fn execute_statement(
        &self,
        sql: &str,
        known_kind: Option<StatementKind>,
    ) -> WireResult<WireOutcome> {
        // No SQL statement, transaction-control command, graph switch, or catalog
        // probe may touch state until a current signed request or a verified native
        // SQL proxy handshake has bound tenant+actor authority to the connection.
        self.statement_authority().await?;
        // NE-005: `SET TRANSACTION ISOLATION LEVEL …` / `SET SESSION
        // CHARACTERISTICS AS TRANSACTION ISOLATION LEVEL …` — neither has a
        // `sqlparser` AST node this classifier recognizes (see
        // `try_set_isolation`'s doc), so intercept them textually BEFORE the
        // classifier, exactly like `try_set_graph` does for `SET graph`.
        if let Some(res) = self
            .try_set_graph(sql)
            .or_else(|| self.try_set_isolation(sql))
            .or_else(|| Self::try_set_session_parameter(sql))
            .or_else(|| Self::try_show_session_parameter(sql))
        {
            return res;
        }
        let graph = self.current_graph();
        // NE-004: a mixed graph+table transaction from a PRIOR connection on
        // this same owner may have crashed between its two commits; resolve
        // it before this connection stages any NEW work of its own. Cheap
        // when there is nothing to recover (a directory-listing miss).
        self.recover_owner_intents_once().await?;

        // ── pgwire CROSS-MODAL transaction seam (CONCEPT:MEDULLA-KG.txn.isolation-ryow-begin-set) ──────────────────
        // Recognize the cross-modal verbs BEFORE the SQL classifier (a UQL query / a
        // `SET EMBEDDING` / an `INSERT INTO series` / a `SPARQL …` statement is not SQL)
        // and route them onto the committed RPC seam. The same aborted-txn gate,
        // ACL check, and aborted-latch-on-error the SQL dispatch applies wrap them.
        #[cfg(feature = "query")]
        if let Some(res) = self.try_execute_crossmodal(&graph, sql).await {
            return res;
        }

        let kind = match known_kind {
            Some(kind) => kind,
            None => medulla_sql_lang::sql::classify::classify(sql).map_err(user_err)?,
        };
        if matches!(kind, StatementKind::Read) {
            medulla_server_api::request_scope::read_one_image();
        }

        // ── transaction control (CONCEPT:MEDULLA-KG.query.register-each-user-table / MEDULLA-049) — no graph access needed ──
        // BEGIN/COMMIT/ROLLBACK report a txn-status change so the wire reports the
        // correct in-transaction status to the driver.
        match &kind {
            StatementKind::Begin => return self.handle_begin(sql, &graph).await,
            StatementKind::Commit => return self.run_commit().await,
            StatementKind::Rollback => return Ok(self.handle_rollback()),
            StatementKind::DiscardAll => return self.handle_discard_all(),
            // MEDULLA-DURABLE-KERNEL-R035.2: pg_dump's pre-data lock. The engine holds
            // no relation lock visible to SQL (R035.3), so the statement is a no-op
            // answering PostgreSQL's `LOCK TABLE` tag — no graph access, no txn state.
            StatementKind::LockTable => return Ok(WireOutcome::command("LOCK TABLE")),
            _ => {}
        }

        // ── projection sessions are read only (MEDULLA-UNIFIED-DATA-PLANE-R026.4.2) ──────────
        // Refused before the ACL check: a graph mutation grant never makes a projection a writer.
        if let Some(refusal) =
            projection::refuse_projection_write(&kind, self.bound_mapping().as_deref())
        {
            return Err(refusal);
        }

        // ── the session catalog views are read only (MEDULLA-DURABLE-KERNEL-R035.3.2) ─────────
        // The refusal keeps its `READ_ONLY_CATALOG_VIEW` prefix, which the SQLSTATE table maps to `42809`.
        medulla_sql_system_catalog::refuse_catalog_view_write(sql).map_err(user_err)?;

        // ── aborted-transaction gate (CONCEPT:MEDULLA-KG.compute.kg-transaction-is-pinned) ──────────────────────────────
        // Once a statement inside an open txn has errored, every subsequent statement
        // except COMMIT/ROLLBACK (handled above) is rejected with 25P02 until the
        // block ends — matching Postgres' failed-transaction semantics.
        if self.in_txn() && self.txn_aborted() {
            return Err(aborted_txn_err());
        }

        // Enforce the engine ACL under the connection's authenticated actor
        // (CONCEPT:MEDULLA-KG.query.concept-13) BEFORE touching the graph: a read needs Read access, any
        // DML needs Write. The authenticated actor must exist in durable policy.
        self.check_access_for_kind(&graph, &kind).await?;

        // While a transaction is OPEN, buffer BOTH user-table DDL/DML (into `txn`)
        // and graph-node DML (into `graph_txn`); the buffers are applied at COMMIT.
        // Reads run immediately but over a read-your-own-writes overlay (CONCEPT:MEDULLA-KG.compute.kg-transaction-is-pinned)
        // so they observe the txn's own buffered writes.
        let in_txn = self.in_txn();

        if in_txn && matches!(kind, StatementKind::Read | StatementKind::Explain) {
            self.track_serializable_predicate_read(&graph, sql).await;
        }

        self.execute_dispatch_and_finish(&graph, sql, kind, in_txn)
            .await
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn test_isolation(agents: &[&str]) -> medulla_isolation::isolation::IsolationLayer {
    let mut isolation = medulla_isolation::isolation::IsolationLayer::new();
    for agent in agents {
        isolation.register_agent(medulla_identity_core_types::acl::AgentIdentity {
            agent_id: (*agent).into(),
            role: medulla_identity_core_types::acl::AgentRole::System,
            teams: Vec::new(),
            roles: Vec::new(),
        });
    }
    isolation
}

#[cfg(all(test, feature = "query"))]
mod property_graph_dispatch_tests {
    use super::*;

    fn classify_kind(sql: &str) -> StatementKind {
        medulla_sql_lang::sql::classify::classify(sql).expect("statement classifies")
    }

    /// Property-graph DDL now buffers inside `BEGIN`; privilege DCL stays
    /// fail-closed because its durable replay would need the bound object id.
    #[test]
    fn only_graph_privilege_dcl_is_refused_inside_an_open_transaction() {
        let ddl =
            classify_kind("CREATE PROPERTY GRAPH shop VERTEX TABLES (customers KEY (customer_id))");
        let privilege = classify_kind("GRANT SELECT ON PROPERTY GRAPH shop TO reader");
        let read =
            classify_kind("SELECT * FROM GRAPH_TABLE (shop MATCH (c:customer) COLUMNS (c.name))");

        assert_eq!(property_graph_txn_rejection(&ddl, true), None);
        assert_eq!(
            property_graph_txn_rejection(&privilege, true),
            Some(
                "SQL/PGQ property-graph privileges cannot be buffered into a multi-statement transaction"
            )
        );
        assert_eq!(property_graph_txn_rejection(&privilege, false), None);
        assert_eq!(property_graph_txn_rejection(&read, true), None);
        assert_eq!(property_graph_txn_rejection(&read, false), None);
        assert_eq!(
            property_graph_txn_rejection(&classify_kind("SELECT 1"), true),
            None
        );
    }
}

#[cfg(test)]
mod session_parameter_tests {
    use super::*;

    // spec: MEDULLA-IDENTITY-R760.29
    #[tokio::test]
    async fn a_statement_that_lost_a_right_says_what_it_stored_before() {
        use medulla_server_api::request_scope::{admit_rights, note_stored, watched_on};
        struct Lost;
        impl medulla_semantic_index::commit_rights::CommitRights for Lost {
            fn still_stand(&self) -> Result<(), String> {
                Err("WRITE_CONFLICT: the caller lost a role".to_string())
            }
        }
        let refused = watched_on(Some(Arc::new(Lost)), async {
            note_stored("graph one");
            assert!(admit_rights().is_err());
            with_stored_steps::<()>(Err(user_err("the statement failed")))
        });
        let (answer, _) = refused.await;
        let message = answer.unwrap_err().message;
        assert!(message.starts_with("WRITE_CONFLICT: the caller lost a role"));
        assert!(message.contains("graph one"), "{message}");
        // Any other failure keeps its own words.
        let other = watched_on(None, async {
            with_stored_steps::<()>(Err(user_err("the statement failed")))
        });
        assert_eq!(other.await.0.unwrap_err().message, "the statement failed");
    }

    /// MEDULLA-DURABLE-KERNEL-R035.2: the session GUCs the PG 16 dump/restore
    /// corpus pins are accepted in both SET and RESET form, and the list stays
    /// closed — a parameter outside it is not answered as a session command.
    #[test]
    fn dump_session_gucs_are_accepted_and_the_list_stays_closed() {
        for name in [
            "standard_conforming_strings",
            "check_function_bodies",
            "xmloption",
            "client_min_messages",
            "escape_string_warning",
            "quote_all_identifiers",
            "default_table_access_method",
            "default_tablespace",
            "client_encoding",
            "row_security",
            "transaction_timeout",
        ] {
            let set = format!("SET {name} = on");
            assert!(
                WireSession::try_set_session_parameter(&set).is_some(),
                "{set} must be accepted"
            );
            let reset = format!("RESET {name}");
            assert!(
                WireSession::try_set_session_parameter(&reset).is_some(),
                "{reset} must be accepted"
            );
        }
        // An allowlist, not a catch-all: an unlisted parameter keeps falling
        // through to the classifier's refusal.
        assert!(WireSession::try_set_session_parameter("SET server_version = '16'").is_none());
    }
}
