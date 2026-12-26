//! The edges that put an asset into a business domain (MEDULLA-TYPED-PACKS-R802.11).
//!
//! Whoever governs the domain reviews its assets, so such an edge confers authority over its
//! source like an assignment does. [`sources_judged`] names the sources whose domain a write
//! adds, changes or ends, and the writer of each must be its owner.

use medulla_types::msgpack::decode_edge_relationship;

use crate::algorithms::{decode_batch_operations, BatchOperation};
use crate::graph::GraphCore;
use crate::protocol::Method;

/// The relations that put a catalog asset into a business domain.
const DOMAIN_RELATIONS: [&str; 2] = ["inBusinessDomain", "metricDomain"];

/// Whether the relation `name` puts its source into the business domain it leads to.
pub fn is_domain_relation(name: &str) -> bool {
    name.strip_prefix(medulla_source_types::catalog_queries::CAT)
        .is_some_and(|local| DOMAIN_RELATIONS.contains(&local))
}

fn confers(edge: &[u8]) -> bool {
    decode_edge_relationship(edge).is_some_and(|name| is_domain_relation(&name))
}

/// The nodes whose business domain `method` adds, changes or ends, against the edges `core`
/// stores. A node the graph does not store yet has no owner, and its writer makes it.
pub fn sources_judged(core: &GraphCore, method: &Method) -> Result<Vec<String>, String> {
    let adds = |source: &str, target: &str, edge: &Vec<u8>| {
        confers(edge) && !core.get_edge_properties(source, target).contains(edge)
    };
    // The relation a write ends; without one it ends every edge of the pair.
    let ends = |source: &str, target: &str, relation: Option<&str>| {
        relation.is_none_or(is_domain_relation)
            && core.get_edge_properties(source, target).iter().any(|edge| {
                let held = decode_edge_relationship(edge);
                held.as_deref().is_some_and(is_domain_relation)
                    && relation.is_none_or(|relation| held.as_deref() == Some(relation))
            })
    };
    let members = |domain: &str| {
        let mut members = core.get_predecessors(domain).unwrap_or_default();
        members.retain(|source| source != domain && ends(source, domain, None));
        members
    };
    let mut sources = match method {
        Method::AddEdge {
            source_id,
            target_id,
            properties_msgpack,
        } if adds(source_id, target_id, properties_msgpack) => vec![source_id.clone()],
        Method::RemoveEdge {
            source_id,
            target_id,
            relationship,
        } if ends(source_id, target_id, relationship.as_deref()) => vec![source_id.clone()],
        Method::InvalidateEdge {
            source_id,
            target_id,
            relationship,
            ..
        } if ends(source_id, target_id, Some(relationship)) => vec![source_id.clone()],
        Method::SupersedeEdge {
            source_id,
            target_id,
            properties_msgpack,
            prior_source,
            prior_target,
            prior_relationship,
            ..
        } => {
            let mut sources = Vec::new();
            if adds(source_id, target_id, properties_msgpack) {
                sources.push(source_id.clone());
            }
            if ends(prior_source, prior_target, Some(prior_relationship)) {
                sources.push(prior_source.clone());
            }
            sources
        }
        Method::RemoveNode { node_id } => members(node_id),
        Method::BatchUpdate { operations_msgpack } => decode_batch_operations(operations_msgpack)?
            .into_iter()
            .flat_map(|operation| match operation {
                BatchOperation::AddEdge {
                    source,
                    target,
                    properties_msgpack,
                    ..
                } if adds(&source, &target, &properties_msgpack) => vec![source],
                BatchOperation::RemoveEdge {
                    source,
                    target,
                    relationship,
                } if ends(&source, &target, relationship.as_deref()) => vec![source],
                BatchOperation::RemoveNode { id } => members(&id),
                _ => Vec::new(),
            })
            .collect(),
        _ => Vec::new(),
    };
    sources.sort();
    sources.dedup();
    Ok(sources)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edge(relation: &str) -> Vec<u8> {
        rmp_serde::to_vec_named(&serde_json::json!({ "relationship": relation })).unwrap()
    }

    fn of(local: &str) -> String {
        format!("{}{local}", medulla_source_types::catalog_queries::CAT)
    }

    /// Every way an edge is written, changed or ended names the source, and no other relation does.
    // spec: MEDULLA-TYPED-PACKS-R802.11
    #[test]
    fn every_way_to_a_domain_names_the_asset() {
        for relation in ["inBusinessDomain", "metricDomain", "aboutAsset"].map(of) {
            let core = GraphCore::new();
            for id in ["asset", "domain", "other"] {
                core.add_node(id.into(), edge("none"));
            }
            core.add_edge("asset".into(), "domain".into(), edge(&relation))
                .unwrap();
            let (source_id, target_id) = ("asset".to_string(), "domain".to_string());
            let batch = |operation: serde_json::Value| Method::BatchUpdate {
                operations_msgpack: rmp_serde::to_vec_named(&[operation]).unwrap(),
            };
            let writes = [
                Method::AddEdge {
                    source_id: source_id.clone(),
                    target_id: "other".into(),
                    properties_msgpack: edge(&relation),
                },
                Method::RemoveEdge {
                    source_id: source_id.clone(),
                    target_id: target_id.clone(),
                    relationship: None,
                },
                Method::InvalidateEdge {
                    source_id: source_id.clone(),
                    target_id: target_id.clone(),
                    relationship: relation.clone(),
                    invalid_at: 1,
                    tx_now: 1,
                },
                Method::SupersedeEdge {
                    source_id: "other".into(),
                    target_id: target_id.clone(),
                    properties_msgpack: edge("none"),
                    prior_source: source_id.clone(),
                    prior_target: target_id.clone(),
                    prior_relationship: relation.clone(),
                    valid_at: 1,
                    tx_now: 1,
                },
                Method::RemoveNode {
                    node_id: target_id.clone(),
                },
                batch(serde_json::json!({
                    "op": "add_edge", "source": "asset", "target": "other",
                    "properties": {"relationship": relation},
                })),
                batch(serde_json::json!({
                    "op": "remove_edge", "source": "asset", "target": "domain",
                })),
                batch(serde_json::json!({"op": "remove_node", "id": "domain"})),
            ];
            let wanted: &[&str] = if is_domain_relation(&relation) {
                &["asset"]
            } else {
                &[]
            };
            for write in &writes {
                assert_eq!(sources_judged(&core, write).unwrap(), wanted, "{write:?}");
            }
            // The same edge once more changes nothing.
            let again = Method::AddEdge {
                source_id,
                target_id,
                properties_msgpack: edge(&relation),
            };
            assert!(sources_judged(&core, &again).unwrap().is_empty());
        }
    }
}
