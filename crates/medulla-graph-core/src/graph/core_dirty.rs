use super::*;

impl GraphCore {
    pub fn changes(&self) -> &ChangeNotifier {
        &self.changes
    }

    /// The node's property blob as of graph `version`, from the retained prior
    /// images (MEDULLA-DECISION-ENGINE-R121.2). `Ok(None)` is a node that did not
    /// exist at that version; a version the history no longer reaches, or one the
    /// graph has not reached, refuses.
    pub fn node_properties_at(
        &self,
        node_id: &str,
        version: u64,
    ) -> Result<Option<Arc<Vec<u8>>>, NodeHistoryError> {
        self.node_history
            .image_at(node_id, version, self.version(), || {
                self.node_properties
                    .get(node_id)
                    .map(|image| image.value().clone())
            })
    }

    /// The commit instant (epoch milliseconds) of the newest recorded version at or
    /// before `version` (MEDULLA-FEDERATED-QUERY-R078.7); `None` when no record reaches
    /// that far back.
    pub fn committed_at_ms(&self, version: u64) -> Option<i64> {
        self.version_commits.committed_at_ms(version)
    }

    /// Keep neither a mutation ledger nor a node history of the writes from now on. For the
    /// staging image of a bulk load only: its rows are committed as segments, which carry
    /// neither, and the image itself is dropped.
    pub fn keep_no_records(&self) {
        self.node_history.turn_off();
    }

    /// Record the image of `node_id` before a caller that edits `node_properties`
    /// in place replaces it, so the history keeps it.
    pub fn record_prior_image(&self, node_id: &str) {
        self.node_history.record_prior(
            node_id,
            self.node_properties
                .get(node_id)
                .map(|image| image.value().clone()),
        );
    }

    /// What was written to the nodes after `version`, as a change an index can take: a written
    /// node counts as updated in all its fields. `None` when that is not known, also for a node
    /// that memory does not hold, which is removed or evicted.
    pub(crate) fn node_changes_since(&self, version: u64) -> Option<crate::index::ChangeSet> {
        let mut change = crate::index::ChangeSet::new();
        for id in self.node_history.written_since(version)? {
            let row = self.node_properties.get(&id)?.value().as_ref().clone();
            let written = crate::index::NodeChange::with_properties(id, row);
            change.updated_nodes.push(written);
        }
        Some(change)
    }

    /// Attach a durable read-through (CONCEPT:MEDULLA-KG.storage.read-through-seam-exercised). Called once at startup
    /// so a node evicted from RAM is still
    /// served from redb on a RAM miss. A `GraphCore` with no read-through behaves
    /// exactly as before — a miss is a genuine absence.
    pub fn set_read_through(
        &self,
        rt: Arc<dyn medulla_graph_durable_tier::read_through::ReadThrough>,
    ) {
        *self.read_through.write() = Some(rt);
    }

    /// Mark this graph as changed since its last checkpoint (Phase C-C). Called by
    /// the dispatch after any successful write op and by the background decay sweep.
    pub fn mark_dirty(&self) {
        self.mark_dirty_inner(true);
    }

    /// Mark a committed write while retaining node-derived lazy indexes that a
    /// preceding incremental maintenance step proved unaffected (for example a
    /// pure edge batch). This is hidden infrastructure API: callers that do not
    /// carry a complete [`crate::index::ChangeSet`] must use [`mark_dirty`].
    #[doc(hidden)]
    pub fn mark_dirty_preserving_indexes(&self) {
        self.mark_dirty_inner(false);
    }

    /// Publish the commit that made the authoritative scope version `version`: the
    /// counter becomes exactly `version`, never above it, and a second publication of the
    /// same commit (or an earlier accounting of it) leaves it there. A write with no
    /// durable version (a purely in-memory graph) uses [`Self::mark_dirty`], which counts
    /// the next version instead. Returns whether the counter moved.
    pub fn mark_dirty_at(&self, version: u64) -> bool {
        self.advance_to(version, version, true)
    }

    /// Publish the commits that made the versions `first..=last` in one step. A reader sees none
    /// of the versions before `last`, whose writers named them with
    /// [`Self::record_passed_version`]; each has its own change notice.
    pub fn mark_dirty_through(&self, first: u64, last: u64) -> bool {
        self.advance_to(first, last, true)
    }

