//! What the request graph declares about the entities telemetry binds to
//! (EH-408 / EH-409).
//!
//! An individual takes part when its node `type` names a class the ontology
//! subsumes under a bindable class (see [`super::classes`]) AND the verified
//! caller can see its row. It declares, as node properties:
//!
//! * [`RESOLUTION_KEYS_PROPERTY`] -- an object of attribute name → value, the
//!   resolution-key values telemetry from it carries (for example
//!   `{"service.name": "checkout"}`);
//! * [`DECLARED_HEALTH_PROPERTY`] -- optional, a declared health such as
//!   `{"health": "healthy", "max_error_ratio": 0.05}` or `{"health": "retired"}`.
//!
//! A Pod individual with a `scheduledBy` edge to a Workload individual
//! declares that its behaviour also rolls up to that Workload.
//!
//! An individual declaring neither takes no part. One whose declaration does
//! not parse is skipped and counted, never guessed at.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use medulla_graph_core::graph::GraphCore;
use medulla_stream::telemetry::{
    Aggregation, Declarations, DeclaredEntity, DeclaredHealth, DeclaredState, EntityClass,
    EntityRef,
};

use super::classes::{bindable_types, BindableTypes};
use serde_json::Value;
use tokio::sync::RwLock;

use medulla_server_api::state::ServerState;
use medulla_server_graph_request_boundary::dispatch::shared::timed_read;
use medulla_server_request_identity::authority_context::VerifiedRequestContext;

pub const RESOLUTION_KEYS_PROPERTY: &str = "resolution_keys";
pub const DECLARED_HEALTH_PROPERTY: &str = "declared_health";
/// The Pod → Workload relation (`infrastructure:scheduledBy`).
pub const SCHEDULED_BY: &str = "scheduledBy";
const SCHEDULED_BY_IRI: &str = medulla_types::ontology_iri!("infrastructure#scheduledBy");

/// The most individuals of one node type a derivation reads.
const MAX_INDIVIDUALS_PER_TYPE: usize = 100_000;

/// The declarations read from one graph, and how many were unusable.
#[derive(Debug, Default)]
pub struct ReadDeclarations {
    pub declarations: Declarations,
    pub invalid: usize,
}

/// Read the declarations of `graph` visible to the verified caller.
pub async fn read(
    state: &Arc<RwLock<ServerState>>,
    graph: &str,
    verified: &VerifiedRequestContext,
) -> Result<ReadDeclarations, String> {
    medulla_server_graph_request_boundary::dispatch::shared::ensure_graph_resident(state, graph)
        .await;
    let (core, authority) = {
        let current = timed_read(state).await;
        medulla_server_graph_request_boundary::dispatch::shared::authorized_graph_read(
            &current,
            graph,
            verified,
            &format!("GRAPH_NOT_FOUND: {graph}"),
        )?
    };
    let sources = core.schema_sources();
    let types =
        medulla_kernel::kernel::dispatch_support::spawn_blocking(move || bindable_types(&sources))
            .await
            .map_err(|_| "telemetry schema classification worker failed".to_string())??;
    Ok(declarations_from(&core, &types, |node_id, properties| {
        authority.can_see_node(properties, core.is_schema_node(node_id))
    }))
}

/// The declarations of every individual of a bindable type that `visible`
/// admits. A node found under several type labels is read once, under the
/// union of their target classes.
pub fn declarations_from(
    core: &GraphCore,
    types: &BindableTypes,
    visible: impl Fn(&str, &[u8]) -> bool,
) -> ReadDeclarations {
    let mut individuals = Individuals::new();
    for node_type in types.types() {
        let targets = types.targets(node_type).cloned().unwrap_or_default();
        for (node_id, properties) in core.get_nodes_by_label(node_type, MAX_INDIVIDUALS_PER_TYPE) {
            if visible(&node_id, &properties) {
                let entry = individuals
                    .entry(node_id)
                    .or_insert_with(|| (BTreeSet::new(), properties));
                entry.0.extend(targets.iter().copied());
            }
        }
    }
    let mut read = ReadDeclarations::default();
    read.declarations.aggregations = aggregations(core, &individuals);
    for (node_id, (classes, properties)) in individuals {
        for class in classes {
            read.push(class, node_id.clone(), &properties);
        }
    }
    read
}

