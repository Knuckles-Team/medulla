//! The staged operations of a multi-statement user-table transaction: one [`TxnOp`]
//! per DDL or DML statement, the index-catalog and property-graph catalog families
//! it carries, and the [`TableTxn`] buffer a `COMMIT` applies in one write.

use medulla_tables::schema::Column;
use medulla_tables::schema::ColumnType;
use medulla_tables::schema::StoredFunction;
use medulla_tables::schema::TableConstraint;
use medulla_tables::schema::TableSchema;
use serde_json::Value;

use crate::ann_plan::AnnIndexPlan;
use crate::ann_plan::HypertablePlan;
use crate::index_plan::IndexPlan;
use crate::property_graph::AlterPropertyGraphAction;
use crate::property_graph::DropBehavior;
use crate::property_graph::PropertyGraphDefinition;
use crate::property_graph::PropertyGraphObjectId;
use crate::property_graph::PropertyGraphPrivilegeOperation;
use crate::property_graph::PropertyGraphPrivilegeStatement;
use crate::property_graph::SqlName;

/// One staged operation in a multi-statement transaction (CONCEPT:MEDULLA-KG.query.register-each-user-table). Buffered
/// by [`TableTxn`] and applied in order, in ONE redb `WriteTransaction`, by
/// `TableStore::commit_txn`.
#[derive(Debug, Clone, PartialEq)]
pub enum TxnOp {
    /// `CREATE TABLE`.
    CreateTable {
        /// The table schema.
        schema: TableSchema,
        /// Whether `IF NOT EXISTS` was given.
        if_not_exists: bool,
    },
    /// `DROP TABLE`.
    DropTable {
        /// The table name.
        name: String,
        /// Whether `IF EXISTS` was given.
        if_exists: bool,
    },
    /// `ALTER TABLE … ADD COLUMN`.
    AddColumn {
        /// The table name.
        table: String,
        /// The new column.
        column: Column,
    },
    /// CONCEPT:MEDULLA-KG.query.rename-table-moves-catalog — `ALTER TABLE … DROP COLUMN`: drop a column from the schema and
    /// its cell from every stored row.
    DropColumn {
        /// The table name.
        table: String,
        /// The column to drop.
        column: String,
        /// Whether `IF EXISTS` was given.
        if_exists: bool,
    },
    /// CONCEPT:MEDULLA-KG.query.rename-table-moves-catalog — `ALTER TABLE … RENAME COLUMN a TO b` (rows are positional; no
    /// per-row migration needed).
    RenameColumn {
        /// The table name.
        table: String,
        /// The current column name.
        from: String,
        /// The new column name.
        to: String,
    },
    /// CONCEPT:MEDULLA-KG.query.rename-table-moves-catalog — `ALTER TABLE … RENAME TO newtable`: rename the catalog entry,
    /// sequence, and every stored row's key.
    RenameTable {
        /// The current table name.
        table: String,
        /// The new table name.
        new_name: String,
    },
    /// CONCEPT:MEDULLA-KG.query.rename-table-moves-catalog — `ALTER TABLE … ALTER COLUMN col TYPE newtype`: change the column
    /// type, best-effort coercing every stored cell (reject on an incompatible value).
    AlterColumnType {
        /// The table name.
        table: String,
        /// The column to retype.
        column: String,
        /// The new column type.
        new_type: ColumnType,
    },
    /// CONCEPT:MEDULLA-KG.query.rename-table-moves-catalog — `ALTER TABLE … DROP CONSTRAINT name`: drop a named constraint.
    DropConstraint {
        /// The table name.
        table: String,
        /// The constraint to drop.
        constraint: String,
        /// Whether `IF EXISTS` was given.
        if_exists: bool,
    },
    /// CONCEPT:MEDULLA-KG.query.table-schema-constraints/NE-001 — `ALTER TABLE … ADD CONSTRAINT`: append a table-level
    /// constraint to an existing table.
    AddConstraint {
        /// The table name.
        table: String,
        /// The constraint to add.
        constraint: TableConstraint,
    },
    /// `INSERT`.
    Insert {
        /// The target table.
        table: String,
        /// The column order of each row.
        col_order: Vec<String>,
        /// The rows to insert.
        rows: Vec<Vec<Value>>,
    },
    /// `UPDATE`.
    Update {
        /// The target table.
        table: String,
        /// The assignments by column.
        set: serde_json::Map<String, Value>,
        /// The rows to update.
        selector: medulla_result_types::row_predicate::RowPredicate,
    },
    /// `DELETE`.
    Delete {
        /// The target table.
        table: String,
        /// The rows to delete.
        selector: medulla_result_types::row_predicate::RowPredicate,
    },
    /// `CREATE VIEW`.
    CreateView {
        /// The view name.
        name: String,
        /// The stored `SELECT` text.
        select_sql: String,
        /// Whether `OR REPLACE` was given.
        or_replace: bool,
    },
    /// `DROP VIEW`.
    DropView {
        /// The view name.
        name: String,
        /// Whether `IF EXISTS` was given.
        if_exists: bool,
    },
    /// Record a materialized view's spec (MEDULLA-ENGINE-PARITY-R014.1).
    PutMatView {
        /// The view spec.
        spec: crate::matview::MatViewSpec,
    },
    /// Remove a materialized view's spec (MEDULLA-ENGINE-PARITY-R014.1).
    DropMatView {
        /// The view name.
        name: String,
    },
    /// `CREATE EXTENSION`.
    CreateExtension {
        /// The extension name.
        name: String,
        /// Whether `IF NOT EXISTS` was given.
        if_not_exists: bool,
    },
    /// `DROP EXTENSION`.
    DropExtension {
        /// The extension name.
        name: String,
        /// Whether `IF EXISTS` was given.
        if_exists: bool,
    },
    /// `CREATE SEQUENCE` (MEDULLA-ENGINE-PARITY-R013.2).
    CreateSequence {
        /// The sequence definition.
        def: medulla_tables::sequence::Sequence,
        /// Whether `IF NOT EXISTS` was given.
        if_not_exists: bool,
    },
    /// `DROP SEQUENCE` (MEDULLA-ENGINE-PARITY-R013.2).
    DropSequence {
        /// The sequence name.
        name: String,
        /// Whether `IF EXISTS` was given.
        if_exists: bool,
    },
    /// `CREATE TRIGGER` (MEDULLA-ENGINE-PARITY-R012.2): the spec carries the
    /// resolved machine.
    CreateTrigger {
        /// The trigger spec.
        spec: medulla_tables::trigger::TriggerSpec,
    },
    /// `DROP TRIGGER` (MEDULLA-ENGINE-PARITY-R012.2).
    DropTrigger {
        /// The table the trigger is on.
        table: String,
        /// The trigger name.
        name: String,
    },
    /// `CREATE FUNCTION`.
    CreateFunction {
        /// The function definition.
        function: StoredFunction,
        /// Whether `OR REPLACE` was given.
        or_replace: bool,
    },
    /// `DROP FUNCTION`.
    DropFunction {
        /// The function name.
        name: String,
        /// Whether `IF EXISTS` was given.
        if_exists: bool,
    },
    /// Index and hypertable registration: one variant so the shared dispatcher
    /// enumerates one catalog family per arm, and so every consumer that handles
    /// this family handles EXACTLY its members.
    IndexCatalog(IndexCatalogTxnOp),
    /// SQL:2023 SQL/PGQ property-graph catalog DDL, applied in THIS transaction
    /// alongside the table and view DDL it depends on. The family is ONE variant
    /// so it costs the shared dispatcher exactly one arm.
    PropertyGraphDdl(PropertyGraphTxnOp),
}

