//! Relations the engine answers from records of its own (MEDULLA-TYPED-PACKS-R106.17).
//!
//! They stand beside the tables of a caller in a read, hold no row themselves and are never
//! written: a statement reads the records it asks for, at one state of their store. Which rows the
//! caller may see is decided before a row exists.

use crate::schema::{Cell, TableSchema};

/// The relations of the graph a statement runs over.
pub const GRAPH_RELATION_NAMES: &[&str] = &["nodes", "edges"];

/// The read-only relations every served SQL projection carries beside the caller's own
/// tables — the decision record views (EH-066).
pub const READ_ONLY_RELATION_NAMES: &[&str] = &[
    "decisions",
    "decision_evaluations",
    "decision_resolutions",
    // EH-394..EH-397: retrieval learning over the same visible log.
    "decision_retrieval_outcomes",
    "decision_hard_negatives",
    "decision_source_trust",
    "decision_class_usage",
    "decision_proven_paths",
    "decision_pointers",
    // EH-525: learned reputations over the same visible log.
    "reputation",
];

/// The relations the engine answers from the records of the connector packs, one row for each
/// connector, member and agent template. A statement that names none of them reads nothing of them.
pub const CATALOG_RELATION_NAMES: &[&str] = &[
    "connectors",
    "connector_tools",
    "connector_prompts",
    "connector_resources",
    "connector_skills",
    "agent_templates",
    "agent_template_tools",
];

/// How the names of the relations of the identity store begin (`__identity__users`, …).
pub const IDENTITY_RELATION_PREFIX: &str = "__identity__";

/// Whether `name` belongs to a relation of the engine, in any case. No table, view, rename or copy
/// takes such a name. This is the one list: the language, the store and the projection of a read
/// ask here.
pub fn is_reserved_relation(name: &str) -> bool {
    let prefix = name.get(..IDENTITY_RELATION_PREFIX.len());
    [
        GRAPH_RELATION_NAMES,
        READ_ONLY_RELATION_NAMES,
        CATALOG_RELATION_NAMES,
    ]
    .iter()
    .flat_map(|names| names.iter())
    .any(|reserved| name.eq_ignore_ascii_case(reserved))
        || prefix.is_some_and(|prefix| prefix.eq_ignore_ascii_case(IDENTITY_RELATION_PREFIX))
}

/// Refuse a table or view of a tenant that takes the name of a relation of the engine.
pub fn refuse_reserved_relation(name: &str) -> Result<(), String> {
    if is_reserved_relation(name) {
        return Err(format!(
            "`{name}` is a reserved table name: a relation of the engine has it"
        ));
    }
    Ok(())
}

/// What one scan asks of a relation.
#[derive(Debug, Clone, Default)]
pub struct SystemScan {
    /// The columns, by position, the statement reads. The others may be null in the answer.
    pub columns: Vec<usize>,
    /// Text columns the statement compares with one value, by position. The answer may hold more
    /// rows than these: the comparison is made again above the scan.
    pub equal: Vec<(usize, String)>,
    /// The most rows the statement can use.
    pub limit: Option<usize>,
}

impl SystemScan {
    /// Whether the statement reads `column`.
    pub fn wants(&self, column: usize) -> bool {
        self.columns.contains(&column)
    }

    /// The value the statement asks of `column`, when it asks for one.
    pub fn equal_to(&self, column: usize) -> Option<&str> {
        let mut asked = self.equal.iter();
        asked
            .find(|(asked, _)| *asked == column)
            .map(|(_, value)| value.as_str())
    }
}

/// The relations of one caller for one statement.
pub trait SystemRelations: std::fmt::Debug + Send + Sync {
    /// The schema of each relation.
    fn schemas(&self) -> Vec<TableSchema>;

    /// Refuse a caller who may not read the relations.
    fn admit(&self) -> Result<(), String>;

    /// The rows of `relation`, with the cells in the order of its schema. Every scan of one
    /// statement sees the same state.
    fn scan(&self, relation: &str, scan: &SystemScan) -> Result<Vec<Vec<Cell>>, String>;
}
