//! The stored rows of a graph and what they are found by (MEDULLA-FEDERATED-QUERY-R768.7).
//!
//! One sorted map of a graph holds its nodes, its edges, the values they are found by, the sets
//! of rights keys and the counts. [`GraphWrite`] is the only way to write a row, and it writes
//! all of it in the transaction of the row. [`StoredRows`] reads the rows as one read transaction
//! sees them, [`NodeRows`] and [`EdgeRows`] as an open write does.

mod file;
mod keys;
mod pack;
pub mod reads;
mod rows;
mod tables;
mod tree;

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Mutex;

use medulla_row_guards::governance_guard::refuse_governance_row;
use medulla_storage::{GraphShardOwner, ScopedRead};
use medulla_storage_recovery::shard_tables::{GRAPH_BLOCKS, GRAPH_HEADS, GRAPH_PIECES};
use medulla_transaction::AdmittedOwnerWrite;

use super::store_types::{DurableCrypto, StoreCipher};
use super::unreadable::NodeUnreadable;
use pack::Fault;
use rows::{Entries, Stored, Writing, Written};
use tables::{Pages, ReadPages, WritePages};
use tree::{Changes, Opened, Tree};

pub use file::{each_node_of_file, graphs_of_file};
pub use keys::{Label, NodeNumber, Symbol, ValueKind};
pub use rows::{EdgeKey, EdgeRow, Properties};

/// The changes a write holds in memory before it stores them, still unseen by any reader.
const HELD_BYTES: usize = 16 << 20;

/// The key of a store; blocks are sealed whole.
#[derive(Clone)]
struct Cipher(StoreCipher);

impl Cipher {
    fn of(crypto: DurableCrypto<'_>) -> Self {
        Self(crypto.owned())
    }

    fn seal(&self, plain: &[u8]) -> Vec<u8> {
        self.0.as_crypto().seal(plain).into_owned()
    }

    fn open(&self, sealed: &[u8]) -> Result<Vec<u8>, Fault> {
        self.0.as_crypto().open(sealed).map_err(Fault::Unopened)
    }
}

impl<P: Pages> Entries for Tree<'_, P> {
    fn get(&self, key: &[u8]) -> Result<Option<Vec<u8>>, Fault> {
        Tree::get(self, key)
    }

    fn each(
        &self,
        prefix: &[u8],
        from: &[u8],
        show: &mut dyn FnMut(&[u8], &[u8]) -> Result<bool, Fault>,
    ) -> Result<(), Fault> {
        self.each_over(prefix, from, &Changes::new(), show)
    }
}

impl<P: Pages> Stored for Tree<'_, P> {
    fn each_over(
        &self,
        prefix: &[u8],
        from: &[u8],
        over: &Changes,
        show: &mut dyn FnMut(&[u8], &[u8]) -> Result<bool, Fault>,
    ) -> Result<(), Fault> {
        let from = [prefix, from].concat();
        self.scan(&from, &keys::after(prefix), over, &mut |key, value| {
            show(&key[prefix.len()..], value)
        })
    }
}

/// One graph inside an admitted write: its owner tables, and its rows.
pub struct GraphWrite<'g> {
    write: AdmittedOwnerWrite<'g, GraphShardOwner>,
    version: u64,
    /// The meaning of the write is a removal: nothing of what it replaces stays either.
    removal: Cell<bool>,
    written: RefCell<Written>,
    cipher: RefCell<Option<Cipher>>,
    opened: Mutex<Opened>,
}

impl<'g> std::ops::Deref for GraphWrite<'g> {
    type Target = AdmittedOwnerWrite<'g, GraphShardOwner>;

    fn deref(&self) -> &Self::Target {
        &self.write
    }
}

impl<'g> GraphWrite<'g> {
    /// `version` is the version the graph has when the write is committed. A `removal` leaves
    /// nothing of what it replaces in a piece, as every erased row or property does by itself.
    pub(super) fn new(
        write: AdmittedOwnerWrite<'g, GraphShardOwner>,
        version: u64,
        removal: bool,
    ) -> Self {
        Self {
            write,
            version,
            removal: Cell::new(removal),
            written: RefCell::default(),
            cipher: RefCell::default(),
            opened: Mutex::default(),
        }
    }

    /// The rows of the graph. As with every table, the ones opened before have to be gone.
    pub fn rows(
        &self,
        crypto: DurableCrypto<'_>,
    ) -> Result<(NodeRows<'_, 'g>, EdgeRows<'_, 'g>), String> {
        let cipher = Cipher::of(crypto);
        *self.cipher.borrow_mut() = Some(cipher.clone());
        let pages = self.pages()?;
        let rows = Rc::new(OpenRows {
            name: pages.heads.scope_key().to_string(),
            pages: RefCell::new(pages),
            cipher,
            graph: self,
        });
        Ok((NodeRows(Rc::clone(&rows)), EdgeRows(rows)))
    }