/// The visible individuals and the target classes each binds as.
type Individuals = BTreeMap<String, (BTreeSet<EntityClass>, Vec<u8>)>;

/// Every declared `Pod --scheduledBy--> Workload` edge between two visible
/// individuals: the part-of relation a Pod's behaviour also rolls up along.
fn aggregations(core: &GraphCore, individuals: &Individuals) -> Vec<Aggregation> {
    let binds_as = |id: &str, class: EntityClass| {
        individuals
            .get(id)
            .is_some_and(|(classes, _)| classes.contains(&class))
    };
    let mut out = Vec::new();
    for pod in individuals
        .keys()
        .filter(|id| binds_as(id, EntityClass::Pod))
    {
        for workload in core.get_successors(pod).unwrap_or_default() {
            if binds_as(&workload, EntityClass::Deployment) && scheduled_by(core, pod, &workload) {
                out.push(Aggregation {
                    part: EntityRef {
                        class: EntityClass::Pod,
                        id: pod.clone(),
                    },
                    whole: EntityRef {
                        class: EntityClass::Deployment,
                        id: workload,
                    },
                    relation: SCHEDULED_BY.to_string(),
                });
            }
        }
    }
    out.sort();
    out
}

/// Whether an edge `source → target` carries the `scheduledBy` relation,
/// named by its local name or its infrastructure IRI.
fn scheduled_by(core: &GraphCore, source: &str, target: &str) -> bool {
    core.get_edge_properties(source, target)
        .iter()
        .any(|properties| edge_relation(properties).is_some_and(is_scheduled_by))
}

fn edge_relation(properties: &[u8]) -> Option<String> {
    let edge = medulla_types::msgpack::decode_property_value(properties).ok()?;
    edge.get("relationship")
        .and_then(Value::as_str)
        .map(str::to_string)
}

fn is_scheduled_by(relation: String) -> bool {
    relation == SCHEDULED_BY || relation == SCHEDULED_BY_IRI
}

impl ReadDeclarations {
    fn push(&mut self, class: EntityClass, node_id: String, properties: &[u8]) {
        let Ok(node) = medulla_types::msgpack::decode_property_value(properties) else {
            self.invalid += 1;
            return;
        };
        let entity = EntityRef { class, id: node_id };
        match declared_keys(&node) {
            Declared::Valid(keys) => self.declarations.entities.push(DeclaredEntity {
                entity: entity.clone(),
                keys,
            }),
            Declared::Invalid => self.invalid += 1,
            Declared::Absent => {}
        }
        match declared_health(&node) {
            Declared::Valid(health) => self.declarations.health.push(DeclaredState {
                declared_by: entity.id.clone(),
                entity,
                health,
            }),
            Declared::Invalid => self.invalid += 1,
            Declared::Absent => {}
        }
    }
}

/// One optional declaration read from a node.
enum Declared<T> {
    Absent,
    Invalid,
    Valid(T),
}

fn declared_keys(node: &Value) -> Declared<BTreeMap<String, String>> {
    let Some(keys) = node.get(RESOLUTION_KEYS_PROPERTY) else {
        return Declared::Absent;
    };
    let parsed: Option<BTreeMap<String, String>> = keys.as_object().and_then(|object| {
        object
            .iter()
            .map(|(name, value)| Some((name.clone(), value.as_str()?.to_string())))
            .collect()
    });
    match parsed {
        Some(keys) if !keys.is_empty() => Declared::Valid(keys),
        _ => Declared::Invalid,
    }
}

fn declared_health(node: &Value) -> Declared<DeclaredHealth> {
    let Some(health) = node.get(DECLARED_HEALTH_PROPERTY) else {
        return Declared::Absent;
    };
    match serde_json::from_value(health.clone()) {
        Ok(health) => Declared::Valid(health),
        Err(_) => Declared::Invalid,
    }
}
