use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet, HashSet};

use medulla_graph_core::graph::GraphView;
use medulla_types::materialization_status_machine::MaterializationEvent;

use super::materializations::OutgoingEdges;
use super::relations::relationship_of;
use super::{
    opaque_identity, refused, IncrementalDelta, IncrementalReasoningEvent,
    IncrementalReasoningIndex, ProjectionInvalidationKind, ProjectionPosition,
    ReasoningProjectionWakeup, WakeupEventSource,
};

/// A row that a committed result names, with the properties the graph holds for it now.
pub type ChangedRow = (String, Option<Vec<u8>>);

/// What a wake-up is resolved against: the graph after the commit, and the rows the committed
/// result names. The graph is copied for the first event that reads all of it, so a change that
/// nothing derived depends on copies nothing.
pub struct CommittedSource<'a> {
    copy: &'a dyn Fn() -> GraphView,
    derived: Option<&'a dyn Fn() -> GraphView>,
    view: OnceCell<GraphView>,
    changed_rows: Option<Vec<ChangedRow>>,
}

impl<'a> CommittedSource<'a> {
    pub fn new(copy: &'a dyn Fn() -> GraphView) -> Self {
        Self {
            copy,
            derived: None,
            view: OnceCell::new(),
            changed_rows: None,
        }
    }

    /// `derived` copies the rows of the index alone ([`IncrementalReasoningIndex::rows_of`]), for
    /// an event after which the index is made anew.
    pub fn with_derived_rows(mut self, derived: &'a dyn Fn() -> GraphView) -> Self {
        self.derived = Some(derived);
        self
    }

    /// `None` when the result does not name every row it changed: then everything is invalid.
    pub fn with_changed_rows(mut self, rows: Option<Vec<ChangedRow>>) -> Self {
        self.changed_rows = rows;
        self
    }

    fn view(&self) -> &GraphView {
        self.view.get_or_init(self.copy)
    }
}

impl IncrementalReasoningIndex {
    pub fn apply_wakeup(
        &mut self,
        position: ProjectionPosition,
        wakeup: &ReasoningProjectionWakeup,
        source: &CommittedSource<'_>,
    ) -> Result<IncrementalDelta, String> {
        wakeup.validate()?;
        if wakeup.event_source != WakeupEventSource::Inline {
            return Err(
                "reasoning projection wake-up events must be resolved from its batch".to_string(),
            );
        }
        let Some(position) = self.prepare_position(position)? else {
            return Ok(IncrementalDelta::default());
        };
        let mut touched_nodes = BTreeSet::new();
        let mut touched_edges = BTreeSet::new();
        let mut delta = IncrementalDelta::default();
        {
            let mut context = WakeupContext {
                committed_source_graph_version: position.source_graph_version,
                source,
                touched_nodes: &mut touched_nodes,
                touched_edges: &mut touched_edges,
                delta: &mut delta,
            };
            for event in &wakeup.events {
                apply_event(self, event, &mut context)?;
            }
        }
        let delta = complete_wakeup(self, source, touched_nodes, touched_edges, delta)?;
        self.position = Some(position);
        Ok(delta)
    }
}

struct WakeupContext<'a> {
    committed_source_graph_version: u64,
    source: &'a CommittedSource<'a>,
    touched_nodes: &'a mut BTreeSet<String>,
    touched_edges: &'a mut BTreeSet<(String, String)>,
    delta: &'a mut IncrementalDelta,
}

