//! The closed owner-table registry, its typed domains, and the authenticated
//! grants that bind one logical serving scope to one physical owner file.

pub mod agent_library_upgrade;
pub mod blob_shared;
pub mod contract;
pub mod domain;
pub mod grant;
pub mod graph_rows;
pub mod graph_shard;
pub mod graph_source_bindings;
pub mod handle;
pub mod identity;
pub mod jobs_upgrade;
pub mod layout;
pub mod lineage;
pub mod manifest_io;
pub mod offline_upgrade;
pub mod persisted_layout;
pub mod registry;
pub mod retrieval_state;
pub mod row_key;
pub mod scheduler_config;
pub mod sql_checkpoint_upgrade;
pub mod table_api;

pub(crate) use manifest_io::{
    read_current_manifest, validate_cached_manifest_read, validate_cached_manifest_write,
    validate_manifest_read, validate_manifest_write, write_new_manifest,
};
pub(crate) use registry::{
    copy_declared_owner_tables, hash_declared_owner_tables, open_declared_owner_tables,
    prove_declared_owner_rows, validate_declared_owner_tables, validate_declared_tables_write,
};