    /// The rows written so far under the held guard are those of `version`, and more rows of a
    /// later version follow before the graph is published at the last one.
    pub fn record_passed_version(&self, version: u64) {
        self.node_history.stamp(version);
        self.version_commits
            .record(version, super::version_commits::now_epoch_ms());
    }

    /// As [`Self::mark_dirty_at`] for a commit whose node-derived caches were maintained
    /// incrementally (see [`Self::mark_dirty_preserving_indexes`]).
    #[doc(hidden)]
    pub fn mark_dirty_at_preserving_indexes(&self, version: u64) -> bool {
        self.advance_to(version, version, false)
    }

    /// Raise the serving write version to `durable`, the mutation scope's
    /// authoritative version, when a durable commit in the scope advanced it
    /// without passing through this projection. The caches retire, and the version
    /// then equals the authority. Returns whether the version moved. A durable
    /// version below the serving one is left alone: a projection ahead of its
    /// authority is a divergence the caller reports, not one this call hides.
    ///
    /// The counter is raised with one compare-and-swap loop, so two callers accounting
    /// the same commit end at `durable` and never above it.
    pub fn account_durable_version(&self, durable: u64) -> bool {
        self.advance_to(durable, durable, true)
    }

    /// The one place the write version reaches an exact target. The loop never writes
    /// above `target`; the caller that wins the swap stamps the history and the commit
    /// clock for `target` once. A caller that finds the counter already at `target`
    /// retires the caches again: the data of that commit may be applied only now, and a
    /// cache built in between holds the version with the content of the one before.
    fn advance_to(&self, first: u64, target: u64, invalidate_node_indexes: bool) -> bool {
        use std::sync::atomic::Ordering;
        let mut seen = self.version.load(Ordering::Acquire);
        loop {
            if seen > target {
                return false;
            }
            if seen == target {
                self.retire_caches_at(target);
                return false;
            }
            match self.version.compare_exchange_weak(
                seen,
                target,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => {
                    self.dirty.store(true, Ordering::Relaxed);
                    self.after_version_bump(first, target, invalidate_node_indexes);
                    return true;
                }
                Err(current) => seen = current,
            }
        }
    }

    /// Account a write that committed no version of this graph: one whose record lies in another
    /// store, or a change of the rows in memory only. The counter stays, so it never passes the
    /// stored version (MEDULLA-DURABLE-KERNEL-R031.6). Every answer kept at this version goes,
    /// because its key no longer tells the content before the write from the content after it.
    pub fn note_unversioned_change(&self) {
        let version = self.version();
        self.retire_caches_at(version);
        #[cfg(feature = "result-cache")]
        {
            self.result_cache.invalidate_all();
            self.dep_clock.invalidate_all(version);
        }
        #[cfg(feature = "security")]
        {
            self.invalidate_projection_cache();
            self.invalidate_filtered_view_cache();
        }
        self.changes.emit(version);
    }

    /// Retire every cache without moving the counter (see [`Self::advance_to`]).
    fn retire_caches_at(&self, version: u64) {
        self.dirty.store(true, std::sync::atomic::Ordering::Relaxed);
        self.invalidate_indexes();
        self.node_history.note_published();
        self.invalidate_edge_key_index();
        #[cfg(feature = "result-cache")]
        self.dep_clock.note_version_bump(version);
        #[cfg(not(feature = "result-cache"))]
        let _ = version;
    }

    pub(super) fn mark_dirty_inner(&self, invalidate_node_indexes: bool) {
        self.dirty.store(true, std::sync::atomic::Ordering::Relaxed);
        // Bump the OCC write-version (CONCEPT:MEDULLA-KG.txn.occ-graph-core): every committed write —
        // single-op, coalesced batch, and (via the commit path) a multi-op txn —
        // flows through `mark_dirty`, so an in-flight staged transaction's validate
        // step observes any concurrent write that landed since it began. AcqRel so
        // the bump is visible to a commit that reads `version()` under the topo
        // write lock.
        let new_version = self
            .version
            .fetch_add(1, std::sync::atomic::Ordering::AcqRel)
            + 1;
        self.after_version_bump(new_version, new_version, invalidate_node_indexes);
    }

