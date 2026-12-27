//! The rows of one graph over the sorted map: one place writes a row and everything that is found
//! by it, so none of the two can be behind the other (MEDULLA-FEDERATED-QUERY-R768.7).

use std::collections::{BTreeMap, BTreeSet, HashMap};

use sha2::{Digest as _, Sha256};

use super::keys::*;
use super::pack::{damaged, put_number, take_bytes, take_number, Fault};
use super::tree::Changes;

/// The properties of a row as they were written, a MessagePack map.
pub type Properties = Vec<u8>;

/// The sorted map as a reader or an open write sees it.
pub(super) trait Entries {
    fn get(&self, key: &[u8]) -> Result<Option<Vec<u8>>, Fault>;

    /// Show the entries whose key begins with `prefix`, from `prefix` and `from` onward, until
    /// `show` answers `false`. A key is shown without the prefix.
    fn each(
        &self,
        prefix: &[u8],
        from: &[u8],
        show: &mut dyn FnMut(&[u8], &[u8]) -> Result<bool, Fault>,
    ) -> Result<(), Fault>;

    /// Whether an entry begins with `prefix`.
    fn any(&self, prefix: &[u8]) -> Result<bool, Fault> {
        let mut any = false;
        self.each(prefix, &[], &mut |_, _| {
            any = true;
            Ok(false)
        })?;
        Ok(any)
    }
}

/// The sorted map without the changes of an open write.
pub(super) trait Stored: Entries {
    /// As [`Entries::each`], with `over` in place of what is stored.
    fn each_over(
        &self,
        prefix: &[u8],
        from: &[u8],
        over: &Changes,
        show: &mut dyn FnMut(&[u8], &[u8]) -> Result<bool, Fault>,
    ) -> Result<(), Fault>;
}

/// A stored node.
pub(super) struct Row {
    pub(super) id: String,
    /// The version of the graph whose write left it so.
    pub(super) version: u64,
    pub(super) label: Label,
    /// `None` for a node that is only the end of an edge.
    pub(super) properties: Option<Properties>,
}

impl Row {
    fn read(stored: &[u8]) -> Result<Self, Fault> {
        let mut rest = stored;
        let length = take_number(&mut rest)?;
        let id = String::from_utf8(take_bytes(&mut rest, length)?.to_vec());
        let id = id.map_err(|_| damaged())?;
        let version = take_number(&mut rest)?;
        let label = u32::try_from(take_number(&mut rest)?).map_err(|_| damaged())?;
        let (is_row, rest) = rest.split_first().ok_or_else(damaged)?;
        Ok(Self {
            id,
            version,
            label,
            properties: (*is_row == 1).then(|| rest.to_vec()),
        })
    }

    fn bytes(&self) -> Vec<u8> {
        let properties = self.properties.as_deref();
        let mut row = Vec::with_capacity(self.id.len() + 16 + properties.map_or(0, <[u8]>::len));
        put_number(&mut row, self.id.len() as u64);
        row.extend_from_slice(self.id.as_bytes());
        put_number(&mut row, self.version);
        put_number(&mut row, self.label.into());
        row.push(u8::from(properties.is_some()));
        row.extend_from_slice(properties.unwrap_or_default());
        row
    }
}

/// One edge row under its two ends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EdgeRow {
    /// Its number among the edges of the two ends.
    pub ordinal: u32,
    /// The version of the graph whose write left it so.
    pub version: u64,
    /// The properties of the edge.
    pub properties: Properties,
}

pub(super) fn number_of(rows: &impl Entries, id: &str) -> Result<Option<NodeNumber>, Fault> {
    let stored = rows.get(&key(NAME, &[id.as_bytes()]))?;
    stored.map(|stored| take_node(&mut &stored[..])).transpose()
}

pub(super) fn row(rows: &impl Entries, node: NodeNumber) -> Result<Option<Row>, Fault> {
    let stored = rows.get(&key(ROW, &[&node_bytes(node)]))?;
    stored.map(|stored| Row::read(&stored)).transpose()
}

pub(super) fn node(rows: &impl Entries, id: &str) -> Result<Option<Row>, Fault> {
    let found = number_of(rows, id)?
        .map(|node| row(rows, node))
        .transpose()?;
    Ok(found.flatten().filter(|row| row.properties.is_some()))
}

pub(super) fn symbol(rows: &impl Entries, text: &str) -> Result<Option<Symbol>, Fault> {
    let stored = rows.get(&key(SYMBOL, &[text.as_bytes()]))?;
    stored
        .map(|stored| take_small(&mut &stored[..]))
        .transpose()
}

