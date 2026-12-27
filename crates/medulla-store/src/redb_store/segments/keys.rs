//! The keys of the sorted map. Each begins with the byte of its family.
//!
//! | Family | Key | Value |
//! | --- | --- | --- |
//! | next numbers | | node, symbol, label |
//! | symbol | text | number |
//! | symbol text | number | text |
//! | name | id | number of the node |
//! | row | node | id, version, label, properties |
//! | value | key, kind, order and digest of the value, node | |
//! | out | subject, relation, object, ordinal | version, label, properties |
//! | in | object, relation, subject, ordinal | label |
//! | relation | relation, subject, object, ordinal | label |
//! | label | digest | number |
//! | label keys | number | the keys of a row that the rights are judged by |
//! | contents | what is counted | count |

use sha2::{Digest as _, Sha256};

use super::pack::{damaged, take_bytes, Fault};

pub(super) const NEXT: u8 = 1;
pub(super) const SYMBOL: u8 = 2;
pub(super) const SYMBOL_TEXT: u8 = 3;
pub(super) const NAME: u8 = 4;
pub(super) const ROW: u8 = 5;
pub(super) const VALUE: u8 = 6;
pub(super) const OUT: u8 = 7;
pub(super) const IN: u8 = 8;
pub(super) const RELATION: u8 = 9;
pub(super) const LABEL: u8 = 10;
pub(super) const LABEL_KEYS: u8 = 11;
pub(super) const CONTENTS: u8 = 12;

/// The longest text that is found by its value; a longer one is found by its key alone.
pub(super) const MAX_VALUE_TEXT: usize = 256;

/// The number of a node inside its graph.
pub type NodeNumber = u64;
/// The number of a relation, a property or a type inside its graph.
pub type Symbol = u32;
/// The number of a set of rights keys inside its graph.
pub type Label = u32;

/// What stands under a property of a node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub enum ValueKind {
    /// A value that is not found by itself: a measured number, a long text, a list in a list.
    KeyOnly = 0,
    /// `true` or `false`.
    Truth = 1,
    /// A whole number, in the order of the numbers.
    Whole = 2,
    /// A text of at most 256 bytes, in the order of its first 8 bytes.
    Text = 3,
}

pub(super) fn key(family: u8, parts: &[&[u8]]) -> Vec<u8> {
    let length: usize = parts.iter().map(|part| part.len()).sum();
    let mut key = Vec::with_capacity(length + 1);
    key.push(family);
    for part in parts {
        key.extend_from_slice(part);
    }
    key
}

/// The first key after every key that begins with `prefix`.
pub(super) fn after(prefix: &[u8]) -> Vec<u8> {
    let mut end = prefix.to_vec();
    while let Some(last) = end.pop() {
        if last < u8::MAX {
            end.push(last + 1);
            break;
        }
    }
    end
}

pub(super) fn node_bytes(node: NodeNumber) -> [u8; 5] {
    let [_, _, _, bytes @ ..] = node.to_be_bytes();
    bytes
}

/// Parallel edges of one relation differ by their ordinal; the first one takes no byte.
pub(super) fn ordinal_bytes(ordinal: u32) -> Vec<u8> {
    let bytes = ordinal.to_be_bytes();
    let used = 4 - ordinal.leading_zeros() as usize / 8;
    let mut key = Vec::with_capacity(5);
    if used > 0 {
        key.push(used as u8);
        key.extend_from_slice(&bytes[4 - used..]);
    }
    key
}

pub(super) fn take_node(bytes: &mut &[u8]) -> Result<NodeNumber, Fault> {
    let mut number = [0; 8];
    number[3..].copy_from_slice(take_bytes(bytes, 5)?);
    Ok(u64::from_be_bytes(number))
}

pub(super) fn take_small(bytes: &mut &[u8]) -> Result<u32, Fault> {
    let number = take_bytes(bytes, 4)?.try_into().map_err(|_| damaged())?;
    Ok(u32::from_be_bytes(number))
}

pub(super) fn take_ordinal(bytes: &mut &[u8]) -> Result<u32, Fault> {
    if bytes.is_empty() {
        return Ok(0);
    }
    let used = usize::from(take_bytes(bytes, 1)?[0]);
    let mut number = [0; 4];
    if used == 0 || used > 4 {
        return Err(damaged());
    }
    number[4 - used..].copy_from_slice(take_bytes(bytes, used as u64)?);
    Ok(u32::from_be_bytes(number))
}

/// The kind and the bytes under which a single value is found, without the node.
pub(super) fn value_bytes(value: &serde_json::Value) -> (ValueKind, Vec<u8>) {
    match value {
        serde_json::Value::Bool(truth) => (ValueKind::Truth, vec![u8::from(*truth)]),
        serde_json::Value::Number(number) => match number.as_i64() {
            Some(whole) => (ValueKind::Whole, whole_bytes(whole).to_vec()),
            None => (ValueKind::KeyOnly, Vec::new()),
        },
        serde_json::Value::String(text) if text.len() <= MAX_VALUE_TEXT => {
            (ValueKind::Text, text_bytes(text))
        }
        _ => (ValueKind::KeyOnly, Vec::new()),
    }
}

/// Whole numbers in their order.
pub(super) fn whole_bytes(whole: i64) -> [u8; 8] {
    ((whole as u64) ^ (1 << 63)).to_be_bytes()
}

fn text_bytes(text: &str) -> Vec<u8> {
    let mut bytes = vec![0; 16];
    let begin = text.len().min(8);
    bytes[..begin].copy_from_slice(&text.as_bytes()[..begin]);
    bytes[8..].copy_from_slice(&Sha256::digest(text)[..8]);
    bytes
}
