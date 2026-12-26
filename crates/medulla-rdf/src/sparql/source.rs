//! Where a query finds the rows of a graph (MEDULLA-FEDERATED-QUERY-R768.5).

use std::ops::ControlFlow;

use super::flow::{Fed, Halt};
use super::*;

/// Takes one part of a graph and says whether it wants the next one.
pub type PartSink<'s> = &'s mut dyn FnMut(&GraphView) -> ControlFlow<()>;

/// A graph of a dataset as its reader sees it, handed over in parts. A node is in one part, and
/// the edges from one node to another are in one part.
pub trait RowSource {
    /// Hand over the graph. With `nodes`, at least the rows of these nodes and the edges that leave
    /// them, and nothing else has to come.
    fn each(&self, nodes: Option<&[String]>, take: PartSink<'_>) -> Result<(), String>;

    /// The whole graph, when it is in memory in one part.
    fn whole(&self) -> Option<&GraphView> {
        None
    }

    /// About how many rows the graph has.
    fn rows(&self) -> u64;
}

impl RowSource for GraphView {
    fn each(&self, _nodes: Option<&[String]>, take: PartSink<'_>) -> Result<(), String> {
        let _ = take(self);
        Ok(())
    }

    fn whole(&self) -> Option<&GraphView> {
        Some(self)
    }

    fn rows(&self) -> u64 {
        (self.node_properties.len() + self.edge_properties.len()) as u64
    }
}

/// Hand the parts of the active graph to `take`. A graph that can not be read ends the query.
pub(super) fn in_parts(
    ctx: &Ctx,
    nodes: Option<&[String]>,
    mut take: impl FnMut(&GraphView) -> Fed,
) -> Fed {
    let mut fed = Ok(());
    let read = ctx.active.each(nodes, &mut |part| match take(part) {
        Ok(()) => ControlFlow::Continue(()),
        halt => {
            fed = halt;
            ControlFlow::Break(())
        }
    });
    fed?;
    read.map_err(|refusal| {
        ctx.refuse(refusal.clone());
        Halt::Refused(refusal)
    })
}

/// [`in_parts`] for a step that wants all of them.
pub(super) fn in_all_parts(
    ctx: &Ctx,
    nodes: Option<&[String]>,
    mut take: impl FnMut(&GraphView) -> Result<(), String>,
) -> Result<(), String> {
    match in_parts(ctx, nodes, |part| Ok(take(part)?)) {
        Ok(()) | Err(Halt::Enough) => Ok(()),
        Err(Halt::Refused(refusal)) => Err(refusal),
    }
}

/// The content of the node `key` of the active graph.
pub(super) fn node_row(ctx: &Ctx, key: &str) -> Option<Arc<Vec<u8>>> {
    let mut found = None;
    // A failed read is recorded as the refusal of the query.
    let _ = in_all_parts(ctx, Some(&[key.to_string()]), |part| {
        found = found
            .take()
            .or_else(|| part.node_properties.get(key).cloned());
        Ok(())
    });
    found
}

/// The stored ids that `proj` names `iri`; `None` when more ids than these may have the name.
pub(super) fn ids_of(proj: &Projection, iri: &str) -> Option<Vec<String>> {
    let mut ids = Binding::iri(iri).node_keys();
    let local = proj
        .base_iri
        .as_ref()
        .and_then(|base| iri.strip_prefix(base.as_str()));
    if let Some(local) = local {
        // A blank in an id is an underscore in its name.
        if local.contains('_') {
            return None;
        }
        ids.push(local.to_string());
    }
    Some(ids)
}

/// A dataset graph put together in memory from its parts.
pub(super) fn merged<'s>(
    sources: impl Iterator<Item = &'s dyn RowSource>,
) -> Result<GraphView, String> {
    let mut out = GraphView::default();
    for source in sources {
        source.each(None, &mut |part| {
            merge_into(&mut out, part);
            ControlFlow::Continue(())
        })?;
    }
    Ok(out)
}
