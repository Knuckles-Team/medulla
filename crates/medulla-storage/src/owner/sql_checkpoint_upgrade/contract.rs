//! Exact predecessor admission for the offline SQL owner-layout upgrade.

use super::super::contract::expected_table_contracts;
use super::super::layout::{layout_digest_over, OwnerLayout};
use super::super::lineage::{
    SQL_BEFORE_DURABLE_ANN, SQL_BEFORE_MATVIEWS, SQL_BEFORE_NAMED_SEQUENCES,
    SQL_BEFORE_SOURCE_CHECKPOINTS, SQL_BEFORE_TRIGGER_REACTIONS,
};
use crate::physical::manifest::{OwnerManifest, TableContract, TableOwnership};
use medulla_storage_recovery::physical::incarnation::STORAGE_KERNEL_SCHEMA_VERSION;

/// Frozen digests of the four real SQL predecessor layouts. They were recorded
/// before source checkpoints, before durable ANN/edge registrations, before
/// named sequences and before the trigger reaction ledger.
pub const PRE_SOURCE_CHECKPOINTS: [u8; 32] = [
    0xb6, 0xb3, 0xee, 0x31, 0xc3, 0x24, 0x7b, 0xc8, 0x36, 0xd5, 0xfa, 0x39, 0x99, 0x45, 0x61, 0xcf,
    0x7e, 0xb1, 0xa5, 0x10, 0xeb, 0xeb, 0xe1, 0xa1, 0x45, 0xbe, 0x72, 0x3c, 0x6d, 0x2f, 0xc0, 0x16,
];
/// The layout before the durable ANN and edge-index registrations.
pub const PRE_DURABLE_ANN: [u8; 32] = [
    0x2d, 0x56, 0x2f, 0xab, 0xc7, 0x5b, 0x19, 0xe9, 0xc3, 0x63, 0x09, 0xb1, 0xbd, 0xa7, 0xfc, 0xc9,
    0xa0, 0x50, 0xc6, 0x8a, 0xcb, 0xec, 0x87, 0x6f, 0xc0, 0x69, 0xd3, 0xb5, 0x06, 0xd9, 0x3e, 0x1e,
];

pub(super) const PRE_NAMED_SEQUENCES: [u8; 32] = [
    0x74, 0x35, 0xc6, 0x9e, 0x2d, 0xe7, 0x05, 0x2a, 0x35, 0x1a, 0x89, 0xf1, 0x7c, 0xcb, 0x4a, 0x98,
    0x8f, 0x92, 0x18, 0x9f, 0x09, 0xd5, 0x23, 0xee, 0x7f, 0x8e, 0x08, 0x86, 0x07, 0x92, 0x43, 0x98,
];

/// The layout before the trigger reaction ledger: named sequences present,
/// `__sql_trigger_reactions__` absent (MEDULLA-ENGINE-PARITY-R012.2).
pub const PRE_TRIGGER_REACTIONS: [u8; 32] = [
    0x3e, 0xcf, 0xfb, 0x1d, 0x99, 0xb5, 0x9b, 0x64, 0x90, 0x83, 0x0c, 0x66, 0xe7, 0xd0, 0x1d, 0x9a,
    0xe4, 0xdf, 0x7c, 0x9e, 0x6a, 0xbf, 0xec, 0x82, 0xf2, 0xca, 0x98, 0x91, 0x7f, 0x13, 0xf7, 0xa0,
];

/// The layout before the materialized-view catalog (trigger reactions present,
/// `__sql_matviews__` absent), measured from its frozen census by the lineage test.
pub const PRE_MATVIEWS: [u8; 32] = [
    0x21, 0xdc, 0x68, 0x28, 0xe2, 0x91, 0x52, 0xb7, 0x88, 0xd8, 0xdd, 0xd4, 0x4d, 0x80, 0xcc, 0x4d,
    0xc1, 0x96, 0x4f, 0x1c, 0x81, 0x02, 0x94, 0xb4, 0x64, 0x17, 0xdc, 0xf6, 0xbe, 0xe5, 0xc3, 0x1c,
];

/// The exact table contracts of the pinned SQL predecessor `manifest` names; any other
/// predecessor is refused.
pub fn contracts_for(manifest: &OwnerManifest) -> Result<Vec<TableContract>, String> {
    let current = expected_table_contracts(OwnerLayout::Sql);
    for (predecessor, pinned) in [
        (SQL_BEFORE_SOURCE_CHECKPOINTS, PRE_SOURCE_CHECKPOINTS),
        (SQL_BEFORE_DURABLE_ANN, PRE_DURABLE_ANN),
        (SQL_BEFORE_NAMED_SEQUENCES, PRE_NAMED_SEQUENCES),
        (SQL_BEFORE_TRIGGER_REACTIONS, PRE_TRIGGER_REACTIONS),
        (SQL_BEFORE_MATVIEWS, PRE_MATVIEWS),
    ] {
        let contracts: Vec<_> = current
            .iter()
            .filter(|contract| {
                contract.ownership == TableOwnership::Ledger
                    || predecessor
                        .owner_tables
                        .contains(&contract.table_id.as_str())
            })
            .cloned()
            .collect();
        if manifest.layout_digest == pinned
            && layout_digest_over(OwnerLayout::Sql, &contracts) == pinned
            && manifest.tables == contracts
        {
            return Ok(contracts);
        }
    }
    Err("owner manifest is not a supported SQL layout predecessor".to_string())
}

pub(super) fn validate_predecessor(manifest: &OwnerManifest) -> Result<(), String> {
    manifest.physical_identity.validate()?;
    if manifest.schema_version != STORAGE_KERNEL_SCHEMA_VERSION
        || manifest.layout != OwnerLayout::Sql
        || manifest.layout_digest == OwnerLayout::Sql.digest()
    {
        return Err("owner manifest is not an exact SQL layout predecessor".to_string());
    }
    contracts_for(manifest)?;
    Ok(())
}

pub(super) fn successor(manifest: &OwnerManifest) -> Result<OwnerManifest, String> {
    let mut successor = OwnerManifest::new(manifest.physical_identity.clone(), OwnerLayout::Sql)?;
    successor.authority_epoch = manifest
        .authority_epoch
        .checked_add(1)
        .ok_or_else(|| "SQL layout upgrade authority epoch exhausted".to_string())?;
    successor.validate()?;
    Ok(successor)
}
