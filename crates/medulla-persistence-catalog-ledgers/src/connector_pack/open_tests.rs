//! Production owner-open acceptance for the ConnectorPack catalog.

use medulla_method_contract::contract::ResourceId;
use medulla_persistence_records::agent_library::{AgentLibraryStore, AGENT_LIBRARY_FILE};
use redb::ReadableTableMetadata;

use super::ConnectorPackCatalogExt;

// spec: MEDULLA-DECISION-ENGINE-R073.3
#[test]
fn fresh_open_initializes_all_pack_tables_and_reopens_empty() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(AGENT_LIBRARY_FILE);
    assert!(!path.exists());
    for _ in 0..2 {
        let store = AgentLibraryStore::open(dir.path().to_str().unwrap()).unwrap();
        let read = store.read().unwrap();
        assert_eq!(
            medulla_storage::owner_table_names(medulla_storage::OwnerLayout::AgentLibrary).len(),
            27
        );
        macro_rules! empty_table {
            ($table:ident) => {
                assert_eq!(
                    read.open_owner_table(medulla_storage::$table)
                        .unwrap()
                        .len()
                        .unwrap(),
                    0,
                    stringify!($table)
                );
            };
        }
        empty_table!(CONNECTOR_PACK_HEADS);
        empty_table!(CONNECTOR_PACK_MEMBERS);
        empty_table!(CONNECTOR_PACK_IMPORTS);
        empty_table!(CONNECTOR_PACK_BODY_HOLDERS);
        empty_table!(CONNECTOR_PACK_BINDINGS);
        empty_table!(CAPABILITY_REWARD);
        empty_table!(CONCEPT_IDS);
        empty_table!(CONCEPT_LINEAGE_EDGES);
        let status = store
            .connector_pack_status("tenant-a", &ResourceId::new("fresh-pack").unwrap())
            .unwrap();
        assert!(status.head.is_none());
        assert!(status.importer.is_none());
        assert_eq!(
            status.members,
            medulla_catalog_types::connector_pack::PackMemberCounts::default()
        );
        assert!(path.exists());
    }
}
