//! Ordered pages: a pack's lists have no entry cap, only a bound on one page.
//!
//! MEDULLA-TYPED-PACKS-R023.1. A connector with one tool per API operation serves
//! thousands of entries, so every list a pack carries (the index entries, the import
//! record's entries, the retire request's URIs and the retire result) arrives as ordered
//! pages. A page carries at most [`MAX_PACK_PAGE_ENTRIES`] items, its position and the
//! digest of the page before it, so no single decode is unbounded and a missing,
//! duplicate, reordered or altered page is detected from the chain alone.

use medulla_method_contract::{contract::BoundedVec, contract::Digest256};
use serde::{Deserialize, Serialize};

use super::index::PackEntry;
use super::record::PackEntryRecord;

/// Most items one page may carry. The per-page decode bound.
pub const MAX_PACK_PAGE_ENTRIES: usize = 1024;

/// Framing domain of one page.
pub const PAGE_DIGEST_DOMAIN: &[u8] = b"eg/connector-pack-page/v1";

/// The digest the first page names as its predecessor.
pub fn first_page_predecessor() -> Digest256 {
    Digest256::from_bytes([0u8; 32])
}

/// One page of a list.
pub trait PackPage: Sized {
    type Item;
    fn position(&self) -> u32;
    fn previous_page_digest(&self) -> &Digest256;
    fn items(&self) -> &[Self::Item];
    fn build(position: u32, previous: Digest256, items: Vec<Self::Item>) -> Result<Self, String>;
    /// The bytes one item contributes to its page digest. An index entry contributes its
    /// framed entry digest, so a sender in another language reproduces it from the same
    /// digest it already computes for the pack digest.
    fn item_bytes(item: &Self::Item) -> Result<Vec<u8>, String>;

    /// The digest of this page: its position, its predecessor, the item count and each item.
    fn page_digest(&self) -> Result<Digest256, String> {
        let position = self.position().to_be_bytes();
        let count = (self.items().len() as u64).to_be_bytes();
        let items = self
            .items()
            .iter()
            .map(Self::item_bytes)
            .collect::<Result<Vec<_>, _>>()?;
        let mut fields: Vec<&[u8]> =
            vec![&position, self.previous_page_digest().as_bytes(), &count];
        fields.extend(items.iter().map(Vec::as_slice));
        Digest256::framed(PAGE_DIGEST_DOMAIN, &fields)
    }
}

