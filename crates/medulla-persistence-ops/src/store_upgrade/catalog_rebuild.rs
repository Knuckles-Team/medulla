//! `store-upgrade catalog-rebuild`: write an unusable `catalog.redb` again from the graph
//! shard files (MEDULLA-DURABLE-KERNEL-R007.2). The shard files are only read.

use std::path::Path;

use medulla_persistence_shardops::catalog_rebuild::{
    is_usable, plan, replace_catalog, RebuildPlan, CATALOG_FILE,
};
use medulla_storage::OwnerLayout;

use super::existing_directory;
use super::report::{Report, StoreReport, StoreStatus};

/// What `catalog-rebuild` was asked to do.
#[derive(Debug, Clone, Default)]
pub struct CatalogRebuildOptions {
    /// The shard whose copy is used, per graph that lies on more than one shard.
    pub graph_on: Vec<(String, u32)>,
    /// Write the catalog. Without it the command only shows its plan.
    pub confirm: bool,
}

/// Show, or with a confirmation write, the catalog that the shard files prove.
pub fn catalog_rebuild(data_dir: &Path, options: &CatalogRebuildOptions) -> Report {
    match rebuild(data_dir, options) {
        Ok(store) => Report::finished("catalog-rebuild", data_dir, vec![store], 0),
        Err(error) => Report::refused("catalog-rebuild", data_dir, error),
    }
}

fn rebuild(data_dir: &Path, options: &CatalogRebuildOptions) -> Result<StoreReport, String> {
    let data_dir = existing_directory(data_dir)?;
    super::format_gate::refuse_other_formats(&data_dir)?;
    let store = |status, detail| {
        StoreReport::new(
            CATALOG_FILE,
            Some(OwnerLayout::TenantCatalog),
            status,
            detail,
        )
    };
    if !options.confirm {
        if medulla_core_lifecycle::persist_lock::is_held(&data_dir)? {
            return Err("an engine is running on this data directory; stop it first".to_string());
        }
        let plan = plan(&data_dir, &options.graph_on)?;
        return Ok(store(
            StoreStatus::RebuildPlanned,
            format!(
                "nothing was written; with --confirm the new catalog holds {}. A catalog that \
                 the engine can use is kept",
                placements(&plan)
            ),
        ));
    }
    // The same single-writer lock the engine holds for its whole lifetime.
    let _lease = medulla_core_lifecycle::persist_lock::acquire(&data_dir.to_string_lossy())?;
    let plan = plan(&data_dir, &options.graph_on)?;
    if is_usable(&data_dir, &plan)? {
        return Ok(store(
            StoreStatus::Current,
            "the engine can use this catalog; nothing was written".to_string(),
        ));
    }
    let aside = replace_catalog(&data_dir, &plan)?;
    let old = aside.map_or_else(
        || "there was no old file".to_string(),
        |path| format!("the old file is now {}", path.display()),
    );
    Ok(store(
        StoreStatus::Rebuilt,
        format!(
            "holds {}; every graph lies where the catalog points; {old}",
            placements(&plan)
        ),
    ))
}

fn placements(plan: &RebuildPlan) -> String {
    let named: Vec<String> = plan
        .placements
        .iter()
        .map(|(graph, shard)| format!("{graph} on shard {shard}"))
        .collect();
    match named.len() {
        0 => "no placement".to_string(),
        count => format!("{count} placement(s): {}", named.join(", ")),
    }
}