pub(super) fn symbol_text(rows: &impl Entries, symbol: Symbol) -> Result<String, Fault> {
    let stored = rows.get(&key(SYMBOL_TEXT, &[&symbol.to_be_bytes()]))?;
    String::from_utf8(stored.ok_or_else(damaged)?).map_err(|_| damaged())
}

/// The next nodes in the order of their ids, `from` the first possible one. The content of one
/// that can not be read stands as its fault; the others are read all the same.
pub(super) fn next_nodes(
    rows: &impl Entries,
    from: &str,
    most: usize,
) -> Result<Vec<(String, Result<Properties, Fault>)>, Fault> {
    let mut found = Vec::new();
    let mut from = from.to_owned();
    while found.len() < most {
        let wanted = most - found.len();
        let mut names: Vec<(NodeNumber, usize)> = Vec::new();
        let mut page = Vec::new();
        rows.each(&[NAME], from.as_bytes(), &mut |id, mut number| {
            let id = std::str::from_utf8(id).map_err(|_| damaged())?;
            names.push((take_node(&mut number)?, page.len()));
            page.push((id.to_owned(), None));
            Ok(page.len() < wanted)
        })?;
        // Neighbours by number stand in one block.
        names.sort_unstable();
        for (node, at) in names {
            page[at].1 = match row(rows, node) {
                Ok(row) => row.ok_or_else(damaged)?.properties.map(Ok),
                Err(fault) => Some(Err(fault)),
            };
        }
        let whole = page.len() == wanted;
        if let Some((last, _)) = page.last() {
            from = format!("{last}\0");
        }
        found.extend(page.into_iter().filter_map(|(id, row)| Some((id, row?))));
        if !whole {
            break;
        }
    }
    Ok(found)
}

/// An edge by its two ends and its number among their edges.
pub type EdgeKey = (String, String, u32);

/// The next edges after the edge `after`: in the order of the id of their first end, and there in
/// the order of the stored form.
pub(super) fn next_edges(
    rows: &impl Entries,
    after: Option<(&str, &str, u32)>,
    most: usize,
) -> Result<Vec<(String, String, EdgeRow)>, Fault> {
    let mut found: Vec<(String, NodeNumber, EdgeRow)> = Vec::new();
    let mut from = String::new();
    let mut place = Vec::new();
    if let Some((source, target, ordinal)) = after {
        from = source.to_owned();
        let ends = (number_of(rows, source)?, number_of(rows, target)?);
        let (Some(source), Some(target)) = ends else {
            return Err(edge_is_gone());
        };
        let mut held = None;
        for relation in relations_of(rows, source)? {
            let [out, ..] = edge_keys(source, relation, target, ordinal);
            if rows.get(&out)?.is_some() {
                held = Some(out);
                break;
            }
        }
        let mut next = held.ok_or_else(edge_is_gone)?;
        next.push(0);
        // Without the family and the first end.
        place = next.split_off(6);
    }
    rows.each(&[NAME], from.as_bytes(), &mut |id, mut number| {
        let id = std::str::from_utf8(id).map_err(|_| damaged())?;
        let start = std::mem::take(&mut place);
        let node = node_bytes(take_node(&mut number)?);
        rows.each(&key(OUT, &[&node]), &start, &mut |mut rest, stored| {
            let relation = take_small(&mut rest)?;
            let target = take_node(&mut rest)?;
            let ordinal = take_ordinal(&mut rest)?;
            found.push((
                id.to_owned(),
                target,
                edge(rows, relation, ordinal, stored)?,
            ));
            Ok(found.len() < most)
        })?;
        Ok(found.len() < most)
    })?;
    let mut ends: BTreeMap<NodeNumber, String> = BTreeMap::new();
    for (_, target, _) in &found {
        ends.entry(*target).or_default();
    }
    for (target, id) in &mut ends {
        *id = row(rows, *target)?.ok_or_else(damaged)?.id;
    }
    let mut edges = Vec::with_capacity(found.len());
    for (source, target, edge) in found {
        let target = ends.get(&target).cloned().ok_or_else(damaged)?;
        edges.push((source, target, edge));
    }
    Ok(edges)
}

fn edge_is_gone() -> Fault {
    let code = medulla_types_contract::contract::ServerErrorCode::CursorExpired.as_str();
    Fault::Other(format!(
        "{code}: the edge at which the last page ended was removed; read the edges again"
    ))
}

