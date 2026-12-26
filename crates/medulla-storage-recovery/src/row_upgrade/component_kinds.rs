//! MEDULLA-DECISION-ENGINE-R127.2.1: the offline upgrade fills the index of the component heads by
//! kind from the heads and revisions a file already holds.
//!
//! The step runs in the commit that replaces the manifest, so no reader ever meets a library
//! whose index names fewer components than its heads.

use redb::{ReadableTable, TableDefinition, WriteTransaction};

type Heads = TableDefinition<'static, (&'static str, &'static str), u64>;
type Revisions = TableDefinition<'static, (&'static str, &'static str, u64), &'static [u8]>;
type Kinds = TableDefinition<'static, (&'static str, &'static str, &'static str), u64>;

/// The one field of a stored component this step reads.
#[derive(serde::Deserialize)]
struct KindOf {
    kind: String,
}

fn unreadable(tenant: &str, component: &str) -> String {
    format!("AGENT_COMPONENT_ROW_UNREADABLE: {tenant}/{component}")
}

/// Write one index row for every head of `heads`.
pub fn fill(
    write: &WriteTransaction,
    heads: Heads,
    revisions: Revisions,
    kinds: Kinds,
) -> Result<(), String> {
    let heads = write.open_table(heads).map_err(|error| error.to_string())?;
    let revisions = write
        .open_table(revisions)
        .map_err(|error| error.to_string())?;
    let mut kinds = write.open_table(kinds).map_err(|error| error.to_string())?;
    for row in heads.iter().map_err(|error| error.to_string())? {
        let (key, head) = row.map_err(|error| error.to_string())?;
        let ((tenant, component), head) = (key.value(), head.value());
        let stored = revisions
            .get((tenant, component, head))
            .map_err(|error| error.to_string())?
            .ok_or_else(|| unreadable(tenant, component))?;
        let entry: KindOf =
            rmp_serde::from_slice(stored.value()).map_err(|_| unreadable(tenant, component))?;
        kinds
            .insert((tenant, entry.kind.as_str(), component), head)
            .map_err(|error| error.to_string())?;
    }
    Ok(())
}
