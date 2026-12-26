//! Foreign-source freshness in the served result cache
//! (CONCEPT:MEDULLA-KG.coordination.dependency-scoped-cache-invalidation, EH-400).
//!
//! A foreign source changes outside this engine, where no graph write can announce it. The
//! owner-scoped registry salt (EH-373, [`ServedPlanLegs::salt_cache_key`]) keys a cached answer
//! to WHICH sources a caller may read, never to WHEN they last changed, so on its own a cached
//! foreign answer is stale by construction. This leg closes that:
//!   * a plan reading a NAMED foreign source is cacheable only while every source it names has a
//!     fresh watermark node in the queried graph (the connector's checkpoint, see
//!     `medulla_result_freshness::freshness`), and each `name\0watermark\0` joins the cache key, so a checkpoint
//!     advance retires the entry;
//!   * a plan reading an inline (unnamed) foreign spec, or a named source that is stale or has
//!     never reported a watermark, is never cached: a stale hit is a correctness bug.

use std::collections::BTreeSet;
#[cfg(feature = "federation")]
use std::collections::HashMap;

use super::*;

/// The watermark leg of one served plan's cache decision.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum ForeignWatermarks {
    /// The plan reads no foreign source.
    #[default]
    NotRead,
    /// Every named source is fresh; this salt carries their watermarks.
    Fresh(Vec<u8>),
    /// A source is inline, stale or unwatermarked: the answer must not be cached.
    Unfresh,
}

impl ForeignWatermarks {
    /// Decide for the foreign sources `ops` read, against the watermark nodes in `core`.
    pub fn for_ops(core: &GraphCore, ops: &[medulla_query_types::wire::Op]) -> Self {
        let mut sources = BTreeSet::new();
        if !ops.iter().all(|op| collect_foreign(op, &mut sources)) {
            return Self::Unfresh;
        }
        if sources.is_empty() {
            return Self::NotRead;
        }
        watermark_salt(core, &sources).map_or(Self::Unfresh, Self::Fresh)
    }

    /// Per-source freshness proof for FO-11. A missing, stale or inline source
    /// disables fragment caching. Re-evaluate at each served query so advances
    /// mint new keys and expiry is checked again at every fragment cache probe.
    #[cfg(feature = "federation")]
    pub fn fragment_sources(
        core: &GraphCore,
        ops: &[medulla_query_types::wire::Op],
        web_ttl_ms: &dyn Fn(&str) -> Option<u64>,
        declared_cache_s: &dyn Fn(&str) -> Option<u64>,
    ) -> Option<
        HashMap<String, medulla_federation_foreign_sources::federation_opt::cache::SourceWatermark>,
    > {
        let mut sources = BTreeSet::new();
        if !ops.iter().all(|op| collect_foreign(op, &mut sources)) || sources.is_empty() {
            return None;
        }
        let now_ms = medulla_kernel::kernel::dispatch_support::authoritative_now_ms();
        sources
            .into_iter()
            .map(|name| {
                // A web metasearch source has no connector checkpoint: its entries live for the
                // TTL, keyed by argument digest (MEDULLA-UNIFIED-DATA-PLANE-R038.7.3).
                if let Some(ttl) = web_ttl_ms(&name) {
                    return Some((
                        name,
                        medulla_federation_foreign_sources::federation_opt::cache::SourceWatermark {
                            watermark: "web".into(),
                            valid_through_ms: u64::MAX,
                            entry_ttl_ms: Some(ttl),
                        },
                    ));
                }
                // A copy is kept only for a source whose authority row declared it
                // (MEDULLA-CQ-CONN-R067.6); an undeclared source is virtual and stores nothing.
                let declared_ms = declared_cache_s(&name)?.saturating_mul(1000);
                let status = medulla_core::freshness::foreign_source_freshness(core, &name, now_ms);
                let watermark = status.watermark.filter(|_| !status.stale)?;
                // An unbounded EH-400 watermark is still fresh, but keep resident
                // fragments for at most a minute before requiring a new query proof.
                let remaining = status
                    .max_staleness_ms
                    .map(|bound| bound.saturating_sub(status.age_ms.unwrap_or(bound)))
                    .unwrap_or(60_000)
                    .min(declared_ms);
                Some((
                    name,
                    medulla_federation_foreign_sources::federation_opt::cache::SourceWatermark {
                        watermark,
                        valid_through_ms: now_ms.saturating_add(remaining),
                        entry_ttl_ms: None,
                    },
                ))
            })
            .collect()
    }