/// The relations that go out of `source`, each once.
fn relations_of(rows: &impl Entries, source: NodeNumber) -> Result<Vec<Symbol>, Fault> {
    let prefix = key(OUT, &[&node_bytes(source)]);
    let mut found = Vec::new();
    let mut from = Vec::new();
    loop {
        let mut next = None;
        rows.each(&prefix, &from, &mut |mut rest, _| {
            next = Some(take_small(&mut rest)?);
            Ok(false)
        })?;
        let Some(relation) = next else {
            return Ok(found);
        };
        found.push(relation);
        match relation.checked_add(1) {
            Some(after) => from = after.to_be_bytes().to_vec(),
            None => return Ok(found),
        }
    }
}

/// The edges from one node to another, in the order of their ordinals.
pub(super) fn edges_between(
    rows: &impl Entries,
    source: NodeNumber,
    target: NodeNumber,
) -> Result<Vec<(Symbol, EdgeRow)>, Fault> {
    let mut found = Vec::new();
    for relation in relations_of(rows, source)? {
        let ends = [
            &node_bytes(source)[..],
            &relation.to_be_bytes(),
            &node_bytes(target),
        ];
        rows.each(&key(OUT, &ends), &[], &mut |mut ordinal, stored| {
            let ordinal = take_ordinal(&mut ordinal)?;
            found.push((relation, edge(rows, relation, ordinal, stored)?));
            Ok(true)
        })?;
    }
    found.sort_by_key(|(_, edge)| edge.ordinal);
    Ok(found)
}

/// The last ordinal between two nodes; no property is read for it.
pub(super) fn last_ordinal(
    rows: &impl Entries,
    source: NodeNumber,
    target: NodeNumber,
) -> Result<Option<u32>, Fault> {
    let mut last = None;
    for relation in relations_of(rows, source)? {
        let [between, ..] = edge_keys(source, relation, target, 0);
        rows.each(&between, &[], &mut |mut ordinal, _| {
            last = last.max(Some(take_ordinal(&mut ordinal)?));
            Ok(true)
        })?;
    }
    Ok(last)
}

/// The edges that go out of a node: the other end and the edge.
pub(super) fn edges_out(
    rows: &impl Entries,
    source: NodeNumber,
) -> Result<Vec<(NodeNumber, Symbol, EdgeRow)>, Fault> {
    let mut found = Vec::new();
    rows.each(
        &key(OUT, &[&node_bytes(source)]),
        &[],
        &mut |mut rest, stored| {
            let relation = take_small(&mut rest)?;
            let target = take_node(&mut rest)?;
            let ordinal = take_ordinal(&mut rest)?;
            found.push((target, relation, edge(rows, relation, ordinal, stored)?));
            Ok(true)
        },
    )?;
    Ok(found)
}

/// The edges that come to a node: the other end, the relation and the ordinal.
pub(super) fn edges_in(
    rows: &impl Entries,
    target: NodeNumber,
) -> Result<Vec<(NodeNumber, Symbol, u32)>, Fault> {
    let mut found = Vec::new();
    rows.each(&key(IN, &[&node_bytes(target)]), &[], &mut |mut rest, _| {
        let relation = take_small(&mut rest)?;
        let source = take_node(&mut rest)?;
        found.push((source, relation, take_ordinal(&mut rest)?));
        Ok(true)
    })?;
    Ok(found)
}

/// An edge with no property but its relation is stored without properties.
fn edge(
    rows: &impl Entries,
    relation: Symbol,
    ordinal: u32,
    mut stored: &[u8],
) -> Result<EdgeRow, Fault> {
    let version = take_number(&mut stored)?;
    take_number(&mut stored)?;
    let properties = match stored {
        [] => relation_alone(&symbol_text(rows, relation)?),
        properties => properties.to_vec(),
    };
    Ok(EdgeRow {
        ordinal,
        version,
        properties,
    })
}

fn relation_alone(relation: &str) -> Properties {
    let properties = BTreeMap::from([("relationship", relation)]);
    rmp_serde::to_vec_named(&properties).unwrap_or_default()
}

/// The numbers that were not given yet.
#[derive(Clone, Copy)]
struct Next {
    node: NodeNumber,
    symbol: Symbol,
    label: Label,
}

/// How many nodes a write remembers.
const REMEMBERED: usize = 1 << 22;

/// A node that has its row in this write, as the write left it.
#[derive(Clone, Copy)]
struct Remembered {
    number: NodeNumber,
    /// An edge of any writer may end at it.
    open: bool,
    /// Its number was given in this write, and no edge went out of it since.
    no_edge_out: bool,
}

