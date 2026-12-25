//! Relations the engine answers from records of its own (MEDULLA-TYPED-PACKS-R106.17).
//!
//! They stand beside the tables of a caller in a read, hold no row themselves and are never
//! written: a statement reads the records it asks for, at one state of their store. Which rows the
//! caller may see is decided before a row exists.

use crate::schema::{Cell, TableSchema};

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

    /// The rows of `relation`, with the cells in the order of its schema. Every scan of one
    /// statement sees the same state.
    fn scan(&self, relation: &str, scan: &SystemScan) -> Result<Vec<Vec<Cell>>, String>;
}
