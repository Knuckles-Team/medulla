//! The keyset page every tenant-bound native listing shares (`ListWorkItems`,
//! `ListControlLeases`, `GapList`; MEDULLA-DURABLE-KERNEL-R028.10).
//!
//! A page is filled with items that match, or it is the last one. It closes when it holds the
//! caller's limit or the byte bound and one more item follows; only then it carries a cursor
//! (see [`crate::tenant_cursor`]), bound to the tenant and to the last item the page shows. So
//! a row the reader may not see is neither counted nor hinted at. A listing says which rows it
//! asks for ([`ListScope`]) and how one stored row projects to its item.

use serde_json::{Map, Value};

use crate::tenant_cursor::CursorFamily;

/// Most stored bytes of the items of one page. The first item always fits.
pub const MAX_KEYSET_PAGE_BYTES: usize = 4 * 1024 * 1024;

/// The rows a listing asks for, in the terms the store keeps its index by. A `None` is no
/// filter. The listing's own `select` still judges every row the index names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListScope<'a> {
    /// The `node_type` of the rows.
    pub node_type: &'static str,
    pub tenant: &'a str,
    /// The kind of a work item or a lease, the source of a gap.
    pub kind: Option<&'a str>,
    /// The words of the stored states as they stand in the key of the entry, all when empty; each
    /// kind of row has a machine of its own.
    pub state_words: Vec<String>,
    /// Only rows whose lease ended before this time.
    pub lease_ended_before_ms: Option<u64>,
    /// Only the ended rows of this conversation, in the order of their end, newest first.
    pub conversation: Option<&'a str>,
    /// The principal that submitted the row.
    pub owner: Option<&'a str>,
}

/// One tenant-bound native listing.
pub trait KeysetListing {
    type Item;
    /// The listing's cursor family.
    const CURSOR: CursorFamily;
    /// The tenant the listing is bound to (and its cursor minted for).
    fn tenant(&self) -> &str;
    /// Most items one page may return.
    fn limit(&self) -> usize;
    /// The rows the listing asks for.
    fn scope(&self) -> ListScope<'_>;
    /// The item one stored row contributes, `None` when it is not the
    /// tenant's or does not pass the listing's filters.
    fn select(&self, row_id: &str, row: &Map<String, Value>) -> Result<Option<Self::Item>, String>;
}

/// All native listing requests bind their cursor to a `tenant: String` and
/// bound the page with `limit: u32`; keep that projection in one place.
#[macro_export]
macro_rules! keyset_tenant_limit_methods {
    ($this:tt) => {
        fn tenant(&$this) -> &str {
            &$this.tenant
        }

        fn limit(&$this) -> usize {
            $this.limit as usize
        }
    };
}

/// One page: at most `limit` items, and the cursor when more follow.
#[derive(Debug, Clone, PartialEq)]
pub struct KeysetPage<T> {
    pub items: Vec<T>,
    pub next_cursor: Option<String>,
    /// How many stored rows the page read.
    pub rows_read: usize,
}

/// One page under construction, fed rows in key order.
pub struct KeysetScan<'r, L: KeysetListing> {
    listing: &'r L,
    items: Vec<L::Item>,
    rows_read: usize,
    bytes: usize,
    last_shown: Option<String>,
    more_follow: bool,
}

impl<'r, L: KeysetListing> KeysetScan<'r, L> {
    pub fn new(listing: &'r L) -> Self {
        Self {
            listing,
            items: Vec::new(),
            rows_read: 0,
            bytes: 0,
            last_shown: None,
            more_follow: false,
        }
    }

    /// Take the row `row_id` of `row_bytes` stored bytes, which stands at `position` of the order. `false` closes the page: it is full, and this
    /// row is an item that follows it.
    pub fn offer(
        &mut self,
        (position, row_id): (&str, &str),
        row_bytes: usize,
        row: &Map<String, Value>,
    ) -> Result<bool, String> {
        self.rows_read += 1;
        let Some(item) = self.listing.select(row_id, row)? else {
            return Ok(true);
        };
        let full = self.items.len() >= self.listing.limit()
            || (!self.items.is_empty() && self.bytes >= MAX_KEYSET_PAGE_BYTES);
        if full {
            self.more_follow = true;
            return Ok(false);
        }
        self.bytes = self.bytes.saturating_add(row_bytes);
        self.items.push(item);
        self.last_shown = Some(position.to_string());
        Ok(true)
    }

    /// Close the page. It carries a cursor exactly when an item follows it.
    pub fn finish(self) -> KeysetPage<L::Item> {
        let next_cursor = self
            .last_shown
            .filter(|_| self.more_follow)
            .map(|row_id| L::CURSOR.encode(self.listing.tenant(), &row_id));
        KeysetPage {
            items: self.items,
            next_cursor,
            rows_read: self.rows_read,
        }
    }
}

/// Most keys an exact-pair filter (`metadata_match`, `grant_match`) may name.
pub const MAX_PAIR_FILTER_KEYS: usize = 8;
/// Longest key an exact-pair filter may name.
const MAX_PAIR_FILTER_KEY_BYTES: usize = 512;

/// Validate an optional exact top-level key/value filter.
pub fn validate_pair_filter(
    field: &str,
    wanted: Option<&Map<String, Value>>,
) -> Result<(), String> {
    let Some(wanted) = wanted else {
        return Ok(());
    };
    let keys_ok = wanted
        .keys()
        .all(|key| !key.trim().is_empty() && key.len() <= MAX_PAIR_FILTER_KEY_BYTES);
    if wanted.is_empty() || wanted.len() > MAX_PAIR_FILTER_KEYS || !keys_ok {
        return Err(format!(
            "{field} must name 1..={MAX_PAIR_FILTER_KEYS} bounded keys"
        ));
    }
    Ok(())
}

/// Whether `have` holds every one of `wanted`'s top-level pairs exactly.
pub fn matches_pairs(wanted: Option<&Map<String, Value>>, have: &Map<String, Value>) -> bool {
    wanted.is_none_or(|wanted| {
        wanted
            .iter()
            .all(|(key, value)| have.get(key) == Some(value))
    })
}