/// The nodes a write put, so that the edges of a large one find their ends without asking the
/// store for each. It holds the digest of an id under keys that no caller knows.
#[derive(Default)]
struct Nodes {
    keys: [std::hash::RandomState; 2],
    by_id: HashMap<(u64, u64), Remembered>,
    /// The source of the last edge, when all its edges are from this write, with the last ordinal
    /// to each target.
    source: Option<(NodeNumber, HashMap<NodeNumber, u32>)>,
}

impl Nodes {
    fn digest(&self, id: &str) -> (u64, u64) {
        use std::hash::BuildHasher as _;
        (self.keys[0].hash_one(id), self.keys[1].hash_one(id))
    }

    fn get(&self, id: &str) -> Option<Remembered> {
        if self.by_id.is_empty() {
            return None;
        }
        self.by_id.get(&self.digest(id)).copied()
    }

    fn put(&mut self, id: &str, node: Remembered) {
        if self.by_id.len() < REMEMBERED {
            self.by_id.insert(self.digest(id), node);
        } else {
            self.by_id.remove(&self.digest(id));
        }
    }

    fn forget(&mut self, id: &str) {
        self.by_id.remove(&self.digest(id));
        self.source = None;
    }
}

/// What a write adds to the rows, kept until its transaction ends.
#[derive(Default)]
pub(super) struct Written {
    pub(super) changes: Changes,
    /// About how many bytes the changes take.
    pub(super) held: usize,
    /// A row was erased: nothing of it stays in a piece.
    pub(super) erased: bool,
    counts: BTreeMap<Vec<u8>, i64>,
    next: Option<Next>,
    symbols: BTreeMap<String, Symbol>,
    labels: BTreeMap<Vec<u8>, Label>,
    nodes: Nodes,
    /// The node that was asked for last: a write is judged by several rules, each of which reads
    /// the row it replaces.
    asked: Option<Asked>,
}

struct Asked {
    id: String,
    number: Option<NodeNumber>,
    properties: Option<Properties>,
}

/// The rows an open write sees, and where its changes go.
pub(super) struct Writing<'w, E> {
    pub(super) stored: E,
    pub(super) written: &'w mut Written,
    /// The version of the graph this write leaves.
    pub(super) version: u64,
}

