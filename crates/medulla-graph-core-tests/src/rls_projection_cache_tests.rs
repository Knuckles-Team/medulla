//! White-box tests of `medulla_graph_core::rls_projection_cache`.

use medulla_graph_core::graph::GraphCore;
use medulla_graph_core::test_access::ProjectionCache;
use medulla_graph_row_rules::per_actor_cache::CAPACITY;

mod tests {
    use std::sync::Arc;

    use super::*;

    fn core() -> Arc<GraphCore> {
        Arc::new(GraphCore::new())
    }

    #[test]
    fn miss_on_cold_actor() {
        let cache = ProjectionCache::default();
        assert!(cache.get("alice", 0).is_none());
    }

    #[test]
    fn hit_after_put_at_same_version() {
        let cache = ProjectionCache::default();
        let c = core();
        cache.put("alice".to_string(), 3, cache.generation(), None, c.clone());
        let hit = cache.get("alice", 3);
        assert!(hit.is_some());
        assert!(Arc::ptr_eq(&hit.unwrap(), &c));
    }

    #[test]
    fn stale_version_is_a_miss() {
        let cache = ProjectionCache::default();
        cache.put("alice".to_string(), 3, cache.generation(), None, core());
        assert!(cache.get("alice", 4).is_none());
    }

    #[test]
    fn distinct_actors_do_not_share_or_evict_each_other() {
        let cache = ProjectionCache::default();
        let alice_core = core();
        let bob_core = core();
        cache.put(
            "alice".to_string(),
            1,
            cache.generation(),
            None,
            alice_core.clone(),
        );
        cache.put(
            "bob".to_string(),
            1,
            cache.generation(),
            None,
            bob_core.clone(),
        );
        assert!(Arc::ptr_eq(&cache.get("alice", 1).unwrap(), &alice_core));
        assert!(Arc::ptr_eq(&cache.get("bob", 1).unwrap(), &bob_core));
    }

    #[test]
    fn capacity_evicts_the_oldest_actor() {
        let cache = ProjectionCache::default();
        for i in 0..CAPACITY {
            cache.put(format!("actor-{i}"), 0, cache.generation(), None, core());
        }
        // `actor-0` is the oldest in recency order (inserted first, never touched
        // since). One more DISTINCT actor beyond capacity must evict it — checked
        // without any intervening `get` on `actor-0`, since a `get` would itself
        // touch (and thus protect) the entry this test is verifying gets evicted.
        cache.put(
            "actor-overflow".to_string(),
            0,
            cache.generation(),
            None,
            core(),
        );
        assert!(cache.get("actor-0", 0).is_none());
        assert!(cache.get("actor-overflow", 0).is_some());
        assert!(cache.get("actor-1", 0).is_some());
    }

    /// U-142/U-143/U-145 (BUG-130) — the regression this cache exists to satisfy:
    /// a whole-image transition (`GraphCore::replace_snapshot`/`clear`/`hibernate`)
    /// can leave `version()` numerically unchanged (a same-version reconciliation)
    /// or deliberately skip bumping it at all (`clear`/`hibernate`). Without an
    /// independent generation, a cached entry at that same `version` would still
    /// look "current" to `get` and would keep serving the PRE-replacement content —
    /// exactly the governed-vs-Cypher disagreement U-142 reproduced live. FAILS
    /// without the generation check in `put`/`invalidate_all` (the old code had no
    /// `invalidate_all` at all, so the stale entry would remain gettable forever);
    /// PASSES with it.
    #[test]
    fn invalidate_all_evicts_a_same_version_entry_that_a_plain_version_check_would_keep_serving() {
        let cache = ProjectionCache::default();
        let stale = core();
        cache.put(
            "alice".to_string(),
            7,
            cache.generation(),
            None,
            stale.clone(),
        );
        assert!(cache.get("alice", 7).is_some(), "sanity: cache is warm");

        // Simulates `GraphCore::replace_snapshot`/`clear` — the resident image
        // changed underneath the SAME `version` (or without bumping it at all).
        cache.invalidate_all();

        assert!(
            cache.get("alice", 7).is_none(),
            "a whole-image replacement/clear must evict every cached projection even \
             when the (version) key alone would still read as current — a plain \
             version-keyed cache with no generation would wrongly return `stale` here"
        );
    }

    /// U-145's specific race: an expensive projection build starts (captures the
    /// CURRENT generation), a whole-image replacement invalidates while that build
    /// is still in flight, and only THEN does the build finish and try to publish.
    /// Constructed deterministically per GOC-70 — no spawned tasks / no hoping two
    /// threads interleave a particular way; the generation is captured, the
    /// invalidation is executed synchronously, and only then is the (now-stale)
    /// build result handed to `put`, reproducing the exact ordering "build starts
    /// before invalidation, publishes after" without depending on scheduling.
    #[test]
    fn a_build_racing_invalidation_never_publishes_its_stale_result() {
        let cache = ProjectionCache::default();
        // Step 1: a build for `alice` starts and captures the generation token
        // BEFORE the (expensive, here-elided) rebuild work runs.
        let generation_at_build_start = cache.generation();

        // Step 2: a whole-image replacement lands WHILE that build is still
        // running (deterministically sequenced here, not raced).
        cache.invalidate_all();

        // Step 3: the build finishes and tries to publish using the generation it
        // captured in step 1 — now stale.
        let stale_result = core();
        cache.put(
            "alice".to_string(),
            0,
            generation_at_build_start,
            None,
            stale_result.clone(),
        );

        assert!(
            cache.get("alice", 0).is_none(),
            "a build that started before an invalidation must not publish its \
             now-stale result after the invalidation completed"
        );

        // A fresh build started AFTER the invalidation (current generation) still
        // publishes normally — invalidation does not wedge the cache shut.
        let fresh_result = core();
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
