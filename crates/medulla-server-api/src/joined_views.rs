//! The joined views of the graphs a question reads together (MEDULLA-FEDERATED-QUERY-R768.1).
//!
//! A joined view stands for the views it was made from. Each of those was filtered for one reader
//! at one version of its graph and is never changed; a write, or another right of the reader,
//! gives another view. So a joined view is used again only for the very same views, and a view
//! that is gone can not be asked for again.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};

use medulla_graph_core::graph::GraphView;
use medulla_kernel::lock_recovery::LockRecovery as _;

struct Entry {
    parts: Vec<Weak<GraphView>>,
    /// Built by the first question that needs it, while the others wait for it.
    view: Arc<OnceLock<Arc<GraphView>>>,
    bytes: u64,
}

impl Entry {
    fn stands_for(&self, parts: &[Arc<GraphView>]) -> bool {
        self.parts.len() == parts.len()
            && self
                .parts
                .iter()
                .zip(parts)
                .all(|(held, part)| std::ptr::eq(held.as_ptr(), Arc::as_ptr(part)))
    }

    fn outlived(&self) -> bool {
        self.parts.iter().any(|part| part.strong_count() == 0)
    }
}

/// The joined views that are kept, the one used last at the end.
pub struct JoinedViews {
    kept: Mutex<Vec<Entry>>,
    bound: AtomicU64,
}

impl Default for JoinedViews {
    fn default() -> Self {
        let memory = medulla_resource::detect_capacity().reserved_ram_bytes();
        Self {
            kept: Mutex::default(),
            bound: AtomicU64::new(memory / 10),
        }
    }
}

impl JoinedViews {
    /// Keep at most a fourth of `budget`, the memory budget of the engine.
    pub fn keep_within(&self, budget: u64) {
        self.bound.store(budget / 4, Ordering::Relaxed);
    }

    /// The view of `parts` together. A single part is its own view. It blocks while the view is
    /// built.
    pub fn of(&self, parts: Vec<Arc<GraphView>>) -> Arc<GraphView> {
        if let [only] = parts.as_slice() {
            return Arc::clone(only);
        }
        let slot = {
            let mut kept = self.kept.lock_or_panic("joined views");
            kept.retain(|entry| !entry.outlived());
            let entry = match kept.iter().position(|entry| entry.stands_for(&parts)) {
                Some(at) => kept.remove(at),
                None => Entry {
                    parts: parts.iter().map(Arc::downgrade).collect(),
                    view: Arc::default(),
                    bytes: 0,
                },
            };
            let slot = Arc::clone(&entry.view);
            kept.push(entry);
            slot
        };
        let view = Arc::clone(slot.get_or_init(|| Arc::new(join(&parts))));
        self.count(&slot, &view);
        view
    }

    /// Count a view that was built, and let the ones used longest ago go while all of them
    /// together are above the bound. Whoever reads one keeps it until the answer is made.
    fn count(&self, slot: &Arc<OnceLock<Arc<GraphView>>>, view: &GraphView) {
        let bound = self.bound.load(Ordering::Relaxed);
        let mut kept = self.kept.lock_or_panic("joined views");
        let Some(entry) = kept
            .iter_mut()
            .find(|entry| Arc::ptr_eq(&entry.view, slot) && entry.bytes == 0)
        else {
            return;
        };
        entry.bytes = own_bytes(view);
        let mut total: u64 = kept.iter().map(|entry| entry.bytes).sum();
        while total > bound {
            total -= kept.remove(0).bytes;
        }
    }

    /// Test seam: how many joined views are kept.
    #[cfg(any(test, feature = "test-support"))]
    pub fn held(&self) -> usize {
        self.kept.lock_or_panic("joined views").len()
    }
}

fn join(parts: &[Arc<GraphView>]) -> GraphView {
    let mut view = medulla_rdf::sparql::merge_views(parts.iter().map(|part| &**part));
    view.kept_until_ms = parts.iter().filter_map(|part| part.kept_until_ms).min();
    view
}