impl<E: Stored> Writing<'_, E> {
    fn put(&mut self, key: Vec<u8>, value: Vec<u8>) {
        self.written.held += key.len() + value.len() + 96;
        self.written.changes.insert(key, Some(value));
    }

    fn end(&mut self, key: Vec<u8>) {
        self.written.held += key.len() + 96;
        self.written.changes.insert(key, None);
    }

    fn count(&mut self, what: &[&[u8]], by: i64) {
        *self.written.counts.entry(key(CONTENTS, what)).or_default() += by;
    }

    fn next(&mut self) -> Result<Next, Fault> {
        if let Some(next) = self.written.next {
            return Ok(next);
        }
        let Some(stored) = self.get(&[NEXT])? else {
            return Ok(Next {
                node: 1,
                symbol: 1,
                label: 1,
            });
        };
        let mut rest = &stored[..];
        let next = Next {
            node: take_number(&mut rest)?,
            symbol: take_small(&mut rest)?,
            label: take_small(&mut rest)?,
        };
        if take_small(&mut rest)? != medulla_graph_core::rls::label_form() {
            return Err(Fault::Other(LABELS_OF_ANOTHER_FORM.to_string()));
        }
        Ok(next)
    }

    fn symbol(&mut self, text: &str) -> Result<Symbol, Fault> {
        if let Some(symbol) = self.written.symbols.get(text) {
            return Ok(*symbol);
        }
        let symbol = match symbol(&*self, text)? {
            Some(symbol) => symbol,
            None => {
                let mut next = self.next()?;
                let symbol = next.symbol;
                next.symbol = symbol.checked_add(1).ok_or_else(numbers_used)?;
                self.written.next = Some(next);
                let number = symbol.to_be_bytes();
                self.put(key(SYMBOL, &[text.as_bytes()]), number.to_vec());
                self.put(key(SYMBOL_TEXT, &[&number]), text.as_bytes().to_vec());
                symbol
            }
        };
        self.written.symbols.insert(text.to_owned(), symbol);
        Ok(symbol)
    }

    /// The number of a set of rights keys; 0 for a row without one.
    fn label(&mut self, keys: Vec<u8>) -> Result<Label, Fault> {
        const NONE: [u8; 1] = [0x80];
        if keys == NONE {
            return Ok(0);
        }
        if let Some(label) = self.written.labels.get(&keys) {
            return Ok(*label);
        }
        let by_digest = key(LABEL, &[&Sha256::digest(&keys)[..16]]);
        let label = match self.get(&by_digest)? {
            Some(stored) => take_small(&mut &stored[..])?,
            None => {
                let mut next = self.next()?;
                let label = next.label;
                next.label = label.checked_add(1).ok_or_else(numbers_used)?;
                self.written.next = Some(next);
                self.put(by_digest, label.to_be_bytes().to_vec());
                self.put(key(LABEL_KEYS, &[&label.to_be_bytes()]), keys.clone());
                label
            }
        };
        self.written.labels.insert(keys, label);
        Ok(label)
    }

    /// The number of the node `id`, given now when it has none, and whether it was.
    fn number(&mut self, id: &str) -> Result<(NodeNumber, bool), Fault> {
        if let Some(node) = self.find(id)? {
            return Ok((node, false));
        }
        self.written.asked = None;
        let mut next = self.next()?;
        let node = next.node;
        next.node += 1;
        self.written.next = Some(next);
        self.put(key(NAME, &[id.as_bytes()]), node_bytes(node).to_vec());
        let row = Row {
            id: id.to_owned(),
            version: self.version,
            label: 0,
            properties: None,
        };
        self.put(key(ROW, &[&node_bytes(node)]), row.bytes());
        Ok((node, true))
    }

    fn find(&self, id: &str) -> Result<Option<NodeNumber>, Fault> {
        if let Some(asked) = self.written.asked.as_ref().filter(|asked| asked.id == id) {
            return Ok(asked.number);
        }
        match self.written.nodes.get(id) {
            Some(node) => Ok(Some(node.number)),
            None => number_of(self, id),
        }
    }

    /// The properties of the node `id`.
    pub(super) fn properties(&mut self, id: &str) -> Result<Option<Properties>, Fault> {
        if let Some(asked) = self.written.asked.as_ref().filter(|asked| asked.id == id) {
            return Ok(asked.properties.clone());
        }
        let number = self.find(id)?;
        let row = number.map(|node| row(&*self, node)).transpose()?.flatten();
        let properties = row.and_then(|row| row.properties);
        self.written.asked = Some(Asked {
            id: id.to_owned(),
            number,
            properties: properties.clone(),
        });
        Ok(properties)
    }

    /// Whether this write put the node `id` and any writer may join an edge to it. `false` says
    /// nothing: the stored row answers.
    pub(super) fn is_open_end(&self, id: &str) -> bool {
        self.written.nodes.get(id).is_some_and(|node| node.open)
    }

    /// The last ordinal between two nodes.
    pub(super) fn last_ordinal(&self, source: &str, target: &str) -> Result<Option<u32>, Fault> {
        let (Some(from), Some(to)) = (self.find(source)?, self.find(target)?) else {
            return Ok(None);
        };
        if self
            .written
            .nodes
            .get(source)
            .is_some_and(|node| node.no_edge_out)
        {
            return Ok(None);
        }
        match &self.written.nodes.source {
            Some((of, last)) if *of == from => Ok(last.get(&to).copied()),
            _ => last_ordinal(self, from, to),
        }
    }

    /// Note an edge that is about to be stored; answers whether another one can have its place.
    fn note_edge(&mut self, source: &str, from: NodeNumber, to: NodeNumber, ordinal: u32) -> bool {
        let nodes = &mut self.written.nodes;
        if let Some(node) = nodes.get(source).filter(|node| node.no_edge_out) {
            let no_edge_out = false;
            nodes.put(
                source,
                Remembered {
                    no_edge_out,
                    ..node
                },
            );
            nodes.source = Some((from, HashMap::new()));
        }
        match &mut nodes.source {
            Some((of, last)) if *of == from => {
                let before = last.get(&to).copied();
                last.insert(to, before.map_or(ordinal, |before| before.max(ordinal)));
                before.is_some_and(|before| before >= ordinal)
            }
            _ => true,
        }
    }

    /// Store a node. An `open` one is no record that only some writers may join to.
    pub(super) fn put_node(
        &mut self,
        id: &str,
        properties: &[u8],
        open: bool,
    ) -> Result<(), Fault> {
        let known = self.written.nodes.get(id);
        let (number, new) = self.number(id)?;
        self.written.asked = None;
        let no_edge_out = new || known.is_some_and(|known| known.no_edge_out);
        let node = Remembered {
            number,
            open,
            no_edge_out,
        };
        self.written.nodes.put(id, node);
        let node = number;
        let old = row(&*self, node)?.ok_or_else(damaged)?;
        let read = medulla_types::msgpack::decode_property_object(properties).ok();
        let label = match &read {
            Some(row) => self.label(medulla_graph_core::rls::row_label(row))?,
            None => self.label(UNREADABLE_LABEL.to_vec())?,
        };
        if let (Some(before), Some(now)) = (old.properties.as_deref(), &read) {
            self.written.erased |= takes_away(before, now);
        }
        // So is what a row was judged by, when that changes: a share that ended, another owner.
        self.written.erased |= old.properties.is_some() && old.label != label;
        let had = self.found_by(old.properties.as_deref())?;
        let has = self.found_by_keys(read.as_ref())?;
        self.move_values(node, &had, &has);
        if old.properties.is_some() {
            self.count(&[b"n", &old.label.to_be_bytes()], -1);
            self.count_types(old.properties.as_deref(), old.label, -1)?;
        }
        self.count(&[b"n", &label.to_be_bytes()], 1);
        self.count_types(Some(properties), label, 1)?;
        let row = Row {
            id: old.id,
            version: self.version,
            label,
            properties: Some(properties.to_vec()),
        };
        self.put(key(ROW, &[&node_bytes(node)]), row.bytes());
        Ok(())
    }

    /// Erase a node. An edge keeps its two ends: the name stays as long as one is there.
    pub(super) fn remove_node(&mut self, id: &str) -> Result<(), Fault> {
        let Some(node) = self.find(id)? else {
            return Ok(());
        };
        self.written.nodes.forget(id);
        self.written.asked = None;
        let old = row(&*self, node)?.ok_or_else(damaged)?;
        if old.properties.is_none() {
            return Ok(());
        }
        self.written.erased = true;
        let had = self.found_by(old.properties.as_deref())?;
        self.move_values(node, &had, &BTreeSet::new());
        self.count(&[b"n", &old.label.to_be_bytes()], -1);
        self.count_types(old.properties.as_deref(), old.label, -1)?;
        let end = Row {
            version: self.version,
            label: 0,
            properties: None,
            ..old
        };
        self.put(key(ROW, &[&node_bytes(node)]), end.bytes());
        self.forget_unused_end(node, id)
    }

    /// Take the name of a node away that has no row and no edge.
    fn forget_unused_end(&mut self, node: NodeNumber, id: &str) -> Result<(), Fault> {
        let number = node_bytes(node);
        if self.any(&key(OUT, &[&number]))? || self.any(&key(IN, &[&number]))? {
            return Ok(());
        }
        self.end(key(NAME, &[id.as_bytes()]));
        self.end(key(ROW, &[&number]));
        Ok(())
    }

    /// What the properties of a stored row are found by.
    fn found_by(&mut self, properties: Option<&[u8]>) -> Result<BTreeSet<Vec<u8>>, Fault> {
        let read =
            properties.and_then(|row| medulla_types::msgpack::decode_property_object(row).ok());
        self.found_by_keys(read.as_ref())
    }

    /// The entries of the values of a row, without the node.
    fn found_by_keys(
        &mut self,
        row: Option<&serde_json::Map<String, serde_json::Value>>,
    ) -> Result<BTreeSet<Vec<u8>>, Fault> {
        let mut found = BTreeSet::new();
        for (name, value) in row.into_iter().flatten() {
            let symbol = self.symbol(name)?.to_be_bytes();
            let one = std::slice::from_ref(value);
            let values = match value {
                serde_json::Value::Array(values) if !values.is_empty() => values.as_slice(),
                _ => one,
            };
            for value in values {
                let (kind, bytes) = value_bytes(value);
                found.insert(key(VALUE, &[&symbol, &[kind as u8], &bytes]));
            }
        }
        Ok(found)
    }

    fn move_values(&mut self, node: NodeNumber, had: &BTreeSet<Vec<u8>>, has: &BTreeSet<Vec<u8>>) {
        let number = node_bytes(node);
        for (values, others, by) in [(had, has, -1), (has, had, 1)] {
            for value in values.difference(others) {
                let entry = [value.as_slice(), &number].concat();
                // The key begins with the family, the property and the kind.
                self.count(&[b"v", &value[1..6]], by);
                match by {
                    1 => self.put(entry, Vec::new()),
                    _ => self.end(entry),
                }
            }
        }
    }

    fn count_types(
        &mut self,
        properties: Option<&[u8]>,
        label: Label,
        by: i64,
    ) -> Result<(), Fault> {
        for name in properties.map(types_of).unwrap_or_default() {
            let symbol = self.symbol(&name)?;
            self.count(&[b"t", &symbol.to_be_bytes(), &label.to_be_bytes()], by);
        }
        Ok(())
    }

    /// Store an edge under its ordinal, in place of the one that had it.
    pub(super) fn put_edge(
        &mut self,
        source: &str,
        target: &str,
        ordinal: u32,
        properties: &[u8],
    ) -> Result<(), Fault> {
        let name = medulla_types::msgpack::decode_edge_relationship(properties);
        let name = name.unwrap_or_default();
        let read = medulla_types::msgpack::decode_property_object(properties).ok();
        let label = match read.clone() {
            Some(mut row) => {
                // The relation is counted by itself.
                row.retain(|key, _| !matches!(key.as_str(), "type" | "node_type" | "label"));
                self.label(medulla_graph_core::rls::row_label(&row))?
            }
            None => self.label(UNREADABLE_LABEL.to_vec())?,
        };
        let relation = self.symbol(&name)?;
        let ((from, _), (to, _)) = (self.number(source)?, self.number(target)?);
        let mut stored = Vec::with_capacity(8);
        put_number(&mut stored, self.version);
        put_number(&mut stored, label.into());
        if properties != relation_alone(&name) {
            stored.extend_from_slice(properties);
        }
        let mut mark = Vec::new();
        if label != 0 {
            put_number(&mut mark, label.into());
        }
        let replaced = match self.note_edge(source, from, to, ordinal) {
            true => self.take_edge(from, to, ordinal)?,
            false => None,
        };
        if let Some((judged_by, before)) = replaced {
            let less = read.is_some_and(|now| takes_away(&before, &now));
            self.written.erased |= judged_by != label || less;
        }
        self.count(&[b"e", &label.to_be_bytes()], 1);
        let [out, back, by_relation] = edge_keys(from, relation, to, ordinal);
        self.put(out, stored);
        self.put(back, mark.clone());
        self.put(by_relation, mark);
        self.count(&[b"r", &relation.to_be_bytes()], 1);
        Ok(())
    }

    pub(super) fn remove_edge(
        &mut self,
        source: &str,
        target: &str,
        ordinal: u32,
    ) -> Result<(), Fault> {
        let (Some(from), Some(to)) = (self.find(source)?, self.find(target)?) else {
            return Ok(());
        };
        self.written.nodes.source = None;
        self.written.asked = None;
        if self.take_edge(from, to, ordinal)?.is_none() {
            return Ok(());
        }
        self.written.erased = true;
        for (node, id) in [(from, source), (to, target)] {
            if row(&*self, node)?.is_some_and(|row| row.properties.is_none()) {
                self.forget_unused_end(node, id)?;
            }
        }
        Ok(())
    }

    /// End the entries of an edge; answers the label and the properties it had.
    fn take_edge(
        &mut self,
        from: NodeNumber,
        to: NodeNumber,
        ordinal: u32,
    ) -> Result<Option<(Label, Properties)>, Fault> {
        for relation in relations_of(&*self, from)? {
            let entries = edge_keys(from, relation, to, ordinal);
            let Some(stored) = self.get(&entries[0])? else {
                continue;
            };
            let mut rest = &stored[..];
            take_number(&mut rest)?;
            let label = u32::try_from(take_number(&mut rest)?).map_err(|_| damaged())?;
            self.count(&[b"e", &label.to_be_bytes()], -1);
            for entry in entries {
                self.end(entry);
            }
            self.count(&[b"r", &relation.to_be_bytes()], -1);
            return Ok(Some((label, rest.to_vec())));
        }
        Ok(None)
    }

    /// Bring the counts and the next numbers into the changes.
    pub(super) fn settle(&mut self) -> Result<(), Fault> {
        let mut ended = Vec::new();
        for (what, by) in std::mem::take(&mut self.written.counts) {
            let stored = self.get(&what)?;
            if by == 0 {
                // What came and went in one write may have left a name behind.
                if stored.is_none() {
                    ended.push(what);
                }
                continue;
            }
            let count = stored
                .map(|count| take_number(&mut &count[..]))
                .transpose()?;
            let count = count
                .unwrap_or(0)
                .checked_add_signed(by)
                .ok_or_else(damaged)?;
            if count == 0 {
                self.end(what.clone());
                ended.push(what);
                continue;
            }
            let mut bytes = Vec::new();
            put_number(&mut bytes, count);
            self.put(what, bytes);
        }
        for what in ended {
            match what[1] {
                b'n' | b'e' => self.forget_unused_label(&what[2..6])?,
                _ => self.forget_unused_symbol(&what[2..6])?,
            }
        }
        if let Some(next) = self.written.next {
            let mut bytes = Vec::with_capacity(16);
            put_number(&mut bytes, next.node);
            bytes.extend_from_slice(&next.symbol.to_be_bytes());
            bytes.extend_from_slice(&next.label.to_be_bytes());
            bytes.extend_from_slice(&medulla_graph_core::rls::label_form().to_be_bytes());
            self.put(vec![NEXT], bytes);
        }
        Ok(())
    }
}

