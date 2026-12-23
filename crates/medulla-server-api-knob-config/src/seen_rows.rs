//! The rows of a graph one caller sees, judged one by one (MEDULLA-IDENTITY-R760.22).
//!
//! A write that names its rows reads those and their neighbourhood, and nothing else of the
//! graph. [`SeenRows`] gives a check these rows as the caller sees them: a row it does not see,
//! or sees without its content, is absent, and so is every edge from or to it. The answer for
//! one row is that of [`GraphReadAuthority::hidden_rows`], which decides it for all of them.

use std::cell::{OnceCell, RefCell};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use medulla_graph_core::graph::{GraphCore, GraphRows};

use crate::caller_rows::{hide, seen_rows, StatementCaller};
use crate::carrier::GraphReadAuthority;
use crate::read_scope::{withheld_row, ReadCaller, UnitCell};
use crate::row_sight::{RowReads, RowSight};

/// See the module documentation. It belongs to one statement and is never kept: a right that is
/// taken away would still count in it.
pub struct SeenRows<'a> {
    core: &'a Arc<GraphCore>,
    graph: &'a str,
    reads: RowReads<'a>,
    caller: ReadCaller,
    /// Whether the caller is a `System` identity, which no row rule narrows.
    engine: bool,
    units: UnitCell,
    judged: RefCell<HashMap<String, bool>>,
    whole: OnceCell<Arc<GraphCore>>,
}

impl<'a> SeenRows<'a> {
    /// The rows of `core`, the complete graph `graph`, that the caller of `authority` sees. A
    /// statement with no verified caller is refused.
    pub fn of(
        authority: Option<&'a GraphReadAuthority>,
        core: &'a Arc<GraphCore>,
        graph: &'a str,
    ) -> Result<Self, String> {
        let authority = StatementCaller::verified(authority)?;
        authority.resolve_reach(core);
        Ok(Self {
            core,
            graph,
            reads: RowReads::new(core, authority),
            caller: ReadCaller::from_authority(Some(authority), graph),
            engine: !authority.row_level_security_active(),
            units: UnitCell::default(),
            judged: RefCell::default(),
            whole: OnceCell::new(),
        })
    }

    /// The complete graph, with the rows the caller does not see.
    pub fn complete(&self) -> &'a Arc<GraphCore> {
        self.core
    }

    /// Whether the caller sees the row and its content. A row the graph does not have is not
    /// hidden: no content is withheld.
    pub fn sees(&self, id: &str) -> bool {
        if let Some(seen) = self.judged.borrow().get(id) {
            return *seen;
        }
        let seen = self.judge(id);
        self.judged.borrow_mut().insert(id.to_string(), seen);
        seen
    }

    /// The caller of a statement over the rows `ids` alone: a `System` identity runs as the
    /// engine unless it lacks a marking of one of them (MEDULLA-IDENTITY-R944).
    pub fn caller_over(&self, ids: &[String]) -> StatementCaller<'a> {
        let authority = self.reads.authority;
        if self.engine && ids.iter().all(|id| self.sees(id)) {
            return StatementCaller::System;
        }
        StatementCaller::Verified {
            authority,
            graph: self.graph,
            graph_owner: None,
        }
    }

    fn judge(&self, id: &str) -> bool {
        // Asked before the row rules: none of them narrows the engine's own identity, and a row
        // another principal keeps to itself still counts in a check of the engine.
        if self.engine {
            return self.reads.engine_reads(id);
        }
        match self.reads.sight_of(id) {
            None => true,
            Some(RowSight::Full) => self.core.get_node_properties(id).is_none_or(|blob| {
                !withheld_row(&self.reads, &self.caller, &self.units, id, &blob)
            }),
            Some(RowSight::IdOnly(_) | RowSight::Hidden) => false,
        }
    }

    /// A copy of the graph without the rows the caller does not see, for a check that has to read
    /// all of it. It costs the whole graph and is made at most once.
    pub fn whole(&self) -> Result<Arc<GraphCore>, String> {
        if let Some(whole) = self.whole.get() {
            return Ok(Arc::clone(whole));
        }
        let whole = if self.engine {
            self.without_unread_rows()?
        } else {
            let caller =
                StatementCaller::of(Some(self.reads.authority), self.core, self.graph, None)?;
            seen_rows(caller, self.core)?
        };
        Ok(Arc::clone(self.whole.get_or_init(|| whole)))
    }
}

impl SeenRows<'_> {
    /// The graph without the rows the engine's own identity does not read: no row rule narrows
    /// it, so a row that a principal keeps to itself stays in.
    fn without_unread_rows(&self) -> Result<Arc<GraphCore>, String> {
        let mut unread: HashSet<String> = self.core.node_ids().into_iter().collect();
        unread.retain(|id| !self.sees(id));
        if unread.is_empty() {
            return Ok(Arc::clone(self.core));
        }
        let seen = GraphCore::from_snapshot(self.core.snapshot(), self.core.version())?;
        hide(&seen, &unread)?;
        Ok(Arc::new(seen))
    }
}

impl GraphRows for SeenRows<'_> {
    fn has_node(&self, id: &str) -> bool {
        self.core.has_node(id) && self.sees(id)
    }

    fn node_properties(&self, id: &str) -> Option<Vec<u8>> {
        self.sees(id)
            .then(|| self.core.get_node_properties(id))
            .flatten()
    }

    fn successors(&self, id: &str) -> Vec<String> {
        if !self.sees(id) {
            return Vec::new();
        }
        let mut others = self.core.get_successors(id).unwrap_or_default();
        others.retain(|other| self.sees(other));
        others
    }

    fn predecessors(&self, id: &str) -> Vec<String> {
        if !self.sees(id) {
            return Vec::new();
        }
        let mut others = self.core.get_predecessors(id).unwrap_or_default();
        others.retain(|other| self.sees(other));
        others
    }

    fn edge_properties(&self, source: &str, target: &str) -> Vec<Vec<u8>> {
        if self.sees(source) && self.sees(target) {
            self.core.get_edge_properties(source, target)
        } else {
            Vec::new()
        }
    }

    fn nodes_by_label(&self, label: &str) -> Vec<(String, Vec<u8>)> {
        let mut rows = self.core.get_nodes_by_label(label, 0);
        rows.retain(|(id, _)| self.sees(id));
        rows
    }
}

#[cfg(all(test, feature = "security"))]
#[path = "seen_rows_tests.rs"]
mod tests;
