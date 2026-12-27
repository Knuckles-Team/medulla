//! What a question reads of the stored rows: names, counts, and pages of entries in one order
//! (MEDULLA-FEDERATED-QUERY-R768.5).
//!
//! Each page carries the label of its rows, so the reader's rights are judged once for a label.
//! A page holds numbers alone; names and properties are read when the answer needs them.

use std::sync::Arc;

use super::keys::{
    self, after, key, node_bytes, ordinal_bytes, take_node, take_ordinal, take_small,
};
use super::pack::{damaged, take_number, Fault};
use super::rows::{self, Entries, Row};
use super::tree::Changes;
use super::{Label, NodeNumber, StoredRows, Symbol, ValueKind};

/// One edge by its numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Link {
    pub source: NodeNumber,
    pub relation: Symbol,
    pub target: NodeNumber,
    pub ordinal: u32,
    pub label: Label,
}

/// How many rows of one kind a label has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Count {
    Nodes(Label, u64),
    Edges(Label, u64),
    Type(Symbol, Label, u64),
    Relation(Symbol, u64),
    /// The entries of one property and kind of value.
    Values(Symbol, u8, u64),
}

/// A node that a page or a name led to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeRow {
    pub id: String,
    pub version: u64,
    pub label: Label,
    pub properties: Arc<Vec<u8>>,
}

/// Which edges a page reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Links {
    /// All of one relation, by the first end.
    Of(Symbol),
    /// Those that go out of a node, of one relation or of each.
    From(NodeNumber, Option<Symbol>),
    /// Those that come to a node, of one relation or of each.
    To(NodeNumber, Option<Symbol>),
}

impl Links {
    fn prefix(self) -> Vec<u8> {
        let of_node = |family, node, relation: Option<Symbol>| {
            let relation = relation.map(|relation| relation.to_be_bytes());
            let relation = relation.as_ref().map_or(&[][..], |bytes| &bytes[..]);
            key(family, &[&node_bytes(node), relation])
        };
        match self {
            Self::Of(relation) => key(keys::RELATION, &[&relation.to_be_bytes()]),
            Self::From(node, relation) => of_node(keys::OUT, node, relation),
            Self::To(node, relation) => of_node(keys::IN, node, relation),
        }
    }

    /// The whole key of an edge in the order of this page.
    fn key_of(self, link: &Link) -> Vec<u8> {
        let (source, target) = (node_bytes(link.source), node_bytes(link.target));
        let relation = link.relation.to_be_bytes();
        let ordinal = ordinal_bytes(link.ordinal);
        match self {
            Self::Of(_) => key(keys::RELATION, &[&relation, &source, &target, &ordinal]),
            Self::From(..) => key(keys::OUT, &[&source, &relation, &target, &ordinal]),
            Self::To(..) => key(keys::IN, &[&target, &relation, &source, &ordinal]),
        }
    }

    fn read(self, whole: &[u8], stored: &[u8]) -> Result<Link, Fault> {
        let mut rest = whole.get(1..).ok_or_else(damaged)?;
        let (source, relation, target) = match self {
            Self::Of(_) => {
                let relation = take_small(&mut rest)?;
                (take_node(&mut rest)?, relation, take_node(&mut rest)?)
            }
            Self::From(..) => {
                let source = take_node(&mut rest)?;
                (source, take_small(&mut rest)?, take_node(&mut rest)?)
            }
            Self::To(..) => {
                let (target, relation) = (take_node(&mut rest)?, take_small(&mut rest)?);
                (take_node(&mut rest)?, relation, target)
            }
        };
        let mut stored = stored;
        if matches!(self, Self::From(..)) {
            take_number(&mut stored)?;
        }
        let label = match stored {
            [] => 0,
            _ => take_number(&mut stored)?,
        };
        Ok(Link {
            source,
            relation,
            target,
            ordinal: take_ordinal(&mut rest)?,
            label: Label::try_from(label).map_err(|_| damaged())?,
        })
    }
}

impl StoredRows {
    /// The number of a type, a property or a relation; `None` when no row has it.
    pub fn symbol(&self, text: &str) -> Result<Option<Symbol>, String> {
        Ok(rows::symbol(&self.tree(), text)?)
    }

    /// The text of a type, a property or a relation.
    pub fn symbol_text(&self, symbol: Symbol) -> Result<String, String> {
        Ok(rows::symbol_text(&self.tree(), symbol)?)
    }