    /// Keep a served answer cacheable only when every named source it reads declared a cache
    /// (MEDULLA-CQ-CONN-R067.6) or is a web source with its own entry TTL. A fresh watermark
    /// alone does not make an undeclared source's answer a copy the engine may keep.
    #[cfg(feature = "federation")]
    pub fn only_declared(
        self,
        ops: &[medulla_query_types::wire::Op],
        web_ttl_ms: &dyn Fn(&str) -> Option<u64>,
        declared_cache_s: &dyn Fn(&str) -> Option<u64>,
    ) -> Self {
        let mut sources = BTreeSet::new();
        if !ops.iter().all(|op| collect_foreign(op, &mut sources)) {
            return Self::Unfresh;
        }
        let virtual_source = sources
            .iter()
            .any(|name| web_ttl_ms(name).is_none() && declared_cache_s(name).is_none());
        if virtual_source {
            Self::Unfresh
        } else {
            self
        }
    }

    /// Whether this leg allows caching at all.
    pub fn cacheable(&self) -> bool {
        !matches!(self, Self::Unfresh)
    }

    /// Append the watermarks to a result-cache key payload.
    pub fn salt(&self, payload: &mut Vec<u8>) {
        if let Self::Fresh(salt) = self {
            payload.extend_from_slice(salt);
        }
    }
}

/// Record the named foreign sources `op` reads; `false` when it reads an unnamed inline spec.
fn collect_foreign(op: &medulla_query_types::wire::Op, sources: &mut BTreeSet<String>) -> bool {
    match op {
        medulla_query_types::wire::Op::Foreign { name } => {
            sources.insert(name.clone());
            true
        }
        #[cfg(feature = "federation")]
        medulla_query_types::wire::Op::ForeignScan { source, .. } => match &**source {
            medulla_query_types::wire::ForeignSourceSpec::Named { name } => {
                sources.insert(name.clone());
                true
            }
            _ => false,
        },
        #[cfg(feature = "text")]
        medulla_query_types::wire::Op::FuseRrf { branches, .. } => branches
            .iter()
            .flatten()
            .all(|op| collect_foreign(op, sources)),
        _ => true,
    }
}

/// `name\0watermark\0` for every source when all are fresh; `None` when any is stale or has never
/// reported a watermark.
fn watermark_salt(core: &GraphCore, sources: &BTreeSet<String>) -> Option<Vec<u8>> {
    let now_ms = medulla_kernel::kernel::dispatch_support::authoritative_now_ms();
    let mut salt = Vec::new();
    for source in sources {
        let status = medulla_core::freshness::foreign_source_freshness(core, source, now_ms);
        let watermark = status.watermark.filter(|_| !status.stale)?;
        for part in [source.as_bytes(), watermark.as_bytes()] {
            salt.extend_from_slice(part);
            salt.push(0);
        }
    }
    Some(salt)
}

#[cfg(test)]
mod tests {
    use super::*;
    use medulla_result_freshness::freshness::foreign_watermark_node_id;
    use medulla_result_freshness::freshness::FOREIGN_SOURCE_KEY;
    use medulla_result_freshness::freshness::FOREIGN_WATERMARK_LABEL;
    use medulla_result_freshness::freshness::MAX_STALENESS_KEY;
    use medulla_result_freshness::freshness::WATERMARK_AT_KEY;
    use medulla_result_freshness::freshness::WATERMARK_KEY;

    fn foreign(name: &str) -> medulla_query_types::wire::Op {
        medulla_query_types::wire::Op::Foreign { name: name.into() }
    }