    /// The effects of the counter reaching `new_version`, shared by the counted bump and
    /// the exact one.
    /// The versions from `first_version` became visible with it, and each has its notice.
    fn after_version_bump(
        &self,
        first_version: u64,
        new_version: u64,
        invalidate_node_indexes: bool,
    ) {
        // The node images the writes since the last bump replaced become the history
        // of this version (MEDULLA-DECISION-ENGINE-R121.2).
        self.node_history.stamp(new_version);
        self.write_log.published(new_version);
        self.version_commits
            .record(new_version, super::version_commits::now_epoch_ms());
        // Retire the lazy secondary indexes made stale by this write — but only the ones a
        // preceding `maintain_indexes` did NOT already bring current (W1.6/P7,
        // CONCEPT:MEDULLA-KG.storage.incremental-index-stamp). A node add/remove that was incrementally
        // applied to the postings stamps its index at (at least) this version, so
        // `invalidate_node_indexes_if_stale` preserves it instead of dropping + rebuilding it;
        // a write that bypassed maintenance (a stale stamp) still drops it. This is what makes
        // the index-rebuild count under continuous ingest ~0 instead of one-per-write.
        if invalidate_node_indexes {
            self.invalidate_node_indexes_if_stale(new_version);
        }
        self.node_history.note_published();
        // Unconditional (unlike the node-derived caches above): a pure edge batch
        // is exactly the case `mark_dirty_preserving_indexes` exists for, and it
        // is exactly the case that changes this index.
        self.invalidate_edge_key_index();
        // CONCEPT:MEDULLA-KG.coordination.dependency-scoped-cache-invalidation (W1.6/P7) — record the
        // version bump on the dependency clock. It floors (coarsely invalidates every
        // dependency-scoped result-cache entry) ONLY when this version was not already accounted
        // for by a `maintain_indexes` footprint — i.e. only for a write that bypassed the
        // change-set path (a follower's replicated apply). A footprinted write does not floor.
        #[cfg(feature = "result-cache")]
        self.dep_clock.note_version_bump(new_version);
        // CONCEPT:MEDULLA-KG.compute.cdc-event-emit — fan out a change notification (post-write version) to any
        // live subscribers (the GraphQL subscription carrier). A single relaxed
        // atomic load when there are none, so this is off the write hot path.
        for version in first_version..=new_version {
            self.changes.emit(version);
        }
    }

    /// Drop each lazy node-derived cache whose STAMP is stale relative to `new_version`
    /// (W1.6/P7, CONCEPT:MEDULLA-KG.storage.incremental-index-stamp) — the stamp-aware replacement for the
    /// unconditional `invalidate_indexes` the node-write `mark_dirty` used to call. A cache whose
    /// `maintain_indexes` step already stamped it at `>= new_version` (an incrementally applied
    /// add/remove/CAS) is preserved; a cache left stale by a maintenance-bypassing write is
    /// dropped so the next read rebuilds it. The stamp check runs UNDER the cache's own write lock
    /// so it is atomic with the maintainer's stamp store (no torn stamp-vs-content read).
    pub(super) fn invalidate_node_indexes_if_stale(&self, new_version: u64) {
        Self::drop_if_stale(&self.label_index, &self.index_stamps.label, new_version);
        Self::drop_if_stale(&self.node_id_index, &self.index_stamps.node_id, new_version);
        Self::drop_if_stale(
            &self.property_index,
            &self.index_stamps.property,
            new_version,
        );
        Self::drop_if_stale(&self.path_index, &self.index_stamps.path, new_version);
        // perf/row-visibility-index: same stamp-aware preserve-or-drop treatment as
        // the four caches above — a write whose `invalidate_indexes_for_change` step
        // already incrementally re-filed the touched node(s) (stamp >= new_version)
        // is preserved; a write that bypassed maintenance is dropped.
        #[cfg(feature = "security")]
        Self::drop_if_stale(
            &self.visibility_index,
            &self.index_stamps.visibility,
            new_version,
        );
    }
}