    /// The number of a node or of an end of an edge.
    pub fn number(&self, id: &str) -> Result<Option<NodeNumber>, String> {
        Ok(rows::number_of(&self.tree(), id)?)
    }

    /// The id of a node or of an end of an edge.
    pub fn id(&self, node: NodeNumber) -> Result<String, String> {
        Ok(super::id_of(&self.tree(), node)?)
    }

    /// The row of a node; `None` for one that is only the end of an edge.
    pub fn row_of(&self, node: NodeNumber) -> Result<Option<NodeRow>, String> {
        let row: Option<Row> = rows::row(&self.tree(), node)?;
        Ok(row.and_then(|row| {
            row.properties.map(|properties| NodeRow {
                id: row.id,
                version: row.version,
                label: row.label,
                properties: Arc::new(properties),
            })
        }))
    }

    /// The keys that the rights of the rows of a label are judged by, as a property map.
    pub fn label_keys(&self, label: Label) -> Result<Vec<u8>, String> {
        if label == 0 {
            return Ok(vec![0x80]);
        }
        let stored = self
            .tree()
            .get(&key(keys::LABEL_KEYS, &[&label.to_be_bytes()]))?;
        stored.ok_or_else(|| damaged().into())
    }

    /// Everything that is counted, in no order that matters.
    pub fn counts(&self) -> Result<Vec<Count>, String> {
        let mut counts = Vec::new();
        self.tree()
            .each(&[keys::CONTENTS], &[], &mut |mut what, mut stored| {
                let number = take_number(&mut stored)?;
                let (kind, rest) = what.split_first().ok_or_else(damaged)?;
                what = rest;
                counts.push(match kind {
                    b'n' => Count::Nodes(take_small(&mut what)?, number),
                    b'e' => Count::Edges(take_small(&mut what)?, number),
                    b't' => Count::Type(take_small(&mut what)?, take_small(&mut what)?, number),
                    b'r' => Count::Relation(take_small(&mut what)?, number),
                    b'v' => {
                        let symbol = take_small(&mut what)?;
                        let kind = *what.first().ok_or_else(damaged)?;
                        Count::Values(symbol, kind, number)
                    }
                    _ => return Err(damaged()),
                });
                Ok(true)
            })?;
        Ok(counts)
    }

    /// The next edges after `last`, at most `most`, in the order that `which` names.
    pub fn links(
        &self,
        which: Links,
        last: Option<&Link>,
        most: usize,
    ) -> Result<Vec<Link>, String> {
        let prefix = which.prefix();
        let from = last.map_or_else(|| prefix.clone(), |link| next_key(which.key_of(link)));
        let mut found = Vec::new();
        self.tree().scan(
            &from,
            &after(&prefix),
            &Changes::new(),
            &mut |whole, stored| {
                found.push(which.read(whole, stored)?);
                Ok(found.len() < most)
            },
        )?;
        Ok(found)
    }

    /// The next nodes after `last` that have `value` under a property, in the order of their
    /// numbers. A text can also bring a node with another text of the same digest, so the caller
    /// compares the row.
    pub fn nodes_with(
        &self,
        property: Symbol,
        value: &serde_json::Value,
        last: Option<NodeNumber>,
        most: usize,
    ) -> Result<Vec<NodeNumber>, String> {
        let (kind, bytes) = keys::value_bytes(value);
        self.found_by(property, kind, &bytes, last, most)
    }

    fn found_by(
        &self,
        property: Symbol,
        kind: ValueKind,
        bytes: &[u8],
        last: Option<NodeNumber>,
        most: usize,
    ) -> Result<Vec<NodeNumber>, String> {
        let prefix = key(
            keys::VALUE,
            &[&property.to_be_bytes(), &[kind as u8], bytes],
        );
        let from = match last {
            Some(node) => next_key([prefix.as_slice(), &node_bytes(node)].concat()),
            None => prefix.clone(),
        };
        let mut found = Vec::new();
        self.tree()
            .scan(&from, &after(&prefix), &Changes::new(), &mut |whole, _| {
                found.push(take_node(
                    &mut whole.get(prefix.len()..).ok_or_else(damaged)?,
                )?);
                Ok(found.len() < most)
            })?;
        Ok(found)
    }
}

/// The first key after `key`.
fn next_key(mut key: Vec<u8>) -> Vec<u8> {
    key.push(0);
    key
}