fn apply_event(
    index: &mut IncrementalReasoningIndex,
    event: &IncrementalReasoningEvent,
    context: &mut WakeupContext<'_>,
) -> Result<(), String> {
    match event {
        IncrementalReasoningEvent::NodeUpserted {
            node_ref,
            dependency_refs,
            generator_ref,
            is_materialization,
        } => apply_node_upserted(
            index,
            node_ref,
            dependency_refs,
            generator_ref,
            *is_materialization,
            context,
        ),
        IncrementalReasoningEvent::NodeRemoved { node_ref } => {
            apply_node_removed(index, node_ref, context)
        }
        IncrementalReasoningEvent::NodeChanged { node_ref } => {
            index.stale_dependents(node_ref, context.delta)?;
            context.touched_nodes.insert(node_ref.clone());
            Ok(())
        }
        IncrementalReasoningEvent::EdgeUpserted {
            source_ref,
            target_ref,
            relationship,
        } => apply_edge_upserted(index, source_ref, target_ref, relationship, context),
        IncrementalReasoningEvent::EdgeRemoved {
            source_ref,
            target_ref,
        } => apply_edge_removed(index, source_ref, target_ref, context),
        IncrementalReasoningEvent::Invalidate {
            invalidation,
            subject_ref,
        } => apply_invalidation(index, invalidation, subject_ref, context.delta),
        IncrementalReasoningEvent::Recompute {
            materialization_ref,
            expected_source_graph_version,
        } => {
            index.recompute_from_ref(
                materialization_ref,
                *expected_source_graph_version,
                context.committed_source_graph_version,
                context.source.view(),
            )?;
            Ok(())
        }
        IncrementalReasoningEvent::CommittedRows => apply_committed_rows(index, context),
        IncrementalReasoningEvent::InvalidateAll => apply_invalidate_all(index, context),
    }
}

fn apply_node_upserted(
    index: &mut IncrementalReasoningIndex,
    node_ref: &str,
    dependency_refs: &BTreeSet<String>,
    generator_ref: &Option<String>,
    is_materialization: bool,
    context: &mut WakeupContext<'_>,
) -> Result<(), String> {
    index.stale_dependents(node_ref, context.delta)?;
    if is_materialization {
        index.register_materialization_refs(
            node_ref,
            dependency_refs.clone(),
            generator_ref.clone(),
        )?;
    } else {
        index.clear_materialization_state(node_ref);
    }
    // The event says all there is to know about a node without provenance.
    if is_materialization || index.has_provenance_edge_from(node_ref) {
        context.touched_nodes.insert(node_ref.to_string());
    }
    Ok(())
}

/// The rows a native operation changed make stale what depends on them, and nothing else. A row
/// that is itself derived is read again with its edges.
fn apply_committed_rows(
    index: &mut IncrementalReasoningIndex,
    context: &mut WakeupContext<'_>,
) -> Result<(), String> {
    let Some(rows) = &context.source.changed_rows else {
        return apply_invalidate_all(index, context);
    };
    for (node_id, properties) in rows {
        let node_ref = opaque_identity(node_id);
        index.stale_dependents(&node_ref, context.delta)?;
        let (dependencies, generator) = crate::resolve_provenance(properties.as_deref(), []);
        if index.materializations.contains_key(&node_ref)
            || index.has_provenance_edge_from(&node_ref)
            || !dependencies.is_empty()
            || generator.is_some()
        {
            context.touched_nodes.insert(node_ref);
        }
    }
    Ok(())
}

fn apply_node_removed(
    index: &mut IncrementalReasoningIndex,
    node_ref: &str,
    context: &mut WakeupContext<'_>,
) -> Result<(), String> {
    index.remove_incident(node_ref, context.delta)?;
    index.materialization_deps.remove(node_ref);
    index.remove_materialization_generator(node_ref);
    // Removing a materialization retracts it; a node that is not one has no status to write.
    index
        .fire(node_ref, MaterializationEvent::Retract)
        .map_err(refused)?;
    index.stale_dependents(node_ref, context.delta)?;
    context.touched_nodes.insert(node_ref.to_string());
    Ok(())
}

fn apply_edge_upserted(
    index: &mut IncrementalReasoningIndex,
    source_ref: &str,
    target_ref: &str,
    relationship: &Option<String>,
    context: &mut WakeupContext<'_>,
) -> Result<(), String> {
    if let Some(relationship) = relationship {
        index.add_edge_relationship(source_ref, target_ref, relationship)?;
    }
    index.stale_dependents(source_ref, context.delta)?;
    index.stale_dependents(target_ref, context.delta)?;
    // A pair that holds no relation of the index has nothing to read again.
    let pair = (source_ref.to_string(), target_ref.to_string());
    if index.tracks_pair(&pair) {
        context.touched_edges.insert(pair);
    }
    Ok(())
}

fn apply_edge_removed(
    index: &mut IncrementalReasoningIndex,
    source_ref: &str,
    target_ref: &str,
    context: &mut WakeupContext<'_>,
) -> Result<(), String> {
    let removed = index.remove_edge_refs(source_ref, target_ref)?;
    if removed {
        context.delta.edge_changes += 1;
    }
    index.stale_dependents(source_ref, context.delta)?;
    index.stale_dependents(target_ref, context.delta)?;
    // The removal may have named one of several edges of the pair: the others are read again.
    if removed {
        context
            .touched_edges
            .insert((source_ref.to_string(), target_ref.to_string()));
    }
    Ok(())
}