    /// The node rows alone.
    pub fn nodes(&self, crypto: DurableCrypto<'_>) -> Result<NodeRows<'_, 'g>, String> {
        Ok(self.rows(crypto)?.0)
    }

    fn pages(&self) -> Result<WritePages<'_>, String> {
        Ok(WritePages {
            blocks: self.write.open_scoped_table(GRAPH_BLOCKS)?,
            heads: self.write.open_scoped_table(GRAPH_HEADS)?,
            pieces: self.write.open_scoped_table(GRAPH_PIECES)?,
        })
    }

    /// Bring every change that waits in a piece into the blocks, so that no value stays that a
    /// later write replaced. The scrub and the backup do it.
    pub fn fold_rows(&self, crypto: DurableCrypto<'_>) -> Result<(), String> {
        let cipher = Cipher::of(crypto);
        let mut pages = self.pages()?;
        store(&mut pages, &cipher, self)?;
        let mut tree = Tree {
            pages: &mut pages,
            cipher: &cipher,
            opened: &self.opened,
        };
        Ok(tree.fold_all()?)
    }

    fn forget_changes(&self) -> Result<(), String> {
        *self.written.borrow_mut() = Written::default();
        let mut opened = self.opened.lock().map_err(|error| error.to_string())?;
        opened.forget();
        Ok(())
    }

    /// Store what the write changed and close the admission.
    pub(super) fn finish(self) -> Result<(), String> {
        let cipher = self.cipher.borrow().clone();
        if let Some(cipher) = cipher {
            let mut pages = self.pages()?;
            store(&mut pages, &cipher, &self)?;
        }
        self.write.finish_owner()
    }
}

fn store(pages: &mut WritePages<'_>, cipher: &Cipher, graph: &GraphWrite<'_>) -> Result<(), Fault> {
    let mut written = graph.written.borrow_mut();
    let opened = &graph.opened;
    Writing {
        stored: Tree {
            pages: &*pages,
            cipher,
            opened,
        },
        written: &mut written,
        version: graph.version,
    }
    .settle()?;
    let changes = std::mem::take(&mut written.changes);
    let erased = std::mem::take(&mut written.erased) | graph.removal.get();
    written.held = 0;
    Tree {
        pages,
        cipher,
        opened,
    }
    .write(changes, erased)
}

struct OpenRows<'w, 'g> {
    name: String,
    pages: RefCell<WritePages<'w>>,
    cipher: Cipher,
    graph: &'w GraphWrite<'g>,
}

