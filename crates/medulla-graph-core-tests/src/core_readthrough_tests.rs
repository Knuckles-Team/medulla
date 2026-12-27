//! White-box tests of `medulla_graph_core::graph::core_readthrough`.

use std::sync::Arc;

use medulla_graph_core::graph::GraphCore;

mod tests {
    use super::*;
    use std::sync::{Mutex, Weak};

    #[derive(Debug)]
    struct LockCheckingStore {
        core: Weak<GraphCore>,
        calls: Mutex<Vec<String>>,
    }

    impl medulla_graph_durable_tier::read_through::ReadThrough for LockCheckingStore {
        fn read_node_blob(
            &self,
            node_id: &str,
        ) -> medulla_graph_durable_tier::read_through::NodeReadOutcome {
            let core = self.core.upgrade().expect("graph remains alive");
            assert!(
                core.read_through_is_unlocked_for_test(),
                "the seam lock must be released before durable access"
            );
            self.calls.lock().unwrap().push(node_id.to_owned());
            medulla_graph_durable_tier::read_through::NodeReadOutcome::from_option(match node_id {
                "cold" => Some(vec![0, 255, 7]),
                "not-yet-loaded" => Some(vec![9, 0, 128]),
                _ => None,
            })
        }
    }

    #[derive(Debug)]
    struct OutcomeStore;

    impl medulla_graph_durable_tier::read_through::ReadThrough for OutcomeStore {
        fn read_node_blob(
            &self,
            node_id: &str,
        ) -> medulla_graph_durable_tier::read_through::NodeReadOutcome {
            use medulla_graph_durable_tier::read_through::NodeReadOutcome;
            match node_id {
                "present" => NodeReadOutcome::Present(vec![4, 2]),
                "down" => NodeReadOutcome::Unavailable("writer gone".to_owned()),
                _ => NodeReadOutcome::Absent,
            }
        }
    }

    // spec: MEDULLA-DURABLE-KERNEL-R086.1
    #[test]
    fn read_through_model_outcomes() {
        use medulla_graph_durable_tier::read_through::{NodeReadOutcome, ReadThroughError};
        let core = GraphCore::new();
        core.set_read_through(Arc::new(OutcomeStore));
        assert_eq!(
            core.get_node_properties_checked("present"),
            Ok(Some(vec![4, 2]))
        );
        assert_eq!(core.get_node_properties_checked("missing"), Ok(None));
        assert_eq!(
            core.get_node_properties_checked("down"),
            Err(ReadThroughError {
                node_id: "down".to_owned(),
                reason: "writer gone".to_owned(),
            })
        );
        assert_ne!(
            NodeReadOutcome::Unavailable("writer gone".to_owned()),
            NodeReadOutcome::Absent
        );
        // The in-process `Option` form keeps claiming no durability.
        assert_eq!(core.get_node_properties("present"), Some(vec![4, 2]));
        assert_eq!(core.get_node_properties("down"), None);
    }

    /// A store that counts how often it is asked.
    #[derive(Debug, Default)]
    struct CountedStore(std::sync::atomic::AtomicUsize);

    impl medulla_graph_durable_tier::read_through::ReadThrough for CountedStore {
        fn read_node_blob(
            &self,
            node_id: &str,
        ) -> medulla_graph_durable_tier::read_through::NodeReadOutcome {
            OutcomeStore.read_node_blob(node_id)
        }

        fn read_node_blobs(
            &self,
            node_ids: &[&str],
        ) -> Vec<medulla_graph_durable_tier::read_through::NodeReadOutcome> {
            self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            node_ids.iter().map(|id| self.read_node_blob(id)).collect()
        }
    }

    // spec: MEDULLA-DURABLE-KERNEL-R086.1, MEDULLA-FEDERATED-QUERY-R747.6
    #[test]
    fn many_rows_are_one_read_of_the_store_and_a_fault_is_no_absence() {
        let store = Arc::new(CountedStore::default());
        let asked = || store.0.load(std::sync::atomic::Ordering::SeqCst);
        let core = GraphCore::new();
        core.set_read_through(store.clone());
        core.add_node("held".into(), vec![1]);
        assert_eq!(
            core.get_nodes_properties_checked(&["missing", "held", "present"]),
            Ok(vec![None, Some(vec![1]), Some(vec![4, 2])])
        );
        assert_eq!(asked(), 1);
        assert_eq!(
            core.get_nodes_properties_checked(&["held"]),
            Ok(vec![Some(vec![1])])
        );
        assert_eq!(asked(), 1, "a row in memory asks nobody");
        let down = core.get_nodes_properties_checked(&["present", "down"]);
        assert_eq!(down.unwrap_err().node_id, "down");
        core.mark_bloom_complete();
        assert_eq!(
            core.get_nodes_properties_checked(&["missing", "down"]),
            Ok(vec![None, None]),
            "the filter over all ids answers for the store"
        );
        assert_eq!(asked(), 2);
    }

