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
use crate::rows_touched::RowsRead;

/// Rows that a commit will write over a graph, which the statements after it in the same commit
/// read in place of the stored ones (MEDULLA-TYPED-PACKS-R106.13).
#[derive(Clone, Default)]
pub struct StagedRows {
    /// The rows as they will be.
    pub rows: Arc<GraphCore>,
    /// The nodes `rows` decides about. One that `rows` does not have is removed.
    pub nodes: HashSet<String>,
    /// The pairs of nodes whose edges, from the first to the second, `rows` decides about.
    pub edges: HashSet<(String, String)>,
}

impl StagedRows {
    /// The complete graph with these rows in it.
    fn written_over(&self, core: &GraphCore) -> Result<Arc<GraphCore>, String> {
        let after = GraphCore::from_snapshot(core.snapshot(), core.version())?;
        for id in &self.nodes {
            match self.rows.get_node_properties(id) {
                Some(properties) => after.add_node_no_ledger(id.clone(), properties),
                None => after.remove_node(id.clone()),
            }
        }
        for (source, target) in &self.edges {
            after.remove_edge_scoped(source.clone(), target.clone(), None);
            for properties in self.rows.get_edge_properties(source, target) {
                after.add_edge_no_ledger(source.clone(), target.clone(), properties)?;
            }
        }
        Ok(Arc::new(after))
    }
}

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
    read: RefCell<RowsRead>,
    staged: Option<StagedRows>,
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
            read: RefCell::default(),
            staged: None,
            whole: OnceCell::new(),
        })
    }

    /// The same caller over the graph as it will be with `staged`, which it wrote itself: whether
    /// it sees a row follows from the row the graph holds.
    pub fn over(mut self, staged: StagedRows) -> Self {
        self.staged = Some(staged);
        self
    }

    /// The staged rows, when they decide about the node.
    fn staged_node(&self, id: &str) -> Option<&GraphCore> {
        let staged = self.staged.as_ref()?;
        staged.nodes.contains(id).then_some(staged.rows.as_ref())
    }

    fn holds(&self, id: &str) -> bool {
        self.staged_node(id).unwrap_or(self.core).has_node(id)
    }

    fn content_of(&self, id: &str) -> Option<Vec<u8>> {
        self.staged_node(id)
            .unwrap_or(self.core)
            .get_node_properties(id)
    }

    /// The nodes at the other end of the edges that leave `id` or, with `entering`, enter it.
    fn beside(&self, id: &str, entering: bool) -> Vec<String> {
        let of = |core: &GraphCore| {
            let others = if entering {
                core.get_predecessors(id)
            } else {
                core.get_successors(id)
            };
            others.unwrap_or_default()
        };
        let mut others = of(self.core);
        if let Some(staged) = &self.staged {
            let decided = |other: &String| {
                let pair = if entering {
                    (other.clone(), id.to_string())
                } else {
                    (id.to_string(), other.clone())
                };
                staged.edges.contains(&pair)
            };
            others.retain(|other| !decided(other) && self.holds(other));
            others.extend(of(&staged.rows).into_iter().filter(decided));
        }
        others
    }

    /// The complete stored graph, with the rows the caller does not see.
    pub fn complete(&self) -> &'a Arc<GraphCore> {
        self.core
    }

    /// What this statement read so far.
    pub fn read(&self) -> RowsRead {
        self.read.borrow().clone()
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
        self.read.borrow_mut().all();
        if let Some(whole) = self.whole.get() {
            return Ok(Arc::clone(whole));
        }
        let complete = match &self.staged {
            Some(staged) => staged.written_over(self.core)?,
            None => Arc::clone(self.core),
        };
        let whole = if self.engine {
            self.without_unread_rows(&complete)?
        } else {
            let caller =
                StatementCaller::of(Some(self.reads.authority), &complete, self.graph, None)?;
            seen_rows(caller, &complete)?
        };
        Ok(Arc::clone(self.whole.get_or_init(|| whole)))
    }
}

impl SeenRows<'_> {
    /// `core` without the rows the engine's own identity does not read: no row rule narrows
    /// it, so a row that a principal keeps to itself stays in.
    fn without_unread_rows(&self, core: &Arc<GraphCore>) -> Result<Arc<GraphCore>, String> {
        let mut unread: HashSet<String> = core.node_ids().into_iter().collect();
        unread.retain(|id| !self.sees(id));
        if unread.is_empty() {
            return Ok(Arc::clone(core));
        }
        let seen = GraphCore::from_snapshot(core.snapshot(), core.version())?;
        hide(&seen, &unread)?;
        Ok(Arc::new(seen))
    }
}

impl GraphRows for SeenRows<'_> {
    fn has_node(&self, id: &str) -> bool {
        self.read.borrow_mut().content(id);
        self.holds(id) && self.sees(id)
    }

    fn node_properties(&self, id: &str) -> Option<Vec<u8>> {
        self.read.borrow_mut().content(id);
        self.sees(id).then(|| self.content_of(id)).flatten()
    }

    fn successors(&self, id: &str) -> Vec<String> {
        self.read.borrow_mut().leaving(id);
        if !self.sees(id) {
            return Vec::new();
        }
        let mut others = self.beside(id, false);
        others.retain(|other| self.sees(other));
        others
    }

    fn predecessors(&self, id: &str) -> Vec<String> {
        self.read.borrow_mut().entering(id);
        if !self.sees(id) {
            return Vec::new();
        }
        let mut others = self.beside(id, true);
        others.retain(|other| self.sees(other));
        others
    }

    fn edge_properties(&self, source: &str, target: &str) -> Vec<Vec<u8>> {
        self.read.borrow_mut().between(source, target);
        if !self.sees(source) || !self.sees(target) {
            return Vec::new();
        }
        match &self.staged {
            Some(staged)
                if staged
                    .edges
                    .contains(&(source.to_string(), target.to_string())) =>
            {
                staged.rows.get_edge_properties(source, target)
            }
            Some(_) if !self.holds(source) || !self.holds(target) => Vec::new(),
            _ => self.core.get_edge_properties(source, target),
        }
    }

    fn nodes_by_label(&self, label: &str) -> Vec<(String, Vec<u8>)> {
        self.read.borrow_mut().all();
        let mut rows = self.core.get_nodes_by_label(label, 0);
        if let Some(staged) = &self.staged {
            rows.retain(|(id, _)| !staged.nodes.contains(id));
            // The rows were staged without a word to the label index.
            staged.rows.mark_dirty();
            let mut own = staged.rows.get_nodes_by_label(label, 0);
            own.retain(|(id, _)| staged.nodes.contains(id));
            rows.append(&mut own);
        }
        rows.retain(|(id, _)| self.sees(id));
        rows
    }
}

#[cfg(all(test, feature = "security"))]
#[path = "seen_rows_tests.rs"]
mod tests;