/// One index-catalog registration over an existing user table.
#[derive(Debug, Clone, PartialEq)]
pub enum IndexCatalogTxnOp {
    /// `CREATE INDEX … USING hnsw|ivfflat` — a pgvector ANN index.
    PutAnnIndex {
        /// The validated ANN index plan.
        plan: AnnIndexPlan,
    },
    /// `create_hypertable(...)` — a Timescale-compatible hypertable.
    PutHypertable {
        /// The validated hypertable plan.
        plan: HypertablePlan,
    },
    /// `CREATE [UNIQUE] INDEX` — an ordinary scalar index, optionally partial and
    /// over closed-set expressions (MEDULLA-ENGINE-PARITY-R010.2).
    PutSecondaryIndex {
        /// The validated scalar index plan.
        plan: IndexPlan,
    },
    /// Drop every ANN index registered on one column.
    DropAnnIndexesForColumn {
        /// The user table.
        table: String,
        /// The indexed column.
        column: String,
    },
    /// `DROP INDEX name` — the ANN or secondary index `name` on `table` (EH-352,
    /// MEDULLA-ENGINE-PARITY-R010.2).
    DropIndex {
        /// The user table the index is registered on.
        table: String,
        /// The index name.
        name: String,
    },
}

/// One SQL/PGQ property-graph catalog mutation. A property graph is a catalog
/// object of this same relational catalog, so these commit through the store's
/// ordinary SQL catalog write transaction — never a second store or database.
#[derive(Debug, Clone, PartialEq)]
pub enum PropertyGraphTxnOp {
    /// `CREATE PROPERTY GRAPH`. `owner` is the already-resolved concrete owner,
    /// never `CURRENT_USER` text; `tenant_scope` is the verified request scope,
    /// carried explicitly so it can be cross-checked against the definition's
    /// own rather than taken on trust from it.
    Create {
        /// The verified request scope.
        tenant_scope: String,
        /// The graph definition.
        definition: PropertyGraphDefinition,
        /// The concrete owner.
        owner: String,
    },
    /// `ALTER PROPERTY GRAPH`. `actor` resolves `OWNER TO CURRENT_USER` and
    /// `OWNER TO SESSION_USER`; `tenant_scope` is the verified request scope the
    /// statement was parsed under.
    Alter {
        /// The verified request scope.
        tenant_scope: String,
        /// The graph name.
        name: SqlName,
        /// Whether `IF EXISTS` was given.
        if_exists: bool,
        /// The alteration.
        action: AlterPropertyGraphAction,
        /// The verified principal running the statement.
        actor: String,
    },
    /// `DROP PROPERTY GRAPH`, under the verified request scope.
    Drop {
        /// The verified request scope.
        tenant_scope: String,
        /// The graphs to drop.
        names: Vec<SqlName>,
        /// Whether `IF EXISTS` was given.
        if_exists: bool,
        /// What happens to dependents.
        behavior: DropBehavior,
    },
    /// Add one exact verified principal to this stable graph object.
    GrantSelect {
        /// The verified request scope.
        tenant_scope: String,
        /// The graph name.
        name: SqlName,
        /// The graph object the grant was authorized against.
        expected_object_id: PropertyGraphObjectId,
        /// The principal granted `SELECT`.
        principal: String,
    },
    /// Remove one exact verified principal from this stable graph object.
    RevokeSelect {
        /// The verified request scope.
        tenant_scope: String,
        /// The graph name.
        name: SqlName,
        /// The graph object the revoke was authorized against.
        expected_object_id: PropertyGraphObjectId,
        /// The principal whose `SELECT` is removed.
        principal: String,
    },
}

