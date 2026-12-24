//! White-box tests of `medulla_graph_core::index::change_set`.

use medulla_graph_core::index::{ChangeSet, EdgeRels};

mod tests {
    use super::*;

    fn blob(value: serde_json::Value) -> Vec<u8> {
        rmp_serde::to_vec_named(&value).unwrap()
    }

    #[test]
    fn edge_rels_reads_relationship_types_and_flags_undecodable_blobs() {
        let typed = blob(serde_json::json!({"relationship": "KNOWS"}));
        let untyped = blob(serde_json::json!({"weight": 1}));
        let rels = EdgeRels::from_blobs([typed.as_slice(), untyped.as_slice()]);
        assert_eq!(rels.types.iter().collect::<Vec<_>>(), vec!["KNOWS"]);
        assert!(rels.touched && !rels.unattributed);
        let broken = EdgeRels::from_blobs([&[0xc1u8][..]]);
        assert!(
            broken.unattributed,
            "an undecodable edge blob cannot be attributed"
        );
        assert!(EdgeRels::from_blobs(std::iter::empty()).is_empty());
    }

    #[test]
    fn uncaptured_removals_are_unattributed_and_captured_ones_carry_types() {
        let mut uncaptured = ChangeSet::new();
        uncaptured.record_remove_edge("a".into(), "b".into());
        assert!(uncaptured.removed_edge_rels.unattributed);

        let mut captured = ChangeSet::new();
        let rels =
            EdgeRels::from_blobs([blob(serde_json::json!({"relationship": "CITES"})).as_slice()]);
        captured.record_remove_edge_captured("a".into(), "b".into(), rels);
        assert!(!captured.removed_edge_rels.unattributed);
        assert!(captured.removed_edge_rels.types.contains("CITES"));
    }

    #[test]
    fn the_first_replaced_image_of_a_batch_wins() {
        let mut change = ChangeSet::new();
        change.record_replaced_node("n".into(), vec![1]);
        change.record_replaced_node("n".into(), vec![2]);
        assert_eq!(change.replaced_node_props.get("n"), Some(&vec![1]));
    }
}