impl<'w> OpenRows<'w, '_> {
    fn with<T, E>(
        &self,
        run: impl FnOnce(&mut Writing<'_, Tree<'_, &WritePages<'w>>>) -> Result<T, E>,
    ) -> Result<T, E> {
        let pages = self.pages.borrow();
        run(&mut Writing {
            stored: Tree {
                pages: &*pages,
                cipher: &self.cipher,
                opened: &self.graph.opened,
            },
            written: &mut self.graph.written.borrow_mut(),
            version: self.graph.version,
        })
    }

    fn change(
        &self,
        run: impl FnOnce(&mut Writing<'_, Tree<'_, &WritePages<'w>>>) -> Result<(), Fault>,
    ) -> Result<(), String> {
        self.with(run)?;
        if self.graph.written.borrow().held < HELD_BYTES {
            return Ok(());
        }
        let mut pages = self.pages.borrow_mut();
        Ok(store(&mut pages, &self.cipher, self.graph)?)
    }
}

/// The node rows of a graph as an open write sees them, its own changes included.
pub struct NodeRows<'w, 'g>(Rc<OpenRows<'w, 'g>>);

/// The edge rows of a graph as an open write sees them, its own changes included.
pub struct EdgeRows<'w, 'g>(Rc<OpenRows<'w, 'g>>);

/// What a node holds, or why that can not be read.
pub type NodeContent = Result<Properties, NodeUnreadable>;

/// The fault of reading one node, with its name where a block is the reason.
fn content(graph: &str, id: &str, read: Result<Properties, Fault>) -> Result<NodeContent, String> {
    match read {
        Ok(properties) => Ok(Ok(properties)),
        Err(Fault::Unopened(cause)) => Ok(Err(NodeUnreadable::new(graph, id, cause))),
        Err(fault) => Err(fault.into()),
    }
}

fn node(
    graph: &str,
    id: &str,
    read: Result<Option<Properties>, Fault>,
) -> Result<Option<Properties>, String> {
    let Some(read) = read.transpose() else {
        return Ok(None);
    };
    Ok(Some(content(graph, id, read)??))
}

fn next_nodes(
    rows: &impl Entries,
    graph: &str,
    from: &str,
    most: usize,
) -> Result<Vec<(String, NodeContent)>, String> {
    let found = rows::next_nodes(rows, from, most)?;
    let named = |(id, read)| Ok((String::clone(&id), content(graph, &id, read)?));
    found.into_iter().map(named).collect()
}

/// How many nodes a walk over all of them reads together.
const TOGETHER: usize = 1024;

/// Show the nodes from `from` on in the order of their ids, until `show` answers `false`.
fn each_node(
    from: &str,
    mut next: impl FnMut(&str) -> Result<Vec<(String, NodeContent)>, String>,
    mut show: impl FnMut(&str, NodeContent) -> Result<bool, String>,
) -> Result<(), String> {
    let mut from = from.to_owned();
    loop {
        let page = next(&from)?;
        let whole = page.len() == TOGETHER;
        if let Some((last, _)) = page.last() {
            from = format!("{last}\0");
        }
        for (id, read) in page {
            if !show(&id, read)? {
                return Ok(());
            }
        }
        if !whole {
            return Ok(());
        }
    }
}

fn holds(rows: &impl Entries, id: &str) -> Result<bool, Fault> {
    let Some(node) = rows::number_of(rows, id)? else {
        return Ok(false);
    };
    // An edge keeps its two ends, so a name alone does not say it.
    Ok(rows::row(rows, node)?.is_some_and(|row| row.properties.is_some()))
}

impl NodeRows<'_, '_> {
    /// The name of the graph in the tables of its shard.
    pub fn graph(&self) -> &str {
        &self.0.name
    }

    /// The properties of the node `id`.
    pub fn get(&self, id: &str) -> Result<Option<Properties>, String> {
        self.0
            .with(|rows| node(&self.0.name, id, rows.properties(id)))
    }

    /// Whether the graph holds the node `id`.
    pub fn holds(&self, id: &str) -> Result<bool, String> {
        Ok(self.0.with(|rows| holds(rows, id))?)
    }

    /// Store a node. Every write of every caller passes here, so the form of a row is judged
    /// here: it is a property map (MEDULLA-UNIFIED-DATA-PLANE-R798.4).
    pub fn insert(&self, id: &str, properties: &[u8]) -> Result<(), String> {
        self.0.cipher.0.as_crypto().check_node(id, properties)?;
        self.put(id, properties)
    }

    /// [`Self::insert`] for a row that a store held already, from a checkpoint or a backup: one of
    /// an earlier form is kept as it is.
    pub fn insert_kept(&self, id: &str, properties: &[u8]) -> Result<(), String> {
        self.0
            .cipher
            .0
            .as_crypto()
            .check_kept_node(id, properties)?;
        self.put(id, properties)
    }

    fn put(&self, id: &str, properties: &[u8]) -> Result<(), String> {
        let open = refuse_governance_row(id, Some(properties)).is_ok();
        self.0.change(|rows| rows.put_node(id, properties, open))
    }

    /// Whether this write put the node `id`, and it is no governance record. `false` says nothing:
    /// [`Self::get`] answers.
    pub fn is_open_end(&self, id: &str) -> bool {
        let open = self.0.with(|rows| Ok::<_, Fault>(rows.is_open_end(id)));
        open.is_ok_and(|open| open)
    }

    /// Erase a node.
    pub fn remove(&self, id: &str) -> Result<(), String> {
        self.0.change(|rows| rows.remove_node(id))
    }

    /// One of the commands of this write removes something: nothing of what the write replaces
    /// stays either.
    pub fn is_a_removal(&self) {
        self.0.graph.removal.set(true);
    }

    /// Remove every row of the graph, the edges too.
    pub fn clear(&self) -> Result<(), String> {
        self.0.graph.forget_changes()?;
        Ok(self.0.pages.borrow_mut().clear()?)
    }

    /// The next nodes in the order of their ids, at most `most`, `from` the first possible one.
    pub fn next(&self, from: &str, most: usize) -> Result<Vec<(String, NodeContent)>, String> {
        self.0
            .with(|rows| next_nodes(rows, &self.0.name, from, most))
    }

    /// Show every node in the order of the ids, until `show` answers `false`.
    pub fn each(
        &self,
        show: impl FnMut(&str, NodeContent) -> Result<bool, String>,
    ) -> Result<(), String> {
        each_node("", |from| self.next(from, TOGETHER), show)
    }
}

impl EdgeRows<'_, '_> {
    /// The edges from `source` to `target`, in the order of their ordinals.
    pub fn between(&self, source: &str, target: &str) -> Result<Vec<EdgeRow>, String> {
        Ok(self.0.with(|rows| between(rows, source, target))?)
    }

    /// The ordinal after the last one between the two ends.
    pub fn next_ordinal(&self, source: &str, target: &str) -> Result<u32, String> {
        let last = self.0.with(|rows| rows.last_ordinal(source, target));
        match last?.map(|last| last.checked_add(1)) {
            None => Ok(0),
            Some(next) => next.ok_or_else(|| "edge ordinal space exhausted".to_string()),
        }
    }

    /// Store an edge under its ordinal. Its properties are a map, as those of a node.
    pub fn insert(
        &self,
        (source, target, ordinal): (&str, &str, u32),
        properties: &[u8],
    ) -> Result<(), String> {
        let crypto = self.0.cipher.0.as_crypto();
        crypto.check_edge(source, target, properties)?;
        self.0
            .change(|rows| rows.put_edge(source, target, ordinal, properties))
    }

    /// [`Self::insert`] for a row that a store held already.
    pub fn insert_kept(
        &self,
        (source, target, ordinal): (&str, &str, u32),
        properties: &[u8],
    ) -> Result<(), String> {
        let crypto = self.0.cipher.0.as_crypto();
        crypto.check_kept_edge(source, target, properties)?;
        self.0
            .change(|rows| rows.put_edge(source, target, ordinal, properties))
    }

    /// Erase an edge.
    pub fn remove(&self, (source, target, ordinal): (&str, &str, u32)) -> Result<(), String> {
        self.0
            .change(|rows| rows.remove_edge(source, target, ordinal))
    }

    /// The edges that go out of the node `id` or come to it.
    pub fn of(&self, id: &str) -> Result<Vec<EdgeKey>, String> {
        let found = self.0.with(|rows| {
            let Some(node) = rows::number_of(rows, id)? else {
                return Ok(Vec::new());
            };
            let mut found = Vec::new();
            for (target, _, edge) in rows::edges_out(rows, node)? {
                found.push((id.to_owned(), id_of(rows, target)?, edge.ordinal));
            }
            for (source, _, ordinal) in rows::edges_in(rows, node)? {
                if source != node {
                    found.push((id_of(rows, source)?, id.to_owned(), ordinal));
                }
            }
            Ok::<_, Fault>(found)
        });
        Ok(found?)
    }
}

fn id_of(rows: &impl Entries, node: NodeNumber) -> Result<String, Fault> {
    Ok(rows::row(rows, node)?.ok_or_else(pack::damaged)?.id)
}

fn between(rows: &impl Entries, source: &str, target: &str) -> Result<Vec<EdgeRow>, Fault> {
    let ends = (
        rows::number_of(rows, source)?,
        rows::number_of(rows, target)?,
    );
    let (Some(source), Some(target)) = ends else {
        return Ok(Vec::new());
    };
    let found = rows::edges_between(rows, source, target)?;
    Ok(found.into_iter().map(|(_, edge)| edge).collect())
}

/// The rows of a graph as one read transaction sees them.
pub struct StoredRows {
    name: String,
    pages: ReadPages,
    cipher: Cipher,
    opened: Mutex<Opened>,
}

impl StoredRows {
    /// The rows of the graph that `read` was issued for.
    pub fn open(
        read: &ScopedRead<'_, GraphShardOwner>,
        crypto: DurableCrypto<'_>,
    ) -> Result<Self, String> {
        let pages = ReadPages {
            blocks: read.scoped_owner_table(GRAPH_BLOCKS)?,
            heads: read.scoped_owner_table(GRAPH_HEADS)?,
            pieces: read.scoped_owner_table(GRAPH_PIECES)?,
        };
        Ok(Self {
            name: pages.heads.scope_key().to_string(),
            pages,
            cipher: Cipher::of(crypto),
            opened: Mutex::default(),
        })
    }

    /// Whether a change waits outside its block, so that a replaced value can still be stored.
    pub fn changes_wait(&self) -> Result<bool, String> {
        let graph = self.pages.pieces.scope_key();
        let mut waiting = self
            .pages
            .pieces
            .range_inclusive((graph, 0, 0), (graph, u64::MAX, u64::MAX))?;
        waiting
            .next()
            .transpose()
            .map(|piece| piece.is_some())
            .map_err(|error| error.to_string())
    }

    fn tree(&self) -> Tree<'_, &ReadPages> {
        Tree {
            pages: &self.pages,
            cipher: &self.cipher,
            opened: &self.opened,
        }
    }

    /// The properties of the node `id`.
    pub fn get(&self, id: &str) -> Result<Option<Properties>, String> {
        let read = rows::node(&self.tree(), id);
        node(
            &self.name,
            id,
            read.map(|row| row.and_then(|row| row.properties)),
        )
    }

    /// Whether the graph holds the node `id`.
    pub fn holds(&self, id: &str) -> Result<bool, String> {
        Ok(holds(&self.tree(), id)?)
    }

    /// The next nodes in the order of their ids, at most `most`, `from` the first possible one.
    pub fn next(&self, from: &str, most: usize) -> Result<Vec<(String, NodeContent)>, String> {
        next_nodes(&self.tree(), &self.name, from, most)
    }

    /// [`Self::next`] for the scrub: a block on the way to the rows that can not be opened is a
    /// finding about the graph.
    pub fn next_or_finding(
        &self,
        from: &str,
        most: usize,
    ) -> Result<Result<Vec<(String, NodeContent)>, NodeUnreadable>, String> {
        match rows::next_nodes(&self.tree(), from, most) {
            Ok(found) => found
                .into_iter()
                .map(|(id, read)| Ok((String::clone(&id), content(&self.name, &id, read)?)))
                .collect::<Result<_, String>>()
                .map(Ok),
            Err(Fault::Unopened(cause)) => Ok(Err(NodeUnreadable::new(&self.name, "", cause))),
            Err(Fault::Other(error)) => Err(error),
        }
    }

    /// Show every node in the order of the ids, until `show` answers `false`.
    pub fn each(
        &self,
        show: impl FnMut(&str, NodeContent) -> Result<bool, String>,
    ) -> Result<(), String> {
        each_node("", |from| self.next(from, TOGETHER), show)
    }

    /// The edges from `source` to `target`, in the order of their ordinals.
    pub fn edges_between(&self, source: &str, target: &str) -> Result<Vec<EdgeRow>, String> {
        Ok(between(&self.tree(), source, target)?)
    }

    /// The edges that go out of the node `id` with their second end, in the order of its id.
    pub fn edges_from(&self, id: &str) -> Result<Vec<(String, EdgeRow)>, String> {
        let tree = self.tree();
        let Some(node) = rows::number_of(&tree, id)? else {
            return Ok(Vec::new());
        };
        let mut edges = Vec::new();
        for (target, _, edge) in rows::edges_out(&tree, node)? {
            edges.push((id_of(&tree, target)?, edge));
        }
        edges.sort_by(|(a, one), (b, other)| (a, one.ordinal).cmp(&(b, other.ordinal)));
        Ok(edges)
    }

    /// The first name after `id` that a node or an end of an edge has.
    pub fn name_after(&self, id: &str) -> Result<Option<String>, String> {
        let mut next = None;
        self.tree()
            .each(&[keys::NAME], format!("{id}\0").as_bytes(), &mut |id, _| {
                next = Some(String::from_utf8(id.to_vec()).map_err(|_| pack::damaged())?);
                Ok(false)
            })?;
        Ok(next)
    }

    /// The next edges after the edge `after`, at most `most`: in the order of the id of their
    /// first end, and there by relation, second end and ordinal.
    pub fn next_edges(
        &self,
        after: Option<(&str, &str, u32)>,
        most: usize,
    ) -> Result<Vec<(String, String, EdgeRow)>, String> {
        Ok(rows::next_edges(&self.tree(), after, most)?)
    }

    /// Show every edge in the order of [`Self::next_edges`].
    pub fn each_edge(
        &self,
        mut show: impl FnMut(String, String, EdgeRow) -> Result<(), String>,
    ) -> Result<(), String> {
        let mut last: Option<EdgeKey> = None;
        loop {
            let after = last
                .as_ref()
                .map(|(a, b, ordinal)| (a.as_str(), b.as_str(), *ordinal));
            let page = self.next_edges(after, TOGETHER)?;
            let whole = page.len() == TOGETHER;
            if let Some((source, target, edge)) = page.last() {
                last = Some((source.clone(), target.clone(), edge.ordinal));
            }
            for (source, target, edge) in page {
                show(source, target, edge)?;
            }
            if !whole {
                return Ok(());
            }
        }
    }
}

#[cfg(test)]
mod tests;
