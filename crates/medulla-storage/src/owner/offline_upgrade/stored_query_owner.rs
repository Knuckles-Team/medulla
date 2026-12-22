//! MEDULLA-FEDERATED-QUERY-R708.13 — the offline upgrade of stored-query rows without an owner.
//!
//! An earlier release wrote a stored query (`stored_query:<name>:<version>`) and its head
//! (`stored_query_head:<name>`) without the row tags the read rules decide by, so its author would
//! no longer find it. Both rows name their author, and a version names the author's tenant and the
//! share scope, so the tags follow from the store itself. The step adds them in the commit that
//! replaces the shard manifest.
//!
//! A row that does not state its author and tenant stays as it is: `System` still reads it. Kept
//! results get no tags, because a result is served only through a call.

use std::collections::BTreeMap;

use crate::owner::graph_shard::NODES;
use medulla_storage_recovery::physical::integrity::StoredRowCipher;
use medulla_types::tenant_identity::NODE_TENANT_PROPERTY;
use redb::{ReadableTable, WriteTransaction};
use serde_json::{Map, Value};

const VERSION_PREFIX: &str = "stored_query:";
const HEAD_PREFIX: &str = "stored_query_head:";
const OWNER: &str = "_owner_id";
const SCOPE: &str = "_shared_scope";

type NodeTable<'a> = redb::Table<'a, (&'static str, &'static str), &'static [u8]>;
type Row = Map<String, Value>;

/// What the versions of one stored query say about its head.
#[derive(Default)]
struct Published {
    tenant: Option<String>,
    shared: bool,
}

/// Tag every stored-query row of the shard that has no owner.
pub(crate) fn convert(
    write: &WriteTransaction,
    cipher: Option<&dyn StoredRowCipher>,
) -> Result<(), String> {
    let mut table = write.open_table(NODES).map_err(|error| error.to_string())?;
    for graph in graphs(&table)? {
        let mut published: BTreeMap<String, Published> = BTreeMap::new();
        let mut tagged = Vec::new();
        for (id, mut row) in rows_of(&table, &graph, VERSION_PREFIX, cipher)? {
            let Some((name, _)) = id[VERSION_PREFIX.len()..].rsplit_once(':') else {
                continue;
            };
            let shared = is_shared(&row);
            let entry = published.entry(name.to_string()).or_default();
            entry.shared |= shared;
            if let Some(tenant) = text(&row, "author_tenant") {
                entry.tenant = Some(tenant.clone());
                if tag(&mut row, &tenant, shared) {
                    tagged.push((id, row));
                }
            }
        }
        for (id, mut row) in rows_of(&table, &graph, HEAD_PREFIX, cipher)? {
            let Some(query) = published.get(&id[HEAD_PREFIX.len()..]) else {
                continue;
            };
            if let Some(tenant) = &query.tenant {
                if tag(&mut row, tenant, query.shared) {
                    tagged.push((id, row));
                }
            }
        }
        for (id, row) in tagged {
            let plain = rmp_serde::to_vec_named(&row).map_err(|error| error.to_string())?;
            let stored = cipher.map_or_else(|| plain.clone(), |cipher| cipher.seal(&plain));
            table
                .insert((graph.as_str(), id.as_str()), stored.as_slice())
                .map_err(|error| error.to_string())?;
        }
    }
    Ok(())
}

/// Every graph with a node row, found by one seek for each graph.
fn graphs(table: &NodeTable<'_>) -> Result<Vec<String>, String> {
    let mut graphs = Vec::new();
    let mut next = String::new();
    loop {
        let found = table
            .range((next.as_str(), "")..)
            .map_err(|error| error.to_string())?
            .next()
            .transpose()
            .map_err(|error| error.to_string())?
            .map(|(key, _)| key.value().0.to_string());
        let Some(graph) = found else {
            return Ok(graphs);
        };
        // The smallest name after `graph`.
        next = format!("{graph}\0");
        graphs.push(graph);
    }
}

/// The readable rows of `graph` whose id starts with `prefix`.
fn rows_of(
    table: &NodeTable<'_>,
    graph: &str,
    prefix: &str,
    cipher: Option<&dyn StoredRowCipher>,
) -> Result<Vec<(String, Row)>, String> {
    let mut rows = Vec::new();
    for entry in table
        .range((graph, prefix)..)
        .map_err(|error| error.to_string())?
    {
        let (key, value) = entry.map_err(|error| error.to_string())?;
        let (row_graph, id) = key.value();
        if row_graph != graph || !id.starts_with(prefix) {
            break;
        }
        let plain = match cipher {
            Some(cipher) => cipher.unseal(value.value()),
            None => Ok(value.value().to_vec()),
        };
        // A row that cannot be read stays as it is; a read of it names it.
        if let Some(row) = plain
            .ok()
            .and_then(|plain| rmp_serde::from_slice::<Row>(&plain).ok())
        {
            rows.push((id.to_string(), row));
        }
    }
    Ok(rows)
}

fn text(row: &Row, field: &str) -> Option<String> {
    let value = row.get(field)?.as_str()?;
    (!value.is_empty()).then(|| value.to_string())
}

fn is_shared(row: &Row) -> bool {
    row.get("query")
        .and_then(|query| query.get("share"))
        .and_then(Value::as_str)
        .is_some_and(|share| share != "private")
}

/// Add the row tags; `false` leaves a row that has an owner or names no author.
fn tag(row: &mut Row, tenant: &str, shared: bool) -> bool {
    let Some(author) = text(row, "author") else {
        return false;
    };
    if row.contains_key(OWNER) {
        return false;
    }
    let scope = if shared { "org" } else { "private" };
    row.insert(OWNER.to_string(), Value::from(author));
    row.insert(SCOPE.to_string(), Value::from(scope));
    row.insert(NODE_TENANT_PROPERTY.to_string(), Value::from(tenant));
    true
}