fn apply_invalidation(
    index: &mut IncrementalReasoningIndex,
    invalidation: &str,
    subject_ref: &str,
    delta: &mut IncrementalDelta,
) -> Result<(), String> {
    let kind = match invalidation {
        "policy_changed" => ProjectionInvalidationKind::PolicyChanged,
        "model_retired" => ProjectionInvalidationKind::ModelRetired,
        "ontology_evolved" => ProjectionInvalidationKind::OntologyEvolved,
        _ => return Err("reasoning invalidation event is invalid".to_string()),
    };
    delta
        .newly_stale
        .extend(index.invalidate(kind, subject_ref)?);
    Ok(())
}

fn apply_invalidate_all(
    index: &mut IncrementalReasoningIndex,
    context: &mut WakeupContext<'_>,
) -> Result<(), String> {
    let prior_epoch = index.recompute_epoch;
    let mut rebuilt = match (context.source.view.get(), context.source.derived) {
        (None, Some(derived)) => IncrementalReasoningIndex::from_graph_view(&derived())?,
        _ => IncrementalReasoningIndex::from_graph_view(context.source.view())?,
    };
    rebuilt.recompute_epoch = prior_epoch;
    let materializations: Vec<String> = rebuilt.materializations.keys().cloned().collect();
    for materialization in materializations {
        if rebuilt
            .fire(&materialization, MaterializationEvent::Invalidate)
            .map_err(refused)?
        {
            context.delta.newly_stale.insert(materialization);
        }
    }
    *index = rebuilt;
    context.touched_nodes.clear();
    context.touched_edges.clear();
    Ok(())
}

fn complete_wakeup(
    index: &mut IncrementalReasoningIndex,
    source: &CommittedSource<'_>,
    touched_nodes: BTreeSet<String>,
    touched_edges: BTreeSet<(String, String)>,
    delta: IncrementalDelta,
) -> Result<IncrementalDelta, String> {
    if touched_nodes.is_empty() && touched_edges.is_empty() {
        return Ok(delta);
    }
    let view = source.view();
    let source_nodes = view
        .node_properties
        .keys()
        .map(|node_id| (opaque_identity(node_id), node_id.as_str()))
        .collect::<BTreeMap<_, _>>();
    let touched: HashSet<&str> = touched_nodes
        .iter()
        .filter_map(|node_ref| source_nodes.get(node_ref).copied())
        .collect();
    let outgoing = OutgoingEdges::of(view, |source| touched.contains(source));
    for node_id in touched {
        index.refresh_from_graph_view(view, &outgoing, node_id)?;
    }
    for (source_ref, target_ref) in touched_edges {
        let edge = (source_ref, target_ref);
        let (source_ref, target_ref) = (&edge.0, &edge.1);
        let versions = source_nodes
            .get(source_ref)
            .zip(source_nodes.get(target_ref))
            .and_then(|(source_id, target_id)| {
                let pair = (source_id.to_string(), target_id.to_string());
                Some((*source_id, *target_id, view.edge_properties.get(&pair)?))
            });
        let Some((source_id, target_id, versions)) = versions else {
            index.remove_edge_refs(source_ref, target_ref)?;
            continue;
        };
        // An edge written beside a provenance edge registers nothing: the dependency and the
        // status of its source stay as they are.
        let is_provenance = |properties: &[u8]| {
            relationship_of(properties)
                .is_some_and(|name| matches!(name.as_str(), "DERIVED_FROM" | "GENERATED_BY"))
        };
        let keeps_provenance = index.provenance_edges.contains_key(&edge)
            && versions.iter().any(|version| is_provenance(version))
            && !versions
                .last()
                .is_some_and(|version| is_provenance(version));
        if keeps_provenance {
            index.remove_epistemic_refs(source_ref, target_ref);
        } else {
            index.remove_edge_refs(source_ref, target_ref)?;
        }
        for properties in versions {
            if !(keeps_provenance && is_provenance(properties)) {
                index.add_edge(source_id, target_id, properties)?;
            }
        }
    }
    Ok(delta)
}

#[cfg(test)]
mod tests;
