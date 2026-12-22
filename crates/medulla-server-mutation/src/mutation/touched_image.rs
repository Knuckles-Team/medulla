//! The base image of a write whose rows are named before it runs
//! (MEDULLA-DURABLE-KERNEL-R064.4).
//!
//! A write is staged on a copy of its graph. For a write that names its rows the copy holds
//! those rows only, so its cost does not grow with the graph. Every doubt answers with a
//! [`WholeImage`] reason: the write then takes the whole image, and the reason is counted.

use std::sync::Arc;

use medulla_graph_core::graph::{GraphSnapshot, RowsImageRefusal};
use medulla_protocol_types::protocol::Method;
use medulla_server_api::api::persistence::PersistenceBackend;

use super::MutationCtx;

/// Why a write that names its rows is staged on the whole graph after all.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum WholeImage {
    /// The write also moves the memory counter of its tenant, a row it does not name.
    Counter,
    /// The integrity policy of the graph judges native writes, and it can read any row.
    Policy,
    /// The graph in memory is not known to be complete.
    Incomplete,
    /// The graph in memory is not at the stored version.
    Version,
    /// Rows were dropped from memory.
    Evicted,
    /// The stored vectors can not be read.
    Vectors,
    /// The write could trim the ledger.
    Ledger,
}

impl WholeImage {
    /// The metric label: never an id, a graph or a caller.
    fn reason(self) -> &'static str {
        match self {
            Self::Counter => "counter",
            Self::Policy => "policy",
            Self::Incomplete => "incomplete",
            Self::Version => "version",
            Self::Evicted => "evicted",
            Self::Vectors => "vectors",
            Self::Ledger => "ledger",
        }
    }
}

impl From<RowsImageRefusal> for WholeImage {
    fn from(refusal: RowsImageRefusal) -> Self {
        match refusal {
            RowsImageRefusal::Evicted => Self::Evicted,
            RowsImageRefusal::VectorsUnreadable => Self::Vectors,
            RowsImageRefusal::LedgerFull => Self::Ledger,
        }
    }
}

/// The one row `method` reads and writes, when the method names it.
///
/// A method belongs here only when every guard of its commit and the closure that applies it
/// read nothing but the rows it names: on the small image any other row looks absent, and a
/// check that takes an absent row for a harmless one would let the write through. A new guard or
/// closure of these methods that needs another row reads it from the live graph (`ctx.core`).
/// Other writes follow with MEDULLA-DURABLE-KERNEL-R926.
fn named_row(method: &Method) -> Option<&str> {
    match method {
        Method::CreateNodeIfAbsent { node_id, .. }
        | Method::CompareAndSetNodeFields { node_id, .. } => Some(node_id),
        _ => None,
    }
}

/// The named row of `method` as the base image to stage it on, with its version; `None` when
/// the write needs the whole image. The caller holds the graph's commit lock.
pub(super) async fn touched_base(
    ctx: &MutationCtx<'_>,
    method: &Method,
    persistence: &Arc<dyn PersistenceBackend>,
    fname: &str,
) -> Result<Option<(GraphSnapshot, u64)>, String> {
    let Some(row) = named_row(method) else {
        return Ok(None);
    };
    // A failed version read fails the write, as it does on the whole image.
    let stored = persistence.read_mutation_graph_version(fname).await?;
    match image_of(ctx, row, stored) {
        Ok(base) => Ok(Some(base)),
        Err(whole) => {
            medulla_kernel::metrics::process().whole_image_write(whole.reason());
            Ok(None)
        }
    }
}

fn image_of(
    ctx: &MutationCtx<'_>,
    row: &str,
    stored: Option<u64>,
) -> Result<(GraphSnapshot, u64), WholeImage> {
    if row.starts_with("memory:") {
        return Err(WholeImage::Counter);
    }
    #[cfg(feature = "shacl")]
    if medulla_server_api::icv_guard::native_write_gate_enabled() {
        return Err(WholeImage::Policy);
    }
    if !complete_in_memory(ctx) {
        return Err(WholeImage::Incomplete);
    }
    // One row, one ledger entry.
    let (image, version) = ctx.core.rows_image([row], 1)?;
    if stored != Some(version) {
        return Err(WholeImage::Version);
    }
    Ok((image, version))
}

