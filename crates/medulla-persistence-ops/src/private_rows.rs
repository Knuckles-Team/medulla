//! The rows a start without sign-in left private to the local person (MEDULLA-IDENTITY-R003.7).

use std::collections::BTreeMap;
use std::path::Path;

use medulla_graph_row_rules::rls::row_visibility;
use medulla_persistence::redb_backend::RedbBackend;
use medulla_types::tenant_identity::tenant_scope_of;

/// How many rows one read takes.
const PAGE_ROWS: usize = 4_096;

/// The number of rows of each graph below `data_dir` that no signed-in person reads: the row is
/// not shared, it names `person` or nobody as its owner, and it was written for `tenant`. A row
/// of a graph of the engine that names no tenant is the engine's own.
///
/// The caller holds the lock of the directory. The open finishes what an unclean stop left, as
/// every start does; no row changes. A directory without a graph store has no rows and stays as
/// it is.
pub fn count(data_dir: &Path, person: &str, tenant: &str) -> Result<BTreeMap<String, u64>, String> {
    let entries = std::fs::read_dir(data_dir).map_err(|error| error.to_string())?;
    let holds_graphs = entries.flatten().any(|entry| {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        name.starts_with("graph-") && name.ends_with(".redb")
    });
    if !holds_graphs {
        return Ok(BTreeMap::new());
    }
    let backend = RedbBackend::open(data_dir.to_string_lossy().into_owned(), 64)?;
    let counted = count_stored(&backend, person, &tenant_scope_of(tenant));
    backend.close()?;
    counted
}

fn count_stored(
    backend: &RedbBackend,
    person: &str,
    tenant: &str,
) -> Result<BTreeMap<String, u64>, String> {
    let mut counted = BTreeMap::new();
    for (key, name) in backend.stored_graphs()? {
        let of_engine = name.starts_with("__");
        let (mut nodes, mut edges, mut rows) = (None, None, 0);
        while let Some(page) = backend.export_graph_raw_page(&key, nodes, edges, PAGE_ROWS)? {
            rows += page
                .nodes
                .iter()
                .filter(|(_, row)| is_private(row, person, tenant, of_engine))
                .count() as u64;
            if page.nodes_exhausted {
                break;
            }
            (nodes, edges) = (page.node_after, page.edge_after);
        }
        if rows > 0 {
            counted.insert(name, rows);
        }
    }
    Ok(counted)
}

fn is_private(row: &[u8], person: &str, tenant: &str, of_engine: bool) -> bool {
    let sight = row_visibility(row);
    let shared = (sight.tagged && sight.public) || !sight.grants.is_empty();
    if shared || sight.owner.is_some_and(|owner| owner != person) {
        return false;
    }
    let fields: BTreeMap<String, serde_json::Value> =
        rmp_serde::from_slice(row).unwrap_or_default();
    match fields.get("tenant").and_then(serde_json::Value::as_str) {
        Some(named) => named == tenant,
        None => !of_engine,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: MEDULLA-IDENTITY-R003.7
    #[test]
    fn a_row_is_counted_when_no_signed_in_person_reads_it() {
        let local = tenant_scope_of("local");
        let private = |row: serde_json::Value, of_engine| {
            let row = rmp_serde::to_vec_named(&row).unwrap();
            is_private(&row, "anonymous", &local, of_engine)
        };
        for of_engine in [false, true] {
            assert!(private(serde_json::json!({"tenant": local}), of_engine));
            assert!(private(
                serde_json::json!({"tenant": local, "_owner_id": "anonymous", "_shared_scope": "private"}),
                of_engine
            ));
            for read_by_others in [
                serde_json::json!({"tenant": local, "_owner_id": "usr:ann"}),
                serde_json::json!({"tenant": local, "_shared_scope": "org"}),
                serde_json::json!({"tenant": local, "_grants": ["usr:ann"]}),
                serde_json::json!({"tenant": tenant_scope_of("sandbox:t1")}),
            ] {
                assert!(
                    !private(read_by_others.clone(), of_engine),
                    "{read_by_others}"
                );
            }
        }
        assert!(private(serde_json::json!({"note": 1}), false));
        assert!(!private(serde_json::json!({"note": 1}), true));
    }

    // spec: MEDULLA-IDENTITY-R003.7
    #[test]
    fn a_directory_without_a_graph_store_stays_as_it_is() {
        let directory = medulla_direct_state::direct_state::private_local_tempdir();
        std::fs::write(directory.path().join("graph-data.bin"), b"kept").unwrap();
        assert!(count(directory.path(), "anonymous", "local")
            .unwrap()
            .is_empty());
        assert_eq!(std::fs::read_dir(directory.path()).unwrap().count(), 1);
    }
}