/// About the memory a joined view and the index of its statements take beside its parts, which
/// share the rows with it.
fn own_bytes(view: &GraphView) -> u64 {
    let nodes: usize = view
        .node_properties
        .keys()
        .map(|id| 2 * id.len() + 200)
        .sum();
    let edges: usize = view
        .edge_properties
        .iter()
        .map(|((from, to), blobs)| from.len() + to.len() + 24 * blobs.len() + 120)
        .sum();
    (nodes + edges) as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(id: &str) -> Arc<GraphView> {
        let mut view = GraphView::default();
        let row = serde_json::json!({ "name": id });
        let row = rmp_serde::to_vec_named(&row).expect("a row");
        view.node_properties.insert(id.to_string(), Arc::new(row));
        Arc::new(view)
    }

    // spec: MEDULLA-FEDERATED-QUERY-R768.1
    #[test]
    fn a_view_is_kept_for_the_same_graphs_only() {
        let views = JoinedViews::default();
        let (a, b) = (part("a"), part("b"));
        assert!(
            Arc::ptr_eq(&views.of(vec![a.clone()]), &a),
            "no copy of one"
        );
        let first = views.of(vec![a.clone(), b.clone()]);
        assert_eq!(first.node_properties.len(), 2);
        assert!(Arc::ptr_eq(&first, &views.of(vec![a.clone(), b.clone()])));
        // Another view of the same graph, for another reader or a later version.
        let other = part("b");
        let second = views.of(vec![a.clone(), other]);
        assert!(!Arc::ptr_eq(&first, &second));
        assert!(
            !Arc::ptr_eq(&first, &views.of(vec![b, a.clone()])),
            "in their order"
        );
        // The parts of all three but `a` are gone.
        views.of(vec![a, part("c")]);
        assert_eq!(views.held(), 1);
    }

    // spec: MEDULLA-FEDERATED-QUERY-R768.1
    #[test]
    fn a_joined_view_ends_with_the_first_of_its_parts() {
        let ends = |at: u64| {
            Arc::new(GraphView {
                kept_until_ms: Some(at),
                ..GraphView::default()
            })
        };
        let view = JoinedViews::default().of(vec![part("a"), ends(7), ends(5)]);
        assert_eq!(view.kept_until_ms, Some(5));
    }

    // spec: MEDULLA-FEDERATED-QUERY-R768.1
    #[test]
    fn the_views_stay_within_their_bound() {
        let views = JoinedViews::default();
        let parts: Vec<_> = (0..5).map(|i| part(&format!("n{i}"))).collect();
        let pair = |i: usize| vec![parts[i].clone(), parts[i + 1].clone()];
        let one = own_bytes(&views.of(pair(0)));
        views.keep_within(4 * (2 * one));
        let first = views.of(pair(0));
        views.of(pair(1));
        views.of(pair(0));
        views.of(pair(2));
        assert_eq!(views.held(), 2, "two fit");
        assert!(
            Arc::ptr_eq(&first, &views.of(pair(0))),
            "used last, so kept"
        );
        views.keep_within(0);
        let whole = views.of(pair(3));
        assert_eq!((whole.node_properties.len(), views.held()), (2, 0));
    }

    // spec: MEDULLA-FEDERATED-QUERY-R768.1
    #[test]
    fn questions_at_the_same_time_build_one_view() {
        let views = JoinedViews::default();
        let parts = vec![part("a"), part("b")];
        let built: Vec<_> = std::thread::scope(|scope| {
            let runs: Vec<_> = (0..8)
                .map(|_| scope.spawn(|| views.of(parts.clone())))
                .collect();
            runs.into_iter()
                .map(|run| run.join().expect("a view"))
                .collect()
        });
        assert!(built.iter().all(|view| Arc::ptr_eq(view, &built[0])));
    }
}
