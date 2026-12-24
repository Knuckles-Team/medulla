//! White-box tests of `medulla_graph_core::graph::txn_maintenance`.

use medulla_graph_core::graph::core_test_access::{importance_update, ImportanceChange};
use medulla_graph_core::graph::GraphCore;
use medulla_types::msgpack::decode_property_value;

mod tests {
    use super::*;

    fn core_with(importance: f64) -> GraphCore {
        let core = GraphCore::new();
        let props = serde_json::json!({"importance": importance, "last_access_ms": 0});
        core.add_node("m".into(), rmp_serde::to_vec_named(&props).unwrap());
        core
    }

    fn importance_of(core: &GraphCore) -> f64 {
        let blob = core.get_node_properties("m").expect("node present");
        decode_property_value(&blob)
            .unwrap()
            .get("importance")
            .and_then(|v| v.as_f64())
            .expect("importance present")
    }

    // spec: MEDULLA-DECISION-ENGINE-R651.8
    #[test]
    fn reinforce_and_decay_share_importance_update() {
        // The rule itself: capped addition, half-life decay, no-ops.
        let reinforce =
            |current, weight| importance_update(current, ImportanceChange::Reinforce { weight });
        assert_eq!(reinforce(2.0, 1.5), 3.5);
        assert_eq!(reinforce(9.5, 5.0), 10.0, "capped at the knob default");
        assert_eq!(reinforce(12.0, 1.0), 12.0, "never lowered by reinforcement");
        let decay = |current, elapsed_ms, half_life_ms| {
            importance_update(
                current,
                ImportanceChange::Decay {
                    elapsed_ms,
                    half_life_ms,
                },
            )
        };
        assert_eq!(decay(4.0, 100, 100), 2.0);
        assert_eq!(decay(4.0, 0, 100), 4.0);
        assert_eq!(decay(4.0, 100, 0), 4.0);

        // Both routes apply it: the stored value equals the rule's value.
        let core = core_with(9.0);
        assert!(core.reinforce("m", 10, 5.0));
        assert_eq!(importance_of(&core), reinforce(9.0, 5.0));
        assert!(core.decay_node("m", 10 + 1000, 1000));
        assert_eq!(importance_of(&core), decay(10.0, 1000, 1000));
    }

    fn memory(core: &GraphCore, id: &str, importance: f64, legal_hold: bool) {
        let props = serde_json::json!({
            "importance": importance, "legal_hold": legal_hold, "tenant_scope": "tenant-a",
        });
        core.add_node(id.into(), rmp_serde::to_vec_named(&props).unwrap());
    }

    fn props_of(core: &GraphCore, id: &str) -> serde_json::Map<String, serde_json::Value> {
        let blob = core.get_node_properties(id).expect("node present");
        match decode_property_value(&blob).unwrap() {
            serde_json::Value::Object(object) => object,
            other => panic!("node {id} holds {other:?}"),
        }
    }

    // spec: MEDULLA-DECISION-ENGINE-R617.4
    #[test]
    fn evict_below_skips_legal_hold() {
        for delete in [false, true] {
            let core = GraphCore::new();
            memory(&core, "held", 0.1, true);
            memory(&core, "free", 0.1, false);
            memory(&core, "kept", 0.9, true);
            core.add_edge(
                "held".into(),
                "kept".into(),
                rmp_serde::to_vec_named(&serde_json::json!({"relationship": "r"})).unwrap(),
            )
            .unwrap();
            let ids = ["held".to_string(), "free".to_string(), "kept".to_string()];
            let (pruned, live, held) = core.evict_below(&ids, 0.5, delete);
            // The held node below the threshold is reported; the one above it is no candidate.
            assert_eq!(held, ["held"], "delete={delete}");
            assert!(live.is_empty());
            let held_props = props_of(&core, "held");
            assert!(
                held_props.get("forgotten").is_none(),
                "a held node is never marked"
            );
            assert_eq!(held_props.get("importance"), Some(&serde_json::json!(0.1)));
            // Its edge stays, and only the free node was pruned.
            assert_eq!(core.get_edges().len(), 1, "the held node keeps its edges");
            assert_eq!(pruned, ["free"]);
            // One-off forget also refuses a held node.
            assert!(!core.forget("held", delete));
            assert!(core.get_node_properties("held").is_some());
        }
    }
}