impl<E: Stored> Writing<'_, E> {
    /// Take the text of a property, a type or a relation away that no row has any more.
    fn forget_unused_symbol(&mut self, symbol: &[u8]) -> Result<(), Fault> {
        for what in [b"t", b"v", b"r"] {
            if self.any(&key(CONTENTS, &[what, symbol]))? {
                return Ok(());
            }
        }
        let by_number = key(SYMBOL_TEXT, &[symbol]);
        if let Some(text) = self.get(&by_number)? {
            self.written
                .symbols
                .retain(|known, _| known.as_bytes() != text);
            self.end(key(SYMBOL, &[&text]));
            self.end(by_number);
        }
        Ok(())
    }

    /// Take the rights keys of a label away that no row has any more.
    fn forget_unused_label(&mut self, label: &[u8]) -> Result<(), Fault> {
        for what in [b"n", b"e"] {
            if self.any(&key(CONTENTS, &[what, label]))? {
                return Ok(());
            }
        }
        let by_number = key(LABEL_KEYS, &[label]);
        if let Some(keys) = self.get(&by_number)? {
            self.written.labels.remove(&keys);
            self.end(key(LABEL, &[&Sha256::digest(&keys)[..16]]));
            self.end(by_number);
        }
        Ok(())
    }
}

impl<E: Stored> Entries for Writing<'_, E> {
    fn get(&self, key: &[u8]) -> Result<Option<Vec<u8>>, Fault> {
        match self.written.changes.get(key) {
            Some(value) => Ok(value.clone()),
            None => self.stored.get(key),
        }
    }

    fn each(
        &self,
        prefix: &[u8],
        from: &[u8],
        show: &mut dyn FnMut(&[u8], &[u8]) -> Result<bool, Fault>,
    ) -> Result<(), Fault> {
        self.stored
            .each_over(prefix, from, &self.written.changes, show)
    }
}