fn complete_in_memory(ctx: &MutationCtx<'_>) -> bool {
    ctx.materialization_manifest
        .and_then(|manifest| manifest.read().ok().map(|manifest| manifest.valid()))
        .unwrap_or(false)
}

/// The whole graph as it is in memory, with its version, as the base image of a write; `None`
/// when only the stored rows are certain (MEDULLA-DURABLE-KERNEL-R064.5). The rows are shared
/// with the graph, not read from the store and decoded again. The caller holds the graph's
/// commit lock.
///
/// One row can differ from the store: the memory usage counter of a tenant, which a removal
/// changes in memory only and which an opening sets from the loaded memories. A write that names
/// it stores the number of the graph in memory.
pub(super) async fn resident_base(
    ctx: &MutationCtx<'_>,
    persistence: &Arc<dyn PersistenceBackend>,
    fname: &str,
) -> Result<Option<(GraphSnapshot, u64)>, String> {
    // A failed version read fails the write, as a failed read of the stored rows does.
    let Some(stored) = persistence.read_mutation_graph_version(fname).await? else {
        return Ok(None);
    };
    match whole_of(ctx, stored) {
        Ok(base) => {
            #[cfg(debug_assertions)]
            stored_rows_are_the_same(ctx.graph_name, persistence, fname, &base.0).await;
            Ok(Some(base))
        }
        Err(doubt) => {
            medulla_kernel::metrics::process().stored_image_write(doubt.reason());
            Ok(None)
        }
    }
}

fn whole_of(ctx: &MutationCtx<'_>, stored: u64) -> Result<(GraphSnapshot, u64), WholeImage> {
    if !complete_in_memory(ctx) {
        return Err(WholeImage::Incomplete);
    }
    if ctx.core.version() != stored {
        return Err(WholeImage::Version);
    }
    let (image, whole) = ctx.core.snapshot_to_install();
    if !whole {
        return Err(WholeImage::Evicted);
    }
    if image.semantic_store.is_unreadable() {
        return Err(WholeImage::Vectors);
    }
    // Nothing may have changed the graph while it was copied.
    if ctx.core.version() != stored {
        return Err(WholeImage::Version);
    }
    Ok((image, stored))
}

/// In a build with debug assertions every base taken from memory is compared with the stored
/// rows, so each test that writes also tests this path. Stops at the first row that differs.
#[cfg(debug_assertions)]
async fn stored_rows_are_the_same(
    graph: &str,
    persistence: &Arc<dyn PersistenceBackend>,
    fname: &str,
    memory: &GraphSnapshot,
) {
    // A store that cannot be read says nothing about the rows; the commit meets the same error.
    let Ok(Some((stored, _))) = persistence.read_authoritative_graph_snapshot(fname).await else {
        return;
    };
    if let Some(difference) = first_difference(&stored, memory) {
        panic!(
            "graph '{graph}' in memory is not the stored graph at the same version: {difference}"
        );
    }
}

/// The first row that differs between two images, by kind and id and without its content. Rows
/// that differ only in how the same value is encoded are equal. The ledger is not compared: the
/// stored one lags behind, and both bases use the one in memory.
#[cfg(debug_assertions)]
fn first_difference(stored: &GraphSnapshot, memory: &GraphSnapshot) -> Option<String> {
    use medulla_kernel::graph_delta::GraphRowDelta;
    let differs = |delta: &GraphRowDelta| {
        !delta.operations().is_empty() || delta.schema_sources_update().is_some()
    };
    match GraphRowDelta::between(stored, memory) {
        Ok(delta) if !differs(&delta) => return None,
        _ => {}
    }
    let delta = match GraphRowDelta::between(&canonical(stored), &canonical(memory)) {
        Ok(delta) => delta,
        Err(error) => return Some(error),
    };
    if delta.operations().is_empty() {
        return delta
            .schema_sources_update()
            .map(|_| "the schema sources".to_string());
    }
    delta.operations().first().map(|operation| match operation {
        Method::AddNode { node_id, .. } => format!("node '{node_id}' is not stored like this"),
        Method::RemoveNode { node_id } => format!("node '{node_id}' is only stored"),
        Method::AddEdge {
            source_id,
            target_id,
            ..
        } => format!("an edge '{source_id}' to '{target_id}' is not stored like this"),
        Method::RemoveEdge {
            source_id,
            target_id,
            relationship,
        } => {
            let kind = relationship.as_deref().unwrap_or("any relationship");
            format!("the edges '{source_id}' to '{target_id}' ({kind}) are stored differently")
        }
        Method::AddEmbedding { node_id, .. } => {
            format!("the vector of '{node_id}' is not stored like this")
        }
        _ => "the declared vector space".to_string(),
    })
}