    fn watermark(core: &GraphCore, source: &str, mark: &str, at_ms: u64) {
        let props = serde_json::json!({
            "type": FOREIGN_WATERMARK_LABEL,
            FOREIGN_SOURCE_KEY: source,
            WATERMARK_KEY: mark,
            WATERMARK_AT_KEY: at_ms,
            MAX_STALENESS_KEY: 60,
        });
        core.add_node(
            foreign_watermark_node_id(source),
            rmp_serde::to_vec_named(&props).unwrap(),
        );
    }

    // spec: MEDULLA-FEDERATED-QUERY-R018
    #[test]
    fn a_foreign_plan_without_a_watermark_is_never_cached() {
        let core = GraphCore::new();
        let decided = ForeignWatermarks::for_ops(&core, &[foreign("crm")]);
        assert_eq!(decided, ForeignWatermarks::Unfresh);
        assert!(!decided.cacheable());
        #[cfg(feature = "federation")]
        assert!(
            ForeignWatermarks::fragment_sources(&core, &[foreign("crm")], &|_| None, &|_| Some(
                300
            ))
            .is_none()
        );
    }

    #[test]
    fn a_fresh_watermark_keys_the_entry_and_an_advance_changes_the_key() {
        let core = GraphCore::new();
        let now = medulla_kernel::kernel::dispatch_support::authoritative_now_ms();
        watermark(&core, "crm", "lsn-1", now);
        let first = ForeignWatermarks::for_ops(&core, &[foreign("crm")]);
        assert!(first.cacheable());
        #[cfg(feature = "federation")]
        assert_eq!(
            ForeignWatermarks::fragment_sources(&core, &[foreign("crm")], &|_| None, &|_| Some(
                300
            ))
            .unwrap()
            .get("crm")
            .unwrap()
            .watermark,
            "lsn-1"
        );
        watermark(&core, "crm", "lsn-2", now);
        let second = ForeignWatermarks::for_ops(&core, &[foreign("crm")]);
        let (mut a, mut b) = (Vec::new(), Vec::new());
        first.salt(&mut a);
        second.salt(&mut b);
        assert_ne!(a, b, "a new checkpoint must mint a new key");
    }

    // spec: MEDULLA-FEDERATED-QUERY-R018
    #[test]
    fn a_stale_watermark_refuses_caching() {
        let core = GraphCore::new();
        watermark(&core, "crm", "lsn-1", 1);
        assert!(!ForeignWatermarks::for_ops(&core, &[foreign("crm")]).cacheable());
        #[cfg(feature = "federation")]
        assert!(
            ForeignWatermarks::fragment_sources(&core, &[foreign("crm")], &|_| None, &|_| Some(
                300
            ))
            .is_none()
        );
    }

    // spec: MEDULLA-CQ-CONN-R067.6
    #[cfg(feature = "federation")]
    #[test]
    fn a_source_with_no_declared_cache_keeps_no_fragment() {
        let core = GraphCore::new();
        let now = medulla_kernel::kernel::dispatch_support::authoritative_now_ms();
        watermark(&core, "crm", "lsn-1", now);
        // Fresh watermark, but no accelerated authority row: virtual, nothing cached.
        assert!(
            ForeignWatermarks::fragment_sources(&core, &[foreign("crm")], &|_| None, &|_| None)
                .is_none()
        );
        // Declared with a 5 second bound: the cache is bounded by the declaration.
        let sources =
            ForeignWatermarks::fragment_sources(&core, &[foreign("crm")], &|_| None, &|_| Some(5))
                .unwrap();
        let valid = sources.get("crm").unwrap().valid_through_ms;
        assert!(valid <= now.saturating_add(5_000) + 1_000);
    }

    #[test]
    fn a_graph_only_plan_is_not_affected() {
        let core = GraphCore::new();
        let ops = [medulla_query_types::wire::Op::Scan { label: "A".into() }];
        assert_eq!(
            ForeignWatermarks::for_ops(&core, &ops),
            ForeignWatermarks::NotRead
        );
    }
}
