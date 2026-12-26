//! A list of a batch that knows the digest of its content.

use std::ops::{Deref, DerefMut};
use std::sync::{Arc, OnceLock};

use medulla_method_contract::contract::Digest256;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// The operations or the outbox of one batch, with the digest of exactly this content
/// (MEDULLA-DURABLE-KERNEL-R086.20).
///
/// The digest of a batch is asked for at every door it passes. The list computes it at the first
/// one and keeps it with the content it was computed from. Nobody can state it: there is no field,
/// argument or conversion that takes a digest, it is computed from the items in this module's
/// crate alone. Every mutable access drops it before it hands out the items, and it is not
/// written: a batch that is read from a log, a disk or a connection computes its own. A copy holds
/// the same items, so it keeps the digest until one of the two is changed.
pub struct BatchList<T> {
    held: Arc<Held<T>>,
}

struct Held<T> {
    items: Vec<T>,
    /// The digest that belongs to the caller's content.
    content: OnceLock<Digest256>,
    /// The digest of every item, also those the engine adds.
    whole: OnceLock<Digest256>,
}

impl<T> BatchList<T> {
    fn new(items: Vec<T>) -> Self {
        Self {
            held: Arc::new(Held {
                items,
                content: OnceLock::new(),
                whole: OnceLock::new(),
            }),
        }
    }

    /// The digest that `compute` makes of the items. One list has one such function: the callers
    /// are the two of this crate that define the digests of a batch.
    pub(super) fn content_digest(
        &self,
        compute: impl FnOnce(&[T]) -> Result<Digest256, String>,
    ) -> Result<Digest256, String> {
        kept(&self.held.content, &self.held.items, compute)
    }

    pub(super) fn whole_digest(
        &self,
        compute: impl FnOnce(&[T]) -> Result<Digest256, String>,
    ) -> Result<Digest256, String> {
        kept(&self.held.whole, &self.held.items, compute)
    }

    #[cfg(test)]
    fn knows_a_digest(&self) -> bool {
        self.held.content.get().is_some() || self.held.whole.get().is_some()
    }
}

fn kept<T>(
    place: &OnceLock<Digest256>,
    items: &[T],
    compute: impl FnOnce(&[T]) -> Result<Digest256, String>,
) -> Result<Digest256, String> {
    if let Some(digest) = place.get() {
        return Ok(*digest);
    }
    let digest = compute(items)?;
    Ok(*place.get_or_init(|| digest))
}

impl<T> Deref for BatchList<T> {
    type Target = Vec<T>;

    fn deref(&self) -> &Vec<T> {
        &self.held.items
    }
}

impl<T: Clone> DerefMut for BatchList<T> {
    fn deref_mut(&mut self) -> &mut Vec<T> {
        if Arc::get_mut(&mut self.held).is_none() {
            *self = Self::new(self.held.items.clone());
        }
        let held = Arc::get_mut(&mut self.held).expect("a list that was just made has one holder");
        held.content = OnceLock::new();
        held.whole = OnceLock::new();
        &mut held.items
    }
}

impl<T> Clone for BatchList<T> {
    fn clone(&self) -> Self {
        Self {
            held: Arc::clone(&self.held),
        }
    }
}

impl<T> Default for BatchList<T> {
    fn default() -> Self {
        Self::new(Vec::new())
    }
}

impl<T> From<Vec<T>> for BatchList<T> {
    fn from(items: Vec<T>) -> Self {
        Self::new(items)
    }
}

impl<T: Clone> From<BatchList<T>> for Vec<T> {
    fn from(list: BatchList<T>) -> Self {
        match Arc::try_unwrap(list.held) {
            Ok(held) => held.items,
            Err(shared) => shared.items.clone(),
        }
    }
}

impl<T> FromIterator<T> for BatchList<T> {
    fn from_iter<I: IntoIterator<Item = T>>(items: I) -> Self {
        Self::new(items.into_iter().collect())
    }
}

impl<T: Clone> IntoIterator for BatchList<T> {
    type Item = T;
    type IntoIter = std::vec::IntoIter<T>;

    fn into_iter(self) -> Self::IntoIter {
        Vec::from(self).into_iter()
    }
}

impl<'a, T> IntoIterator for &'a BatchList<T> {
    type Item = &'a T;
    type IntoIter = std::slice::Iter<'a, T>;

    fn into_iter(self) -> Self::IntoIter {
        self.held.items.iter()
    }
}

impl<'a, T: Clone> IntoIterator for &'a mut BatchList<T> {
    type Item = &'a mut T;
    type IntoIter = std::slice::IterMut<'a, T>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter_mut()
    }
}

