//! White-box tests of `medulla_graph_core::rls_view_cache`.

use medulla_graph_core::graph::GraphView;
use medulla_graph_core::test_access::FilteredViewCache;

mod tests {
    use std::sync::Arc;

    use super::*;

    fn view() -> Arc<GraphView> {
        Arc::new(GraphView::default())
    }

    #[test]
    fn miss_on_cold_actor() {
        let cache = FilteredViewCache::default();
        assert!(cache.get("alice", 0).is_none());
    }

    #[test]
    fn hit_after_put_at_same_version() {
        let cache = FilteredViewCache::default();
        let v = view();
        cache.put("alice".to_string(), 3, cache.generation(), None, v.clone());
        let hit = cache.get("alice", 3);
        assert!(hit.is_some());
        assert!(Arc::ptr_eq(&hit.unwrap(), &v));
    }

    /// Verifies MEDULLA-IDENTITY-R943: time alone retires a kept view.
    // spec: MEDULLA-IDENTITY-R943
    #[test]
    fn a_view_is_not_served_once_its_time_is_up() {
        let cache = FilteredViewCache::default();
        cache.put("alice".to_string(), 3, cache.generation(), Some(1), view());
        assert!(cache.get("alice", 3).is_none());
        let later = Some(u64::MAX);
        cache.put("alice".to_string(), 3, cache.generation(), later, view());
        assert!(cache.get("alice", 3).is_some());
    }

    #[test]
    fn stale_version_is_a_miss() {
        let cache = FilteredViewCache::default();
        cache.put("alice".to_string(), 3, cache.generation(), None, view());
        assert!(cache.get("alice", 4).is_none());
    }

    #[test]
    fn distinct_actors_do_not_share_or_evict_each_other() {
        let cache = FilteredViewCache::default();
        let alice_view = view();
        let bob_view = view();
        cache.put(
            "alice".to_string(),
            1,
            cache.generation(),
            None,
            alice_view.clone(),
        );
        cache.put(
            "bob".to_string(),
            1,
            cache.generation(),
            None,
            bob_view.clone(),
        );
        assert!(Arc::ptr_eq(&cache.get("alice", 1).unwrap(), &alice_view));
        assert!(Arc::ptr_eq(&cache.get("bob", 1).unwrap(), &bob_view));
    }

    #[test]
    fn invalidate_all_evicts_a_same_version_entry_that_a_plain_version_check_would_keep_serving() {
        let cache = FilteredViewCache::default();
        let stale = view();
        cache.put(
            "alice".to_string(),
            7,
            cache.generation(),
            None,
            stale.clone(),
        );
        assert!(cache.get("alice", 7).is_some(), "sanity: cache is warm");

        cache.invalidate_all();

        assert!(
            cache.get("alice", 7).is_none(),
            "a whole-image replacement/clear must evict every cached filtered view even \
             when the (version) key alone would still read as current"
        );
    }

    #[test]
    fn a_build_racing_invalidation_never_publishes_its_stale_result() {
        let cache = FilteredViewCache::default();
        let generation_at_build_start = cache.generation();

        cache.invalidate_all();

        let stale_result = view();
        cache.put(
            "alice".to_string(),
            0,
            generation_at_build_start,
            None,
            stale_result,
        );

        assert!(cache.get("alice", 0).is_none());

        let fresh_result = view();
        cache.put(
            "alice".to_string(),
            0,
            cache.generation(),
            None,
            fresh_result.clone(),
        );
        assert!(Arc::ptr_eq(&cache.get("alice", 0).unwrap(), &fresh_result));
    }
}
