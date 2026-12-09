//! The shared base read projection (MEDULLA-ENGINE-PARITY-R008.2).
//!
//! Every served read needs a projection holding exactly the tables and rows the caller may
//! see at the committed state it reads. Building one copies every selectable table, so it is
//! built once per [`ProjectionKey`] and shared by every read at that key: the key holds
//! everything that decides what the projection contains, so a shared projection shows each
//! reader exactly what a private one would. A commit moves the key, the next read builds a
//! new projection, and that one replaces the older projections of the same caller.
//!
//! The key is: the persistence directory and the caller's visibility (tenant, actor,
//! ownership, admin and scope claims, identity actor), the tenant store's
//! [`TableStore::projection_version`] (catalog fingerprint and SQL source epoch), the same
//! version of the source ACL catalog (a grant moves it) and the
//! identity store's published generation. The caller's per-request parts (a narrowed table,
//! a `NEAREST` probe, read-only relations) are never keyed: they are layered over a copy of
//! the shared base by `overlay_projection`.
//! At most `sql.projection_cache_entries` projections stay resident, least recently used
//! evicted first.

use medulla_kernel::lock_recovery::LockRecovery;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use medulla_server_api_knob_config::carrier::CarrierAuthority;
use medulla_table_store::tables::TableStore;

use super::ProjectionFile;

#[derive(Clone, PartialEq, Eq, Hash)]
struct ProjectionKey {
    persist_dir: PathBuf,
    visibility: String,
    version: (u64, u64),
    /// The version of the source ACL catalog: a grant or a revoke changes what a caller may
    /// see without touching the tenant store's own version.
    acl_version: (u64, u64),
    identity_generation: u64,
}

impl ProjectionKey {
    /// The key without the committed state: two keys with the same family are the same
    /// caller at different states, and the newer replaces the older.
    fn same_family(&self, other: &Self) -> bool {
        self.persist_dir == other.persist_dir && self.visibility == other.visibility
    }
}

/// What the shared base projections of one engine have cost so far.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ProjectionCacheStats {
    /// Reads that took a resident base projection.
    pub reuses: u64,
    /// Base projections built (a first read, or the first after a commit, an identity write
    /// or an eviction).
    pub builds: u64,
    /// Reads that could not layer their narrowed table over a copy of the base and built a
    /// projection of their own (see `project_read_store`). Zero unless a relation depends on
    /// the narrowed table: a foreign key from another table, or a property graph over it.
    pub fallback_builds: u64,
}

#[derive(Default)]
struct Cache {
    /// Least recently used first.
    entries: Vec<(ProjectionKey, Arc<ProjectionFile>)>,
    stats: HashMap<PathBuf, ProjectionCacheStats>,
}

fn cache() -> MutexGuard<'static, Cache> {
    static CACHE: std::sync::LazyLock<Mutex<Cache>> = std::sync::LazyLock::new(Mutex::default);
    // The cache is rebuildable state and entries are replaced whole, so a poisoned lock is
    // recovered and the recovery is reported.
    CACHE.lock_recovering("sql projection cache")
}

fn capacity() -> usize {
    usize::try_from(
        medulla_server_api_knob_config::knob_config::knobs().sql_projection_cache_entries,
    )
    .unwrap_or(usize::MAX)
    .max(1)
}

#[cfg(feature = "security")]
fn identity_generation(persist_dir: &Path) -> u64 {
    medulla_server_api_knob_config::identity_view::published_generation(persist_dir)
}

#[cfg(not(feature = "security"))]
fn identity_generation(_persist_dir: &Path) -> u64 {
    0
}

/// The cost counters of the shared base projections of the engine at `persist_dir`.
pub fn projection_cache_stats(persist_dir: &Path) -> ProjectionCacheStats {
    cache().stats.get(persist_dir).copied().unwrap_or_default()
}