    // spec: MEDULLA-DURABLE-KERNEL-R086.13
    #[test]
    fn a_failed_read_refuses_the_commit_of_its_request() {
        let core = GraphCore::new();
        core.set_read_through(Arc::new(OutcomeStore));
        let commit_after = |id: &str| {
            medulla_semantic_index::unreadable::refuse_if_read(|| {
                let _ = core.get_node_properties(id);
                medulla_graph_core::unreadable::refuse_commit()
            })
            .expect("no vectors are read")
        };
        assert!(commit_after("present").is_ok());
        assert!(commit_after("missing").is_ok());
        assert!(commit_after("down").is_err());
    }

    // spec: MEDULLA-DURABLE-KERNEL-R064.4
    #[test]
    fn an_evicted_row_is_still_read_after_a_write_replaced_the_image() {
        let core = GraphCore::new();
        core.set_read_through(Arc::new(OutcomeStore));
        core.add_node("present".to_owned(), vec![4, 2]);
        core.add_node("hot".to_owned(), vec![1]);
        core.evict_resident_nodes(&["present".to_owned()]);
        // What the projection of a change envelope does: a copy of the graph, changed, comes back.
        core.install_committed_snapshot(core.snapshot(), 1).unwrap();
        assert_eq!(core.get_node_properties("present"), Some(vec![4, 2]));
        assert_eq!(core.get_node_properties("missing"), None);
    }

    #[test]
    fn evicted_reads_release_the_seam_and_never_repopulate_residency() {
        let core = Arc::new(GraphCore::new());
        core.add_node("hot".to_owned(), vec![1, 2]);
        core.add_node("cold".to_owned(), vec![0, 255, 7]);
        let store = Arc::new(LockCheckingStore {
            core: Arc::downgrade(&core),
            calls: Mutex::new(Vec::new()),
        });
        core.set_read_through(store.clone());
        assert_eq!(core.get_node_properties("hot"), Some(vec![1, 2]));
        assert!(store.calls.lock().unwrap().is_empty());

        assert_eq!(core.evict_resident_nodes(&["cold".to_owned()]), 1);
        let resident_count = core.image().node_properties.len();
        assert_eq!(resident_count, 1);
        for _ in 0..3 {
            assert_eq!(core.get_node_properties("cold"), Some(vec![0, 255, 7]));
            assert_eq!(core.image().node_properties.len(), resident_count);
            assert!(!core.image().node_properties.contains_key("cold"));
        }

        // An incomplete identity set cannot suppress a durable read for a node
        // not yet added to the Bloom filter during paged recovery.
        assert_eq!(
            core.get_node_properties("not-yet-loaded"),
            Some(vec![9, 0, 128])
        );
        assert_eq!(core.image().node_properties.len(), resident_count);
        assert_eq!(core.get_node_properties("absent"), None);
        // Recovery now accounts for the remaining durable identity before
        // declaring the Bloom set complete; the projection stays evicted.
        core.add_node("not-yet-loaded".to_owned(), vec![9, 0, 128]);
        assert_eq!(core.evict_resident_nodes(&["not-yet-loaded".to_owned()]), 1);
        assert_eq!(core.image().node_properties.len(), resident_count);
        core.mark_bloom_complete();
        assert_eq!(core.get_node_properties("cold"), Some(vec![0, 255, 7]));
        assert_eq!(core.get_node_properties("absent"), None);
        assert_eq!(core.image().node_properties.len(), resident_count);
        assert_eq!(
            *store.calls.lock().unwrap(),
            ["cold", "cold", "cold", "not-yet-loaded", "absent", "cold"]
        );
    }
}

// spec: MEDULLA-FEDERATED-QUERY-R706.13
#[test]
fn a_graph_knows_whether_it_stored_a_policy_however_the_row_arrived() {
    let policy = rmp_serde::to_vec_named(&serde_json::json!({"type": "QueryPolicy"})).unwrap();
    let other = rmp_serde::to_vec_named(&serde_json::json!({"type": "Person"})).unwrap();
    let written = GraphCore::new();
    written.add_node("person".to_owned(), other.clone());
    assert!(!written.names_policy());
    written.add_node("policy".to_owned(), policy.clone());
    assert!(written.names_policy());

    let loaded = GraphCore::new();
    loaded.add_node_no_ledger("policy".to_owned(), policy);
    assert!(loaded.names_policy());

    let restored = GraphCore::new();
    restored.replace_snapshot(written.snapshot()).unwrap();
    assert!(restored.names_policy());
}