impl<T: PartialEq> PartialEq for BatchList<T> {
    fn eq(&self, other: &Self) -> bool {
        self.held.items == other.held.items
    }
}

impl<T: Eq> Eq for BatchList<T> {}

impl<T: std::fmt::Debug> std::fmt::Debug for BatchList<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.held.items.fmt(f)
    }
}

impl<T: Serialize> Serialize for BatchList<T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.held.items.serialize(serializer)
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for BatchList<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Vec::deserialize(deserializer).map(Self::new)
    }
}

#[cfg(feature = "contract-schema")]
impl<T: schemars::JsonSchema> schemars::JsonSchema for BatchList<T> {
    fn inline_schema() -> bool {
        <Vec<T> as schemars::JsonSchema>::inline_schema()
    }

    fn schema_name() -> std::borrow::Cow<'static, str> {
        <Vec<T> as schemars::JsonSchema>::schema_name()
    }

    fn schema_id() -> std::borrow::Cow<'static, str> {
        <Vec<T> as schemars::JsonSchema>::schema_id()
    }

    fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        <Vec<T> as schemars::JsonSchema>::json_schema(generator)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    fn digest_of(items: &[u64]) -> Result<Digest256, String> {
        let bytes: Vec<u8> = items.iter().flat_map(|item| item.to_be_bytes()).collect();
        Digest256::framed(b"eg/batch-list-test/v1", &[&bytes])
    }

    fn known(items: Vec<u64>) -> BatchList<u64> {
        let list = BatchList::from(items);
        list.content_digest(digest_of).unwrap();
        list.whole_digest(digest_of).unwrap();
        list
    }

    // spec: MEDULLA-DURABLE-KERNEL-R086.20
    #[test]
    fn a_digest_is_computed_once_and_a_refusal_is_not_kept() {
        let list = BatchList::from(vec![1, 2]);
        assert!(list.content_digest(|_| Err("refused".into())).is_err());
        let runs = Cell::new(0);
        for _ in 0..3 {
            let digest = list.content_digest(|items| {
                runs.set(runs.get() + 1);
                digest_of(items)
            });
            assert_eq!(digest, digest_of(&[1, 2]));
        }
        assert_eq!(runs.get(), 1);
    }

    /// Every way to change the items drops the digest, also one that changes nothing in the end.
    // spec: MEDULLA-DURABLE-KERNEL-R086.20
    #[test]
    fn every_mutable_access_drops_the_digest() {
        type Change = fn(&mut BatchList<u64>);
        let changes: [Change; 8] = [
            |list| list.push(3),
            |list| list[0] = 9,
            |list| list.swap(0, 1),
            |list| list.iter_mut().for_each(|item| *item += 1),
            |list| {
                for item in list {
                    *item += 1;
                }
            },
            |list| list.clear(),
            |list| list.truncate(1),
            |list| drop(list.last_mut()),
        ];
        for (at, change) in changes.into_iter().enumerate() {
            let mut list = known(vec![1, 2]);
            change(&mut list);
            assert!(!list.knows_a_digest(), "change {at}");
            assert_eq!(list.content_digest(digest_of), digest_of(&list), "{at}");
        }
    }

    /// A copy keeps the digest of its content; a change of one leaves the other as it was.
    // spec: MEDULLA-DURABLE-KERNEL-R086.20
    #[test]
    fn a_changed_copy_leaves_the_other_list_alone() {
        let first = known(vec![1, 2]);
        let mut copy = first.clone();
        assert!(copy.knows_a_digest());
        copy.push(3);
        assert!(!copy.knows_a_digest() && first.knows_a_digest());
        assert_eq!((first.len(), copy.len()), (2, 3));
        assert_eq!(first.content_digest(digest_of), digest_of(&[1, 2]));
        assert_eq!(copy.content_digest(digest_of), digest_of(&[1, 2, 3]));
    }

    /// What is written is the plain list, so what is read brings no digest with it.
    // spec: MEDULLA-DURABLE-KERNEL-R086.20
    #[test]
    fn a_list_that_was_read_knows_no_digest() {
        let list = known(vec![1, 2]);
        let bytes = rmp_serde::to_vec_named(&list).unwrap();
        assert_eq!(bytes, rmp_serde::to_vec_named(&vec![1_u64, 2]).unwrap());
        let read: BatchList<u64> = rmp_serde::from_slice(&bytes).unwrap();
        assert!(!read.knows_a_digest());
        assert_eq!(read, list);
        assert!(!BatchList::from(Vec::from(list)).knows_a_digest());
    }
}