/// Count one read of the engine at `persist_dir` that built a projection of its own.
pub(super) fn note_fallback_build(persist_dir: &Path) {
    cache()
        .stats
        .entry(persist_dir.to_path_buf())
        .or_default()
        .fallback_builds += 1;
}

/// The base projection for `authority` at the present committed state: the resident one when
/// its key is unchanged, else the one `build` makes.
pub(super) fn shared_base(
    authority: &CarrierAuthority,
    persist_dir: &Path,
    tenant: &TableStore,
    build: impl FnOnce() -> Result<ProjectionFile, String>,
) -> Result<Arc<ProjectionFile>, String> {
    // The key is read BEFORE the build: a commit landing during the build then leaves the
    // entry under an older key than the state it holds, which only costs a rebuild, never
    // serves older rows under a newer key.
    let key = ProjectionKey {
        persist_dir: persist_dir.to_path_buf(),
        visibility: authority.visibility_key(),
        version: tenant.projection_version()?,
        acl_version: crate::sql_tables::tenant_acl_table_store(
            authority.tenant_scope(),
            persist_dir,
        )?
        .projection_version()?,
        identity_generation: identity_generation(persist_dir),
    };
    {
        let mut cache = cache();
        if let Some(at) = cache.entries.iter().position(|(held, _)| *held == key) {
            let entry = cache.entries.remove(at);
            let file = Arc::clone(&entry.1);
            cache.entries.push(entry);
            cache
                .stats
                .entry(key.persist_dir.clone())
                .or_default()
                .reuses += 1;
            return Ok(file);
        }
    }
    let file = Arc::new(build()?);
    let mut cache = cache();
    cache
        .stats
        .entry(key.persist_dir.clone())
        .or_default()
        .builds += 1;
    cache.entries.retain(|(held, _)| !held.same_family(&key));
    cache.entries.push((key, Arc::clone(&file)));
    let limit = capacity();
    while cache.entries.len() > limit {
        cache.entries.remove(0);
    }
    Ok(file)
}

#[cfg(test)]
mod tests {
    //! MEDULLA-ENGINE-PARITY-R008.2: one base projection per key; a commit, an identity
    //! write or a different caller moves the key.
    use super::super::*;
    use crate::sql_tables::test_persist_dir;
    use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;
    use std::sync::Arc;

    const TENANT: &str = "tenant-projection-cache";

    fn who(agent: &str) -> CarrierAuthority {
        CarrierAuthority::from_verified(&VerifiedRequestContext::verified_for_test_in_tenant(
            agent, TENANT,
        ))
        .unwrap()
    }

    fn graph() -> RequestGraph {
        RequestGraph {
            name: "projection-cache-test-graph".to_string(),
            core: Arc::new(medulla_graph_core::graph::GraphCore::new()),
        }
    }

    fn projection(dir: &Path, who: &CarrierAuthority, sql: &str) -> AuthorizedReadStore {
        authorized_read_store_for_query(who, dir, sql, None, &graph(), None).unwrap()
    }

    fn rows(dir: &Path, who: &CarrierAuthority, sql: &str) -> Vec<Vec<String>> {
        let projection = projection(dir, who, sql);
        let view = medulla_graph_core::graph::GraphView::default();
        medulla_sql::sql::exec_sql_typed_with_tables(&view, projection.store(), sql)
            .unwrap()
            .rows
            .iter()
            .map(|row| row.iter().map(|cell| format!("{cell}")).collect())
            .collect()
    }

    fn orders(dir: &Path, owner: &CarrierAuthority) {
        let columns = vec![
            medulla_tables::schema::Column::new(
                "id",
                medulla_tables::schema::ColumnType::Text,
                false,
                false,
            ),
            medulla_tables::schema::Column::new(
                "item",
                medulla_tables::schema::ColumnType::Text,
                false,
                false,
            ),
        ];
        assert!(create_owned_table(
            owner,
            dir,
            &medulla_tables::schema::TableSchema::new("orders", columns),
            false
        )
        .unwrap());
    }