impl PropertyGraphTxnOp {
    /// The verified request scope this operation was parsed under.
    pub fn tenant_scope(&self) -> &str {
        match self {
            Self::Create { tenant_scope, .. }
            | Self::Alter { tenant_scope, .. }
            | Self::Drop { tenant_scope, .. }
            | Self::GrantSelect { tenant_scope, .. }
            | Self::RevokeSelect { tenant_scope, .. } => tenant_scope,
        }
    }

    /// Lower a parsed property-graph statement onto its durable catalog
    /// operation and the command tag a route acknowledges it with.
    ///
    /// This lives beside the operation it builds so every route shares ONE
    /// mapping: `actor` is the verified principal, which becomes a new graph's
    /// owner and resolves `OWNER TO CURRENT_USER` / `OWNER TO SESSION_USER`.
    pub fn from_statement(
        statement: crate::property_graph::PropertyGraphStatement,
        actor: &str,
    ) -> (Self, &'static str) {
        use crate::property_graph::PropertyGraphStatement as Statement;
        match statement {
            Statement::Create(definition) => (
                Self::Create {
                    tenant_scope: definition.tenant_scope.clone(),
                    definition,
                    owner: actor.to_string(),
                },
                "CREATE PROPERTY GRAPH",
            ),
            Statement::Alter {
                tenant_scope,
                name,
                if_exists,
                action,
            } => (
                Self::Alter {
                    tenant_scope,
                    name,
                    if_exists,
                    action,
                    actor: actor.to_string(),
                },
                "ALTER PROPERTY GRAPH",
            ),
            Statement::Drop {
                tenant_scope,
                names,
                if_exists,
                behavior,
            } => (
                Self::Drop {
                    tenant_scope,
                    names,
                    if_exists,
                    behavior,
                },
                "DROP PROPERTY GRAPH",
            ),
        }
    }