macro_rules! define_page {
    ($(#[$meta:meta])* $name:ident, $item:ty, $bytes:expr) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(deny_unknown_fields)]
        #[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
        pub struct $name {
            /// Zero-based position of this page in its list.
            pub position: u32,
            /// The digest of the page before this one; the first page names the zero digest.
            pub previous_page_digest: Digest256,
            pub entries: BoundedVec<$item, { MAX_PACK_PAGE_ENTRIES }>,
        }

        impl PackPage for $name {
            type Item = $item;
            fn position(&self) -> u32 {
                self.position
            }
            fn previous_page_digest(&self) -> &Digest256 {
                &self.previous_page_digest
            }
            fn items(&self) -> &[$item] {
                self.entries.as_slice()
            }
            fn build(
                position: u32,
                previous_page_digest: Digest256,
                items: Vec<$item>,
            ) -> Result<Self, String> {
                Ok(Self {
                    position,
                    previous_page_digest,
                    entries: BoundedVec::new(items).map_err(|error| error.to_string())?,
                })
            }
            fn item_bytes(item: &$item) -> Result<Vec<u8>, String> {
                let bytes: fn(&$item) -> Result<Vec<u8>, String> = $bytes;
                bytes(item)
            }
        }
    };
}

define_page!(
    /// One page of a pack index's entries.
    PackEntryPage,
    PackEntry,
    |entry| super::digest::entry_digest(entry).map(|digest| digest.as_bytes().to_vec())
);
define_page!(
    /// One page of the import record's entries.
    PackEntryRecordPage,
    PackEntryRecord,
    |record| serde_json::to_vec(record).map_err(|error| error.to_string())
);
define_page!(
    /// One page of entry URIs (a retire request).
    PackUriPage,
    String,
    |uri| Ok(uri.as_bytes().to_vec())
);
define_page!(
    /// One page of retired components (a retire result).
    PackRetiredPage,
    medulla_agent_types::agent_component::ComponentDependency,
    |dependency| serde_json::to_vec(dependency).map_err(|error| error.to_string())
);

/// Split `items` into a chained list of pages.
pub fn paginate<P: PackPage>(items: Vec<P::Item>) -> Result<Vec<P>, String> {
    let mut pages: Vec<P> = Vec::new();
    let mut previous = first_page_predecessor();
    let mut rest = items.into_iter().peekable();
    let mut position = 0u32;
    while rest.peek().is_some() {
        let chunk: Vec<P::Item> = rest.by_ref().take(MAX_PACK_PAGE_ENTRIES).collect();
        let page = P::build(position, previous, chunk)?;
        previous = page.page_digest()?;
        pages.push(page);
        position = position
            .checked_add(1)
            .ok_or_else(|| "page position overflow".to_string())?;
    }
    Ok(pages)
}

/// Refuse a list whose pages are missing, duplicated, reordered or altered: positions run
/// from zero without a gap and every page names the digest of the page before it.
pub fn verify_pages<P: PackPage>(pages: &[P]) -> Result<(), String> {
    let mut previous = first_page_predecessor();
    for (expected, page) in pages.iter().enumerate() {
        if page.position() as usize != expected {
            return Err(format!(
                "page {expected} is missing, duplicated or out of order (position {})",
                page.position()
            ));
        }
        if *page.previous_page_digest() != previous {
            return Err(format!(
                "page {expected} does not follow the digest of the page before it"
            ));
        }
        previous = page.page_digest()?;
    }
    Ok(())
}

/// Every item of every page, in order.
pub fn flatten_pages<P: PackPage>(pages: &[P]) -> impl Iterator<Item = &P::Item> {
    pages.iter().flat_map(|page| page.items().iter())
}

/// How many items the pages carry.
pub fn count_pages<P: PackPage>(pages: &[P]) -> usize {
    pages.iter().map(|page| page.items().len()).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn uris(count: usize) -> Vec<String> {
        (0..count).map(|index| format!("tool://t{index}")).collect()
    }

    // spec: MEDULLA-TYPED-PACKS-R023.1
    #[test]
    fn a_list_past_one_page_chains_its_pages_and_flattens_in_order() {
        let pages: Vec<PackUriPage> = paginate(uris(2 * MAX_PACK_PAGE_ENTRIES + 5)).unwrap();
        assert_eq!(pages.len(), 3);
        assert_eq!(pages[2].entries.len(), 5);
        verify_pages(&pages).unwrap();
        assert_eq!(count_pages(&pages), 2 * MAX_PACK_PAGE_ENTRIES + 5);
        let flat: Vec<&String> = flatten_pages(&pages).collect();
        assert_eq!(flat[MAX_PACK_PAGE_ENTRIES], "tool://t1024");
    }

    // spec: MEDULLA-TYPED-PACKS-R023.1
    #[test]
    fn a_missing_duplicate_reordered_or_altered_page_is_refused() {
        let pages: Vec<PackUriPage> = paginate(uris(3 * MAX_PACK_PAGE_ENTRIES)).unwrap();
        let mut missing = pages.clone();
        missing.remove(1);
        assert!(verify_pages(&missing).is_err());
        let mut duplicate = pages.clone();
        duplicate.insert(1, pages[0].clone());
        assert!(verify_pages(&duplicate).is_err());
        let mut reordered = pages.clone();
        reordered.swap(1, 2);
        assert!(verify_pages(&reordered).is_err());
        let mut altered = pages.clone();
        altered[0] = PackUriPage::build(
            0,
            first_page_predecessor(),
            vec!["tool://other".to_string()],
        )
        .unwrap();
        assert!(verify_pages(&altered).is_err());
        assert!(verify_pages::<PackUriPage>(&[]).is_ok());
    }

    // spec: MEDULLA-TYPED-PACKS-R023.1
    #[test]
    fn one_page_over_the_decode_bound_does_not_decode() {
        let page: PackUriPage = PackPage::build(0, first_page_predecessor(), uris(1)).unwrap();
        let mut value = serde_json::to_value(&page).unwrap();
        value["entries"] = serde_json::json!(uris(MAX_PACK_PAGE_ENTRIES + 1));
        assert!(serde_json::from_value::<PackUriPage>(value).is_err());
    }
}