/// Whether a property that `before` holds is not there any more, or is null.
fn takes_away(before: &[u8], now: &serde_json::Map<String, serde_json::Value>) -> bool {
    let gone = |(key, value): (&String, &serde_json::Value)| {
        !value.is_null() && now.get(key).is_none_or(serde_json::Value::is_null)
    };
    let before = medulla_types::msgpack::decode_property_object(before);
    before.is_ok_and(|row| row.iter().any(gone))
}

/// The label of a row that is no property map: no map either.
const UNREADABLE_LABEL: [u8; 1] = [0xc1];

const LABELS_OF_ANOTHER_FORM: &str =
    "STORED_ROW_UNREADABLE: the labels of this graph were made by \
     a release that judges rows by other keys; build the tables of the graph from its rows again";

fn numbers_used() -> Fault {
    Fault::Other("RESOURCE_EXHAUSTED: the graph has no number left for another name".to_owned())
}

/// The types of a node: the texts of the first of the type keys it has.
fn types_of(properties: &[u8]) -> Vec<String> {
    let Ok(row) = medulla_types::msgpack::decode_property_object(properties) else {
        return Vec::new();
    };
    let named = medulla_graph_core::graph::NODE_LABEL_KEYS
        .iter()
        .find_map(|key| row.get(*key));
    match named {
        Some(serde_json::Value::String(name)) => vec![name.clone()],
        Some(serde_json::Value::Array(names)) => {
            let names = names.iter().filter_map(serde_json::Value::as_str);
            let names: BTreeSet<&str> = names.collect();
            names.into_iter().map(str::to_owned).collect()
        }
        _ => Vec::new(),
    }
}

fn edge_keys(from: NodeNumber, relation: Symbol, to: NodeNumber, ordinal: u32) -> [Vec<u8>; 3] {
    let (from, to) = (node_bytes(from), node_bytes(to));
    let (relation, ordinal) = (relation.to_be_bytes(), ordinal_bytes(ordinal));
    [
        key(OUT, &[&from, &relation, &to, &ordinal]),
        key(IN, &[&to, &relation, &from, &ordinal]),
        key(RELATION, &[&relation, &from, &to, &ordinal]),
    ]
}