    /// Bind a parsed privilege statement to the exact graph object resolved at
    /// the authority boundary. Persistence rejects a DROP/recreate race rather
    /// than applying a name-authorized grant to a replacement object.
    pub fn from_privilege_statement(
        statement: PropertyGraphPrivilegeStatement,
        tenant_scope: impl Into<String>,
        expected_object_id: PropertyGraphObjectId,
    ) -> (Self, &'static str) {
        let tenant_scope = tenant_scope.into();
        let principal = statement.principal;
        match statement.operation {
            PropertyGraphPrivilegeOperation::Grant => (
                Self::GrantSelect {
                    tenant_scope,
                    name: statement.name,
                    expected_object_id,
                    principal,
                },
                "GRANT",
            ),
            PropertyGraphPrivilegeOperation::Revoke => (
                Self::RevokeSelect {
                    tenant_scope,
                    name: statement.name,
                    expected_object_id,
                    principal,
                },
                "REVOKE",
            ),
        }
    }
}

/// A buffered multi-statement transaction (CONCEPT:MEDULLA-KG.query.register-each-user-table). `BEGIN` creates one;
/// each DDL/DML statement pushes a [`TxnOp`]; `COMMIT` applies them via
/// `TableStore::commit_txn` (one redb txn — all-or-nothing); `ROLLBACK` drops it.
#[derive(Debug, Clone, Default)]
pub struct TableTxn {
    /// The staged operations, in statement order.
    pub ops: Vec<TxnOp>,
    /// The snapshot pinned at `BEGIN` (MEDULLA-ENGINE-PARITY-R002.2): its
    /// `snapshot_seq` is the store `commit_seq` the client began at. `None` is an
    /// auto-commit statement, which has no earlier snapshot to conflict with.
    /// The read and write sets are filled from the rows the ops touch, at commit.
    pub footprint: Option<medulla_transaction_occ::occ::TxnFootprint>,
}

impl TableTxn {
    /// An empty transaction.
    pub fn new() -> Self {
        Self::default()
    }
    /// Stage one operation.
    pub fn push(&mut self, op: TxnOp) {
        self.ops.push(op);
    }
    /// Pin this transaction to the store's `commit_seq` seen at `BEGIN`.
    pub fn pin(&mut self, snapshot_seq: u64) {
        self.footprint = Some(medulla_transaction_occ::occ::TxnFootprint {
            snapshot_seq,
            ..Default::default()
        });
    }
}
