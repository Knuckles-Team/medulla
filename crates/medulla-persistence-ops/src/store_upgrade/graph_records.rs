//! What a store upgrade checks in the catalog of a graph shard.

use std::path::Path;

use medulla_storage_recovery::physical::read_only::open_read_only;
use medulla_storage_recovery::row_upgrade::problems::Problems;
use medulla_store::redb_store::store_read::decode_meta_record;
use medulla_store::redb_store::store_types::GRAPH_META;
use redb::{ReadTransaction, ReadableDatabase, ReadableTable};

/// Every graph record of a shard can be read; the error names the ones that can not.
pub(super) fn check_graph_records(read: &ReadTransaction) -> Result<(), String> {
    let catalog = read.open_table(GRAPH_META).map_err(|e| e.to_string())?;
    let mut problems = Problems::default();
    for row in catalog.iter().map_err(|e| e.to_string())? {
        let (key, value) = row.map_err(|e| e.to_string())?;
        let graph = key.value();
        if let Err(error) = decode_meta_record(graph, value.value()) {
            problems.add(format!(
                "the record of graph {graph} is unreadable: {error}"
            ));
        }
    }
    problems.into_result()
}

/// [`check_graph_records`] for the closed shard at `path`; nothing is written.
pub(super) fn check_stored(path: &Path) -> Result<(), String> {
    let store = open_read_only(path, None)?;
    let read = store.database().begin_read().map_err(|e| e.to_string())?;
    check_graph_records(&read)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use medulla_protocol_types_result_contract::support_04::GraphType;
    use medulla_store::redb_store::sanitize;
    use medulla_store::redb_store::shard::Shard;
    use medulla_store::redb_store::store_read::{
        write_graph_meta_with_incarnation, GraphMetaRecord,
    };

    use super::*;
    use crate::store_upgrade::{apply, migrate_on_open, ApplyOptions};

    /// The record of each graph below `names`, in their order.
    fn records(path: &Path, names: &[(&str, GraphType)]) -> Vec<GraphMetaRecord> {
        let shard = Shard::open(path).unwrap();
        let control = shard.control_read().unwrap();
        let catalog = control.open_owner_table(GRAPH_META).unwrap();
        let record = |(name, _): &(&str, GraphType)| {
            let key = sanitize(name);
            let row = catalog.get(key.as_str()).unwrap().expect("a stored graph");
            decode_meta_record(&key, row.value()).unwrap()
        };
        names.iter().map(record).collect()
    }

    // spec: MEDULLA-IDENTITY-R765.2
    #[test]
    fn a_start_and_an_apply_keep_the_type_and_the_owner_of_every_graph() {
        let directory = medulla_direct_state::direct_state::private_local_tempdir();
        let path = directory.path().join("graph-0.redb");
        let graphs = [
            ("tenant__acme__default", GraphType::Global),
            ("tenant__bravo____commons__", GraphType::Team),
            ("tenant__local", GraphType::Agent),
            ("plain-graph", GraphType::Global),
            ("__commons__", GraphType::Commons),
        ];
        let shard = Shard::open(&path).unwrap();
        for (name, graph_type) in graphs {
            let key = sanitize(name);
            write_graph_meta_with_incarnation(&shard, &key, name, graph_type, None, name).unwrap();
        }
        drop(shard);

        let data_dir = directory.path().to_string_lossy().into_owned();
        let held = medulla_core_lifecycle::persist_lock::acquire(&data_dir).unwrap();
        migrate_on_open(directory.path(), &held).unwrap();
        drop(held);
        let confirmed = ApplyOptions {
            confirm: true,
            ..ApplyOptions::default()
        };
        let report = apply(directory.path(), &confirmed);
        assert_eq!(report.outcome, "nothing_to_do", "{}", report.render());

        for ((name, graph_type), record) in graphs.iter().zip(records(&path, &graphs)) {
            assert_eq!(record.graph_type, *graph_type, "{name}");
            assert_eq!(record.owner, None, "{name}");
        }
    }
}
