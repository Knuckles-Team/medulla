//! The byte-block value model for the tiered cache (CONCEPT:MEDULLA-KG.memory.byte-bounded-tiers).
//!
//! A [`TieredCache`](crate::TieredCache) value is a **byte block** (a KV-cache page: a
//! contiguous run of attention key/value bytes for a token span). To move a value
//! DOWN a tier the cache must render it to bytes (to compress it for WARM, or to write
//! it to the durable COLD tier), and to promote it back UP it must rebuild the value
//! from those bytes. [`CacheValue`] is that seam.
//!
//! It is implemented for the canonical byte-block type [`Block`] (`Vec<u8>`), so the
//! common case — `TieredCache<K, Block>` — needs no work from the caller; richer value
//! types can implement it to participate in tiering.

use std::borrow::Cow;
use std::ops::Deref;
use std::sync::Arc;

/// The canonical KV-cache byte block: a page of contiguous key/value bytes.
pub type Block = Vec<u8>;

/// A refcounted, immutable byte block. A clone shares the bytes, so a HOT read hands a
/// reader the stored block with no copy (MEDULLA-DURABLE-KERNEL-R042.8, case
/// `rendition_read`); the bytes are copied once, when the block enters the cache.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SharedBlock(Arc<[u8]>);

impl SharedBlock {
    /// The block as an owned byte vector (one copy).
    pub fn to_vec(&self) -> Vec<u8> {
        self.0.to_vec()
    }
}

impl From<Vec<u8>> for SharedBlock {
    fn from(bytes: Vec<u8>) -> Self {
        Self(Arc::from(bytes))
    }
}

impl Deref for SharedBlock {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        &self.0
    }
}

impl AsRef<[u8]> for SharedBlock {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

impl PartialEq<Vec<u8>> for SharedBlock {
    fn eq(&self, other: &Vec<u8>) -> bool {
        *self.0 == **other
    }
}

impl CacheValue for SharedBlock {
    fn as_bytes(&self) -> Cow<'_, [u8]> {
        Cow::Borrowed(&self.0)
    }
    fn from_bytes(bytes: &[u8]) -> Self {
        Self(Arc::from(bytes))
    }
    fn byte_len(&self) -> usize {
        self.0.len()
    }
}

/// A cache value that can be rendered to / rebuilt from bytes so the tiered cache can
/// compress it (WARM) and offload it (COLD), per CONCEPT:MEDULLA-KG.memory.byte-bounded-tiers.
pub trait CacheValue: Clone {
    /// The value as a byte block. `Cow` so the common `Vec<u8>` case is zero-copy.
    fn as_bytes(&self) -> Cow<'_, [u8]>;

    /// Rebuild the value from a byte block (the inverse of [`as_bytes`](Self::as_bytes)),
    /// used when a block is promoted back into the HOT tier from WARM/COLD.
    fn from_bytes(bytes: &[u8]) -> Self;

    /// The value's size in bytes — the unit ALL capacity accounting is done in
    /// (CONCEPT:MEDULLA-KG.memory.byte-bounded-tiers: tiers are bounded by bytes, not entry count).
    fn byte_len(&self) -> usize {
        self.as_bytes().len()
    }
}

impl CacheValue for Vec<u8> {
    fn as_bytes(&self) -> Cow<'_, [u8]> {
        Cow::Borrowed(self)
    }
    fn from_bytes(bytes: &[u8]) -> Self {
        bytes.to_vec()
    }
    fn byte_len(&self) -> usize {
        self.len()
    }
}

impl CacheValue for String {
    fn as_bytes(&self) -> Cow<'_, [u8]> {
        Cow::Borrowed(str::as_bytes(self))
    }
    fn from_bytes(bytes: &[u8]) -> Self {
        String::from_utf8_lossy(bytes).into_owned()
    }
}
