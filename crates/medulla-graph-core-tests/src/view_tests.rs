//! White-box tests of `medulla_graph_core::graph::view`.

use medulla_graph_core::graph::GraphView;

mod restrict_tests {
    use super::*;
    use std::collections::HashSet;

    fn chain() -> GraphView {
        let mut view = GraphView::default();
        for id in ["a", "b", "c", "d"] {
            view.overlay_add_node(id.to_string(), Vec::new());
        }
        for (source, target) in [("a", "b"), ("b", "c"), ("c", "d")] {
            assert!(view.overlay_add_edge(source.to_string(), target.to_string(), Vec::new()));
        }
        view
    }

    fn keep(ids: &[&str]) -> HashSet<String> {
        ids.iter().map(|id| id.to_string()).collect()
    }

    // spec: MEDULLA-FEDERATED-QUERY-R743.2
    #[test]
    fn restricting_keeps_the_induced_subgraph_and_drops_incident_edges() {
        let mut view = chain();
        let kept = view.restrict_to_nodes(&keep(&["a", "b", "d"]));
        assert_eq!(kept, 3);
        assert!(view.has_node("a") && view.has_node("b") && view.has_node("d"));
        assert!(!view.has_node("c"));
        assert!(view.has_edge("a", "b"));
        assert!(!view.has_edge("b", "c") && !view.has_edge("c", "d"));
        assert_eq!(view.graph.edge_count(), 1);
        assert!(view
            .edge_properties
            .keys()
            .all(|(s, t)| s != "c" && t != "c"));
    }

    // spec: MEDULLA-FEDERATED-QUERY-R743.2
    #[test]
    fn an_id_the_view_does_not_hold_is_ignored_and_an_empty_keep_clears_the_view() {
        let mut view = chain();
        assert_eq!(view.restrict_to_nodes(&keep(&["a", "ghost"])), 1);
        assert!(!view.has_node("ghost"));
        assert_eq!(view.restrict_to_nodes(&HashSet::new()), 0);
        assert_eq!(view.graph.node_count(), 0);
        assert!(view.edge_properties.is_empty());
    }
}
