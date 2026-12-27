//! One page of a served list (MEDULLA-DURABLE-KERNEL-R103.2).
//!
//! A list is walked whole and keeps only the entries of its page. The page is full or it is the
//! last one, and the cursor is there exactly when one more entry follows.

use std::collections::BTreeMap;

/// Most entries of one page, and their number when the caller asks for none.
pub const LIST_PAGE_ROWS: u32 = 500;

/// The entries of one page, collected from a walk in any order.
pub struct ListPage<T> {
    after: Option<String>,
    rows: usize,
    // The first entries after the cursor by id, one more than the page holds.
    held: BTreeMap<String, T>,
}

impl<T> ListPage<T> {
    /// The page after the entry `cursor` names, of at most `limit` entries.
    pub fn new(cursor: Option<String>, limit: Option<u32>) -> Self {
        let rows = limit.unwrap_or(LIST_PAGE_ROWS).clamp(1, LIST_PAGE_ROWS);
        Self {
            after: cursor,
            rows: rows as usize,
            held: BTreeMap::new(),
        }
    }

    /// Whether an entry with this id would stand on the page, so far.
    pub fn wants(&self, id: &str) -> bool {
        if self.after.as_deref().is_some_and(|after| id <= after) {
            return false;
        }
        let last = self.held.last_key_value();
        self.held.len() <= self.rows || last.is_some_and(|(last, _)| id < last.as_str())
    }

    /// Take the entry `id` when it stands on the page.
    pub fn offer(&mut self, id: String, entry: T) {
        if self.wants(&id) {
            self.held.insert(id, entry);
            if self.held.len() > self.rows + 1 {
                self.held.pop_last();
            }
        }
    }

    /// The entries in the order of their ids, and the cursor of the next page if there is one.
    pub fn finish(mut self) -> (Vec<T>, Option<String>) {
        let mut next = None;
        if self.held.len() > self.rows {
            self.held.pop_last();
            next = self.held.last_key_value().map(|(id, _)| id.clone());
        }
        (self.held.into_values().collect(), next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: MEDULLA-DURABLE-KERNEL-R103.2
    #[test]
    fn the_pages_of_a_list_give_each_entry_once_and_in_order() {
        let ids: Vec<String> = (0..1_234).map(|n| format!("{n:05}")).collect();
        let mut seen = Vec::new();
        let mut cursor = None;
        loop {
            let mut page = ListPage::new(cursor, Some(100));
            // The walk gives them in another order.
            for id in ids.iter().rev() {
                page.offer(id.clone(), id.clone());
                assert!(page.held.len() <= 101, "a page keeps itself and one more");
            }
            let (entries, next) = page.finish();
            seen.extend(entries);
            cursor = next;
            if cursor.is_none() {
                break;
            }
        }
        assert_eq!(seen, ids);
    }

    // spec: MEDULLA-DURABLE-KERNEL-R103.2
    #[test]
    fn a_full_page_without_a_further_entry_has_no_cursor() {
        let mut page = ListPage::new(None, Some(2));
        page.offer("a".into(), 1);
        page.offer("b".into(), 2);
        assert_eq!(page.finish(), (vec![1, 2], None));
        assert_eq!(ListPage::<u8>::new(None, Some(0)).rows, 1);
        assert_eq!(ListPage::<u8>::new(None, Some(u32::MAX)).rows, 500);
    }
}
