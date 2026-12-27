use std::collections::{BTreeMap, BTreeSet};

use medulla_types::materialization_status_machine::MaterializationEvent;

use super::{
    decode, opaque_identity, refused, remove_value, IncrementalDelta, IncrementalReasoningIndex,
};

/// The relationship an edge names, in capitals.
pub(super) fn relationship_of(properties: &[u8]) -> Option<String> {
    decode(properties)?
        .get("relationship")
        .and_then(serde_json::Value::as_str)
        .map(str::to_ascii_uppercase)
}

/// The relation of an edge, when it is one the index holds.
fn held_relation_of(properties: &[u8]) -> Option<String> {
    relationship_of(properties).filter(|relationship| {
        matches!(
            relationship.as_str(),
            "SUPPORTS"
                | "CONTRADICTS"
                | "ATTACKS"
                | "CAUSES"
                | "ENABLES"
                | "DERIVED_FROM"
                | "GENERATED_BY"
        )
    })
}

pub(super) fn is_held_relation(properties: &[u8]) -> bool {
    held_relation_of(properties).is_some()
}

impl IncrementalReasoningIndex {
    pub(super) fn canonical_edge_generators(&self) -> BTreeMap<String, String> {
        let mut generators = BTreeMap::new();
        for ((materialization, generator), relationship) in &self.provenance_edges {
            if relationship == "GENERATED_BY" {
                generators
                    .entry(materialization.clone())
                    .or_insert_with(|| generator.clone());
            }
        }
        generators
    }

    pub(super) fn reconcile_edge_generator(&mut self, materialization: &str) {
        // Tuple ordering groups every target for one source contiguously. Seek to
        // that prefix in O(log P), then inspect only this materialization's P_m
        // provenance rows. The first GENERATED_BY target is therefore the same
        // canonical opaque target selected by a complete ordered scan.
        let lower_bound = (materialization.to_string(), String::new());
        let generator = self
            .provenance_edges
            .range(lower_bound..)
            .take_while(|((source, _), _)| source == materialization)
            .find_map(|((_, target), relationship)| {
                (relationship == "GENERATED_BY").then(|| target.clone())
            });
        self.replace_materialization_generator(materialization, generator);
    }

    /// Whether the pair holds a relation of this index.
    pub(super) fn tracks_pair(&self, pair: &(String, String)) -> bool {
        self.epistemic_edges.contains_key(pair) || self.provenance_edges.contains_key(pair)
    }

    /// Whether an edge that leaves the node makes it depend on another one.
    pub(super) fn has_provenance_edge_from(&self, node_ref: &str) -> bool {
        self.provenance_edges
            .range((node_ref.to_string(), String::new())..)
            .next()
            .is_some_and(|((source, _), _)| source == node_ref)
    }

    pub(super) fn add_edge(
        &mut self,
        source: &str,
        target: &str,
        properties: &[u8],
    ) -> Result<bool, String> {
        let Some(relationship) = held_relation_of(properties) else {
            return Ok(false);
        };
        self.add_edge_relationship(source, target, &relationship)
    }

    pub(super) fn add_edge_relationship(
        &mut self,
        source: &str,
        target: &str,
        relationship: &str,
    ) -> Result<bool, String> {
        let source = opaque_identity(source);
        let target = opaque_identity(target);
        if matches!(relationship, "DERIVED_FROM" | "GENERATED_BY") {
            self.provenance_edges
                .insert((source.clone(), target.clone()), relationship.to_string());
            self.register_status(&source)?;
            // Both provenance relationships are invalidation dependencies. The
            // canonical generator is the lexicographically first GENERATED_BY
            // target, matching GraphView's BTreeMap bootstrap order regardless of
            // mutation arrival order.
            self.materialization_deps
                .entry(source.clone())
                .or_default()
                .insert(target);
            self.reconcile_edge_generator(&source);
            return Ok(true);
        }
        // The new relation replaces the epistemic one of its pair. A provenance edge of the same
        // pair is an edge of its own and stays the dependency it is.
        self.remove_epistemic_refs(&source, &target);
        self.epistemic_edges
            .insert((source.clone(), target.clone()), relationship.to_string());
        match relationship {
            "CAUSES" | "ENABLES" => {
                self.causal_out.entry(source).or_default().insert(target);
            }
            "CONTRADICTS" | "ATTACKS" => {
                self.conflicts
                    .entry(source.clone())
                    .or_default()
                    .insert(target.clone());
                self.conflicts.entry(target).or_default().insert(source);
            }
            _ => {}
        }
        Ok(true)
    }

    pub(super) fn remove_edge(&mut self, source: &str, target: &str) -> Result<bool, String> {
        self.remove_edge_refs(&opaque_identity(source), &opaque_identity(target))
    }

    /// Removes every relation of the pair, the provenance one and the epistemic one.
    pub(super) fn remove_edge_refs(&mut self, source: &str, target: &str) -> Result<bool, String> {
        let provenance = self
            .provenance_edges
            .remove(&(source.to_string(), target.to_string()));
        if let Some(relationship) = &provenance {
            if matches!(relationship.as_str(), "DERIVED_FROM" | "GENERATED_BY") {
                remove_value(&mut self.materialization_deps, source, target);
            }
            if relationship == "GENERATED_BY" {
                self.reconcile_edge_generator(source);
            }
            self.fire(source, MaterializationEvent::Invalidate)
                .map_err(refused)?;
        }
        Ok(self.remove_epistemic_refs(source, target) || provenance.is_some())
    }

    /// Removes the epistemic relation of the pair; `false` when it has none.
    pub(super) fn remove_epistemic_refs(&mut self, source: &str, target: &str) -> bool {
        let removed = self
            .epistemic_edges
            .remove(&(source.to_string(), target.to_string()));
        let Some(relationship) = removed else {
            return false;
        };
        if matches!(relationship.as_str(), "CAUSES" | "ENABLES") {
            remove_value(&mut self.causal_out, source, target);
        }
        if matches!(relationship.as_str(), "CONTRADICTS" | "ATTACKS") {
            remove_value(&mut self.conflicts, source, target);
            remove_value(&mut self.conflicts, target, source);
        }
        true
    }

    pub(super) fn remove_incident(
        &mut self,
        node_id: &str,
        delta: &mut IncrementalDelta,
    ) -> Result<(), String> {
        let node_id = opaque_identity(node_id);
        let edges = self
            .epistemic_edges
            .keys()
            .chain(self.provenance_edges.keys())
            .filter(|(source, target)| source == &node_id || target == &node_id)
            .cloned()
            .collect::<Vec<_>>();
        for (source, target) in edges {
            if self.remove_edge_refs(&source, &target)? {
                delta.edge_changes += 1;
            }
        }
        Ok(())
    }

    pub(super) fn stale_dependents(
        &mut self,
        changed: &str,
        delta: &mut IncrementalDelta,
    ) -> Result<(), String> {
        let mut frontier = vec![opaque_identity(changed)];
        let mut visited = BTreeSet::new();
        while let Some(subject) = frontier.pop() {
            if !visited.insert(subject.clone()) {
                continue;
            }
            let dependents = self
                .materialization_deps
                .iter()
                .filter(|(_, deps)| deps.contains(&subject))
                .map(|(id, _)| id.clone())
                .collect::<Vec<_>>();
            for dependent in dependents {
                if self
                    .fire(&dependent, MaterializationEvent::Invalidate)
                    .map_err(refused)?
                {
                    delta.newly_stale.insert(dependent.clone());
                }
                frontier.push(dependent);
            }
        }
        Ok(())
    }
}