/// `image` with each property row in one encoding: decoded, its keys in order.
#[cfg(debug_assertions)]
fn canonical(image: &GraphSnapshot) -> GraphSnapshot {
    fn ordered(value: serde_json::Value) -> serde_json::Value {
        use serde_json::Value;
        match value {
            Value::Object(fields) => {
                let fields: std::collections::BTreeMap<_, _> = fields.into_iter().collect();
                Value::Object(fields.into_iter().map(|(k, v)| (k, ordered(v))).collect())
            }
            Value::Array(items) => Value::Array(items.into_iter().map(ordered).collect()),
            other => other,
        }
    }
    let row = |blob: &Arc<Vec<u8>>| match medulla_types::msgpack::decode_property_value(blob) {
        Ok(value) => Arc::new(ordered(value).to_string().into_bytes()),
        Err(_) => Arc::clone(blob),
    };
    let mut image = image.clone();
    for (_, blob) in &mut image.nodes {
        *blob = row(blob);
    }
    for (_, _, blob) in &mut image.edges {
        *blob = row(blob);
    }
    image
}

#[cfg(test)]
mod tests {
    use super::*;

    /// MEDULLA-DURABLE-KERNEL-R064.5: a row that differs is named, and another encoding of the
    /// same row is no difference.
    #[cfg(debug_assertions)]
    #[test]
    fn a_row_that_differs_between_memory_and_store_is_named() {
        use medulla_graph_core::graph::GraphCore;
        let image = |rows: &[(&str, serde_json::Value)]| {
            let core = GraphCore::new();
            for (id, row) in rows {
                let blob = rmp_serde::to_vec_named(row).expect("encode");
                core.add_node((*id).to_string(), blob);
            }
            core.snapshot()
        };
        let row = |state: u8| serde_json::json!({"state": state});
        let stored = image(&[("a", row(1)), ("b", row(1))]);
        assert_eq!(first_difference(&stored, &stored.clone()), None);
        let mut logged = stored.clone();
        logged.ledger.push("only in memory".to_string());
        assert_eq!(first_difference(&stored, &logged), None);
        let other = first_difference(&stored, &image(&[("a", row(1)), ("b", row(2))]));
        assert!(other.is_some_and(|text| text.contains("'b'")));
        let missing = first_difference(&stored, &image(&[("b", row(1))]));
        assert!(missing.is_some_and(|text| text.contains("'a'")));

        // {"x": 1, "y": 2} in both orders of its keys.
        let (one, two) = (b"\x82\xa1x\x01\xa1y\x02", b"\x82\xa1y\x02\xa1x\x01");
        let encoded = |blob: &[u8]| {
            let core = GraphCore::new();
            core.add_node("a".to_string(), blob.to_vec());
            core.snapshot()
        };
        assert_eq!(first_difference(&encoded(one), &encoded(two)), None);
    }

    #[test]
    fn only_a_write_that_names_its_one_row_has_a_small_image() {
        let create = Method::CreateNodeIfAbsent {
            node_id: "n".to_string(),
            properties_msgpack: Vec::new(),
        };
        assert_eq!(named_row(&create), Some("n"));
        assert_eq!(named_row(&Method::ClearGraph), None);
        // A write that names further rows, or removes edges with its row, needs the whole image.
        assert_eq!(
            named_row(&Method::AddEdge {
                source_id: "n".to_string(),
                target_id: "m".to_string(),
                properties_msgpack: Vec::new(),
            }),
            None
        );
        assert_eq!(
            named_row(&Method::RemoveNode {
                node_id: "n".to_string()
            }),
            None
        );
    }
}
