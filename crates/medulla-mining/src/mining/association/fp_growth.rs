//! FP-Growth frequent-itemset engine for the association-mining namespace.

use std::collections::HashMap;

use super::{cancelled, sorted_unique, FrequentItemset, ItemId};

// ─────────────────────────── FP-Growth ───────────────────────────

/// Item -> arena indices of every FP-tree node carrying that item.
type FpHeaderTable = HashMap<ItemId, Vec<usize>>;

/// A node in the FP-tree.
struct FpNode {
    item: ItemId,
    count: usize,
    parent: Option<usize>,
    children: HashMap<ItemId, usize>,
}

/// Frequent itemsets via FP-Growth (CONCEPT:MEDULLA-KG.mining.fpgrowth-prefix-tree): build a
/// frequency-ordered prefix tree (FP-tree) of the transactions, then recursively
/// mine conditional pattern bases — NO candidate generation. Deterministic.
pub fn fpgrowth(transactions: &[Vec<ItemId>], min_count: usize) -> Vec<FrequentItemset> {
    let n = transactions.len();

    // Global item frequencies → keep only frequent items, ordered by descending
    // count (ties broken by item id for determinism).
    let mut freq: HashMap<ItemId, usize> = HashMap::new();
    for t in transactions {
        if cancelled() {
            return Vec::new();
        }
        for &item in sorted_unique(t).iter() {
            *freq.entry(item).or_insert(0) += 1;
        }
    }
    let mut order: Vec<(ItemId, usize)> = freq
        .iter()
        .filter(|&(_, &c)| c >= min_count)
        .map(|(&i, &c)| (i, c))
        .collect();
    order.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    let rank: HashMap<ItemId, usize> = order
        .iter()
        .enumerate()
        .map(|(r, &(item, _))| (item, r))
        .collect();

    // Project each transaction onto the frequent items in FP order.
    let projected: Vec<Vec<ItemId>> = transactions
        .iter()
        .map(|t| {
            let mut items: Vec<ItemId> = sorted_unique(t)
                .into_iter()
                .filter(|i| rank.contains_key(i))
                .collect();
            items.sort_by_key(|i| rank[i]);
            items
        })
        .filter(|t| !t.is_empty())
        .collect();

    let mut out: Vec<FrequentItemset> = Vec::new();
    fp_mine(&projected, min_count, n, &mut out);
    super::super::math::sort_by_length_then_items(&mut out, |itemset: &FrequentItemset| {
        &itemset.items
    });
    out
}

fn build_fp_tree(txns: &[Vec<ItemId>]) -> Option<(Vec<FpNode>, FpHeaderTable)> {
    let mut arena: Vec<FpNode> = vec![FpNode {
        item: ItemId::MAX,
        count: 0,
        parent: None,
        children: HashMap::new(),
    }];
    let mut header: FpHeaderTable = HashMap::new();
    for path in txns {
        if cancelled() {
            return None;
        }
        let mut cur = 0usize;
        for &item in path {
            let next = match arena[cur].children.get(&item) {
                Some(&idx) => {
                    arena[idx].count += 1;
                    idx
                }
                None => {
                    let idx = arena.len();
                    arena.push(FpNode {
                        item,
                        count: 1,
                        parent: Some(cur),
                        children: HashMap::new(),
                    });
                    arena[cur].children.insert(item, idx);
                    header.entry(item).or_default().push(idx);
                    idx
                }
            };
            cur = next;
        }
    }
    Some((arena, header))
}

fn fp_item_counts(arena: &[FpNode], header: &FpHeaderTable) -> HashMap<ItemId, usize> {
    header
        .iter()
        .map(|(&item, nodes)| {
            let count = nodes.iter().map(|&idx| arena[idx].count).sum();
            (item, count)
        })
        .collect()
}

fn fp_conditional_transactions(
    item: ItemId,
    arena: &[FpNode],
    header: &FpHeaderTable,
) -> Option<Vec<Vec<ItemId>>> {
    let mut conditional = Vec::new();
    for &leaf in &header[&item] {
        if cancelled() {
            return None;
        }
        let mut path: Vec<ItemId> = Vec::new();
        let mut parent = arena[leaf].parent;
        while let Some(idx) = parent {
            if arena[idx].item != ItemId::MAX {
                path.push(arena[idx].item);
            }
            parent = arena[idx].parent;
        }
        path.reverse();
        for _ in 0..arena[leaf].count {
            if !super::super::room::keep(path.len()) {
                return None;
            }
            conditional.push(path.clone());
        }
    }
    Some(conditional)
}

/// One conditional tree and the items of it that are left.
struct OpenTree {
    arena: Vec<FpNode>,
    header: FpHeaderTable,
    items: std::vec::IntoIter<(ItemId, usize)>,
    suffix: Vec<ItemId>,
}

impl OpenTree {
    /// The tree of `txns` (each a frequency-ordered item path), its frequent items in a
    /// deterministic order (ascending id).
    fn build(txns: &[Vec<ItemId>], suffix: Vec<ItemId>, min_count: usize) -> Option<Self> {
        let (arena, header) = build_fp_tree(txns)?;
        let mut items: Vec<(ItemId, usize)> = fp_item_counts(&arena, &header)
            .into_iter()
            .filter(|&(_, count)| count >= min_count)
            .collect();
        items.sort_unstable();
        Some(Self {
            arena,
            header,
            items: items.into_iter(),
            suffix,
        })
    }
}

/// Mine the FP-tree built from `txns` and the conditional trees under it, emitting every frequent
/// itemset. A suffix is as long as the longest transaction, so the open trees are kept in a list
/// and not on the stack.
fn fp_mine(txns: &[Vec<ItemId>], min_count: usize, n: usize, out: &mut Vec<FrequentItemset>) {
    let mut open = Vec::new();
    open.extend(OpenTree::build(txns, Vec::new(), min_count));
    while let Some(tree) = open.last_mut() {
        if cancelled() {
            return;
        }
        let Some((item, count)) = tree.items.next() else {
            open.pop();
            continue;
        };
        // Emit `suffix ∪ {item}` (stored sorted for a canonical key).
        let mut pattern = tree.suffix.clone();
        pattern.push(item);
        pattern.sort_unstable();
        super::super::room::keep(pattern.len());
        out.push(FrequentItemset {
            items: pattern,
            count,
            support: count as f64 / n as f64,
        });

        // Conditional pattern base: for each node of `item`, the prefix path
        // (root→parent) repeated `node.count` times.
        let Some(cond_txns) = fp_conditional_transactions(item, &tree.arena, &tree.header) else {
            return;
        };
        if !cond_txns.is_empty() {
            let mut suffix = tree.suffix.clone();
            suffix.push(item);
            let next = OpenTree::build(&cond_txns, suffix, min_count);
            for path in &cond_txns {
                super::super::room::give_back(1, path.len());
            }
            let Some(next) = next else {
                return;
            };
            open.push(next);
        }
    }
}