    fn add_order(dir: &Path, owner: &CarrierAuthority, id: &str) {
        open_authorized_table(owner, dir, "orders", SqlPrivilege::Insert)
            .unwrap()
            .insert(
                &["id".to_string(), "item".to_string()],
                &[vec![
                    serde_json::Value::String(id.to_string()),
                    serde_json::Value::String("widget".to_string()),
                ]],
            )
            .unwrap();
    }

    #[test]
    fn two_reads_at_one_key_reuse_one_projection() {
        let dir = test_persist_dir();
        let alice = who("alice");
        orders(&dir, &alice);
        add_order(&dir, &alice, "1");
        let first = projection(&dir, &alice, "SELECT id FROM orders");
        let second = projection(&dir, &alice, "SELECT item FROM orders");
        assert!(Arc::ptr_eq(&first._file, &second._file));
        let stats = projection_cache_stats(&dir);
        assert_eq!((stats.reuses, stats.builds), (1, 1), "one build, one reuse");
    }

    #[test]
    fn a_commit_advances_the_key_and_the_next_read_sees_the_new_rows() {
        let dir = test_persist_dir();
        let alice = who("alice");
        orders(&dir, &alice);
        add_order(&dir, &alice, "1");
        let sql = "SELECT id FROM orders ORDER BY id";
        assert_eq!(rows(&dir, &alice, sql).len(), 1);
        add_order(&dir, &alice, "2");
        assert_eq!(rows(&dir, &alice, sql).len(), 2, "the commit is visible");
        assert_eq!(
            projection_cache_stats(&dir).builds,
            2,
            "the commit replaced the projection"
        );
        assert_eq!(rows(&dir, &alice, sql).len(), 2);
        let stats = projection_cache_stats(&dir);
        assert_eq!((stats.reuses, stats.builds), (1, 2));
    }

    #[cfg(feature = "security")]
    #[test]
    fn an_identity_write_invalidates_the_projection() {
        let dir = test_persist_dir();
        std::fs::create_dir_all(&dir).unwrap();
        let alice = who("alice");
        orders(&dir, &alice);
        let first = projection(&dir, &alice, "SELECT id FROM orders");
        medulla_server_api_knob_config::identity_view::publish(
            dir.to_str(),
            &medulla_identity_core_types_store::store::IdentityStore::default(),
        );
        let second = projection(&dir, &alice, "SELECT id FROM orders");
        assert!(!Arc::ptr_eq(&first._file, &second._file));
        let third = projection(&dir, &alice, "SELECT id FROM orders");
        assert!(Arc::ptr_eq(&second._file, &third._file));
    }

    #[test]
    fn callers_with_different_grants_never_share_a_projection() {
        let dir = test_persist_dir();
        let alice = who("alice");
        let bob = who("bob");
        orders(&dir, &alice);
        add_order(&dir, &alice, "1");
        let listing = "SELECT relname FROM pg_catalog.pg_class WHERE relname = 'orders'";
        let owner_view = rows(&dir, &alice, listing);
        let before = rows(&dir, &bob, listing);
        assert_eq!(owner_view.len(), 1, "the owner's pg_class lists orders");
        assert!(before.is_empty(), "no grant, no relation: {before:?}");
        let alice_file = projection(&dir, &alice, "SELECT 1");
        let bob_file = projection(&dir, &bob, "SELECT 1");
        assert!(!Arc::ptr_eq(&alice_file._file, &bob_file._file));
        grant(
            &dir,
            &alice,
            "orders",
            "bob",
            &[SqlPrivilege::Select],
            uuid::Uuid::new_v4(),
        )
        .unwrap();
        assert_eq!(
            rows(&dir, &bob, listing).len(),
            1,
            "the grant is visible at once"
        );
        assert_eq!(rows(&dir, &alice, listing).len(), 1);
    }
}
