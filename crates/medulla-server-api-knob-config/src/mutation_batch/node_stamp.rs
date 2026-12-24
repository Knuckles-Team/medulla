//! The write-time identity stamp of a new node (MEDULLA-IDENTITY-R727.1).
//!
//! `compile_methods` calls [`stamp_all`] on the whole write set. A node a verified writer
//! creates carries the tenant it belongs to ([`NODE_TENANT_PROPERTY`]) and the owner the row
//! rules read, so the tenant's own readers see it and another tenant's readers do not. The
//! stamp is one function at the one compile chokepoint: no writer stamps it for itself, and a
//! writer that already named a tenant or an owner keeps its value (refusing a foreign one is a
//! check of its own, not this stamp).
//!
//! The owner keys are RLS vocabulary and exist only under the `security` feature — the same
//! gate `medulla-isolation` puts on these imports — so the owner stamp and the foreign-owner
//! refusal ride that feature. The tenant stamp, what the cross-tenant read rule needs at the
//! write chokepoint, runs in every build.

#[cfg(feature = "security")]
use medulla_graph_core::rls::{RLS_OWNER_ID_KEY, RLS_OWNER_KEY};
use medulla_protocol_types::protocol::Method;
use medulla_query_types::wire::BatchOperation;
use medulla_types::tenant_identity::{same_tenant, NODE_TENANT_PROPERTY};
use serde_json::Value;

/// When the stamp names the writer as the owner of a node it creates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OwnerStamp {
    /// Whenever the node names no owner: a verified writer that is not `System`.
    Always,
    /// Only on a node that carries no tenant stamp yet: the batch compiler, which sees every
    /// write set, including one the gateway already judged. A `System` write the gateway left
    /// ownerless carries its tenant, so it stays ownerless here and System-only to read. Not for
    /// the write of a caller, who could name a tenant to leave no owner (MEDULLA-IDENTITY-R760.18).
    WithTenant,
    /// Never: a `System` writer is not a per-agent owner (BUG-193), and a record the engine keeps
    /// for several writers belongs to none of them. Only the tenant is stamped.
    Never,
}

/// The verified writer of one write set.
#[derive(Debug, Clone, Copy)]
pub struct NodeWriter<'a> {
    /// The verified principal in its hashed persistence form; `None` for an engine-internal
    /// write, which belongs to no tenant and is never stamped.
    pub principal: Option<&'a str>,
    /// The verified tenant scope.
    pub tenant: &'a str,
    /// Whether and when the writer becomes the owner.
    pub owner: OwnerStamp,
}

/// A created node's property map, in the one key order every stamped blob is encoded in.
type Properties = std::collections::BTreeMap<String, Value>;

/// The stamped blob, or `None` when it needs no stamp (both keys are already present) or does
/// not decode as a property map (an undecodable blob is refused elsewhere, never masked here).
/// `exists` tells the stamp the graph already holds a node under this id (see
/// [`stamp_one_create_aware`]): the owner stamp then leaves the stored owner alone.
fn stamped(blob: &[u8], writer: &NodeWriter<'_>, principal: &str, exists: bool) -> Option<Vec<u8>> {
    let mut map: Properties = medulla_types::msgpack::decode_property_object(blob)
        .ok()?
        .into_iter()
        .collect();
    stamp_properties(&mut map, writer, principal, exists)
        .then(|| rmp_serde::to_vec_named(&map).ok())
        .flatten()
}

/// Give a created node the writer's tenant when it names none, and its owner under the
/// writer's [`OwnerStamp`] rule; whether anything was added. `exists` marks a node the
/// graph already holds: an upsert/merge onto it keeps the row's stored owner.
fn stamp_properties(
    map: &mut Properties,
    writer: &NodeWriter<'_>,
    principal: &str,
    exists: bool,
) -> bool {
    let had_tenant = map.contains_key(NODE_TENANT_PROPERTY);
    if !had_tenant {
        map.insert(
            NODE_TENANT_PROPERTY.to_owned(),
            Value::String(writer.tenant.to_owned()),
        );
    }
    let owned = stamp_owner(map, writer, had_tenant, principal, exists);
    owned || !had_tenant
}

/// Name the writer as the owner of a node that names none, under its [`OwnerStamp`] rule.
/// A node the graph already holds (`exists`) is never re-owned here: the stamp names the
/// writer only on what its write creates (MEDULLA-IDENTITY-R760.6, amendment 2026-12-17).
#[cfg(feature = "security")]
fn stamp_owner(
    map: &mut Properties,
    writer: &NodeWriter<'_>,
    had_tenant: bool,
    principal: &str,
    exists: bool,
) -> bool {
    let owns = match writer.owner {
        OwnerStamp::Always => !exists,
        OwnerStamp::WithTenant => !had_tenant && !exists,
        OwnerStamp::Never => false,
    };
    if !owns || map.contains_key(RLS_OWNER_KEY) || map.contains_key(RLS_OWNER_ID_KEY) {
        return false;
    }
    map.insert(
        RLS_OWNER_ID_KEY.to_owned(),
        Value::String(principal.to_owned()),
    );
    true
}

/// Without the `security` feature there is no owner vocabulary, so there is no owner to stamp.
#[cfg(not(feature = "security"))]
fn stamp_owner(
    _map: &mut Properties,
    _writer: &NodeWriter<'_>,
    _had_tenant: bool,
    _principal: &str,
    _exists: bool,
) -> bool {
    false
}

/// `record` without the keys the write chokepoints stamp on a created node: its tenant, its
/// transaction time and, under `security`, its owner. A typed record stored as a node reads back through this, so a
/// record type that refuses unknown fields still decodes its own row.
pub fn remove_writer_stamps(record: &mut serde_json::Map<String, Value>) {
    record.remove(NODE_TENANT_PROPERTY);
    record.remove(medulla_protocol_types::mutation_batch::NODE_TX_FROM);
    #[cfg(feature = "security")]
    for key in [RLS_OWNER_KEY, RLS_OWNER_ID_KEY] {
        record.remove(key);
    }
}

/// Refuse a created node that names an owner other than its writer.
#[cfg(feature = "security")]
fn refuse_foreign_owner(map: &Properties, node_id: &str, principal: &str) -> Result<(), String> {
    let foreign = |key: &str| {
        map.get(key).is_some_and(|value| {
            !value.is_null()
                && !value.as_str().is_some_and(|owner| {
                    medulla_kernel::authority_guard::names_agent(owner, principal)
                })
        })
    };
    if foreign(RLS_OWNER_ID_KEY) || foreign(RLS_OWNER_KEY) {
        return Err(format!(
            "ACCESS_DENIED: node '{node_id}' names an owner other than its writer's"
        ));
    }
    Ok(())
}

/// Whether the stored row `blob` names `principal` as its owner: the writer re-saving its own
/// row (a replace that carries no owner key) is not an upsert onto someone else's row, so the
/// create-aware stamp ([`stamp_one_create_aware`]) still names it as the owner and the replace
/// keeps the row's access.
#[cfg(feature = "security")]
pub fn row_owned_by(blob: &[u8], principal: &str) -> bool {
    medulla_kernel::authority_guard::row_owned_by(blob, principal)
}

/// Without the `security` feature no row carries an owner, so none is the writer's.
#[cfg(not(feature = "security"))]
pub fn row_owned_by(_blob: &[u8], _principal: &str) -> bool {
    false
}

/// Without the `security` feature no node carries an owner, so none is foreign.
#[cfg(not(feature = "security"))]
fn refuse_foreign_owner(_map: &Properties, _node_id: &str, _principal: &str) -> Result<(), String> {
    Ok(())
}

fn stamp_blob(blob: &mut Vec<u8>, writer: &NodeWriter<'_>, principal: &str, exists: bool) {
    if let Some(stamped) = stamped(blob, writer, principal, exists) {
        *blob = stamped;
    }
}

/// Stamp the nodes one method creates. `existing` is the create-aware existence probe
/// ([`stamp_one_create_aware`]); `None` keeps the unconditioned stamp of [`stamp_one`].
fn stamp_method(
    method: &mut Method,
    writer: &NodeWriter<'_>,
    principal: &str,
    existing: Option<&dyn Fn(&str) -> bool>,
) {
    match method {
        Method::AddNode {
            node_id,
            properties_msgpack,
            ..
        }
        | Method::CreateNodeIfAbsent {
            node_id,
            properties_msgpack,
            ..
        } => {
            let exists = existing.is_some_and(|probe| probe(node_id));
            stamp_blob(properties_msgpack, writer, principal, exists);
        }
        Method::Batch { operations } => {
            for operation in operations {
                if let BatchOperation::CreateNodeIfAbsent {
                    node_id,
                    properties_msgpack,
                    ..
                } = operation
                {
                    let exists = existing.is_some_and(|probe| probe(node_id));
                    stamp_blob(properties_msgpack, writer, principal, exists);
                }
            }
        }
        Method::BatchUpdate { operations_msgpack } => {
            // MEDULLA-IDENTITY-R760.6's residual, closed: `BatchUpdate` carries its
            // op list as ONE msgpack blob in the graph-ops wire contract the apply
            // layer's `decode_batch_operations` reads — a list of objects keyed by
            // `op`, the creates (`add_node`/`upsert_node`) naming the node under
            // `id` and its properties under `properties`. The stamp decodes that
            // list, stamps the creates' properties, and re-encodes ONLY when a
            // stamp was injected, so a batch needing none keeps its exact bytes.
            // An undecodable blob is refused by the apply layer that decodes it,
            // never masked here: the method passes through unstamped, exactly as
            // an undecodable property blob does. Under the create-aware probe
            // (amendment 2026-12-17) an op whose `id` names a node the graph
            // already holds keeps the row's stored owner; an op naming no `id` is
            // refused by the apply layer, so it is stamped as a create.
            if let Ok(mut operations) = medulla_types::msgpack::decode_bounded::<Vec<Value>>(
                operations_msgpack,
                medulla_types::msgpack::MsgpackLimits::new(
                    medulla_types::msgpack::MAX_PROPERTY_BYTES,
                    medulla_types::msgpack::MAX_PROPERTY_ITEMS,
                    medulla_types::msgpack::DEFAULT_MAX_DEPTH,
                ),
            ) {
                let mut changed = false;
                for operation in &mut operations {
                    if !matches!(
                        operation.get("op").and_then(Value::as_str),
                        Some("add_node") | Some("upsert_node")
                    ) {
                        continue;
                    }
                    // A create naming no properties reads as the empty object the
                    // apply layer merges; a non-object `properties` is refused
                    // there, so it is left for that refusal, never replaced here.
                    let mut map: Properties = match operation.get("properties") {
                        None => Properties::new(),
                        Some(Value::Object(named)) => named
                            .iter()
                            .map(|(key, value)| (key.clone(), value.clone()))
                            .collect(),
                        _ => continue,
                    };
                    let exists = existing.is_some_and(|probe| {
                        operation
                            .get("id")
                            .and_then(Value::as_str)
                            .is_some_and(probe)
                    });
                    if stamp_properties(&mut map, writer, principal, exists) {
                        changed = true;
                        if let Some(object) = operation.as_object_mut() {
                            object.insert(
                                "properties".to_owned(),
                                Value::Object(map.into_iter().collect()),
                            );
                        }
                    }
                }
                if changed {
                    if let Ok(encoded) = rmp_serde::to_vec_named(&operations) {
                        *operations_msgpack = encoded;
                    }
                }
            }
        }
        _ => {}
    }
}

/// Stamp the nodes one method creates with its verified writer's tenant and owner. A write
/// with no verified principal (an engine-internal one) passes through.
pub fn stamp_one(mut method: Method, writer: &NodeWriter<'_>) -> Method {
    if let Some(principal) = writer.principal {
        stamp_method(&mut method, writer, principal, None);
    }
    method
}

/// The create-aware stamp ([`stamp_one`] plus an existence probe, MEDULLA-IDENTITY-R760.6
/// amendment 2026-12-17): `node_exists` answers whether the graph already holds a node
/// under an id that the writer does not own (an absent node, or one whose stored owner is
/// the writer, is a node the writer may be named the owner of). The writer stamps a held
/// node's tenant but NOT its owner — an upsert/merge onto someone else's row keeps the
/// row's stored `_owner_id` — so only a node the write truly creates, or the writer's own
/// row it re-saves, is named as the writer's. The gateway routes this variant:
/// its `OwnerStamp::Always` rule ignored the tenant key the compile-time stamp honours,
/// so a member's merge onto the owner's stored row was injected `_owner_id=member` and
/// the R760.4 authority guard refused the merge as conferring authority. A write with no
/// verified principal passes through, as [`stamp_one`] does.
pub fn stamp_one_create_aware(
    mut method: Method,
    writer: &NodeWriter<'_>,
    node_exists: &dyn Fn(&str) -> bool,
) -> Method {
    if let Some(principal) = writer.principal {
        stamp_method(&mut method, writer, principal, Some(node_exists));
    }
    method
}

/// Stamp every node a write set creates with its verified writer's tenant and owner.
pub fn stamp_all(methods: Vec<Method>, writer: &NodeWriter<'_>) -> Vec<Method> {
    methods
        .into_iter()
        .map(|method| stamp_one(method, writer))
        .collect()
}

/// The staged-write twin of [`stamp_one`]/[`stamp_all`] (MEDULLA-IDENTITY-R760.6's
/// residual, closed): the writes that never carry a compilable `Method` — a Cypher
/// write, an RDF materialisation, an internal graph commit — land on a staged
/// `GraphCore` between the authoritative base image and its snapshot. This stamps
/// the nodes that write creates, IN PLACE, before the image is diffed, snapshotted
/// or committed.
///
/// The created set is `staged − base_ids`: a node the base image already holds is
/// never retro-stamped, and a node created and removed inside the same batch is
/// absent from the staged image, so neither is stamped. A created node that names
/// an owner or tenant keeps its own value unless the value is foreign: a foreign
/// `_owner_id`, or a tenant other than the writer's by canonical identity, is
/// refused — the staged twin of
/// `medulla_kernel::authority_guard::refuse_forged_stamps`, which these surfaces
/// never meet because they bypass the method guards. A created node that names
/// neither gets the writer's stamps, under the writer's [`OwnerStamp`] rule. A
/// write with no verified principal (an engine-internal one) passes through
/// unstamped, as [`stamp_one`] does. An undecodable property blob is refused
/// elsewhere, never masked here: the node passes through unstamped.
pub fn stamp_staged_nodes(
    staged: &medulla_graph_core::graph::GraphCore,
    base_ids: &std::collections::HashSet<String>,
    writer: &NodeWriter<'_>,
) -> Result<(), String> {
    stamp_staged_nodes_keeping(staged, base_ids, writer, None, false)
}

/// [`stamp_staged_nodes`] for the call of a stored query: a result the engine keeps for the reader
/// `results_of` stays without an owner. With `restores` the rows are those of an image that `System`
/// or an administrator brings back, and each keeps the owner it names (MEDULLA-IDENTITY-R760.6).
pub fn stamp_staged_nodes_keeping(
    staged: &medulla_graph_core::graph::GraphCore,
    base_ids: &std::collections::HashSet<String>,
    writer: &NodeWriter<'_>,
    results_of: Option<&str>,
    restores: bool,
) -> Result<(), String> {
    let Some(principal) = writer.principal else {
        return Ok(());
    };
    for node_id in staged.node_ids() {
        // A record of the violation log is the engine's own row and stays without an owner.
        if base_ids.contains(&node_id) || crate::violation_rows::is_record(&node_id) {
            continue;
        }
        let Some(blob) = staged.get_node_properties(&node_id) else {
            continue;
        };
        let Ok(map) = medulla_types::msgpack::decode_property_object(&blob) else {
            continue;
        };
        let mut map: Properties = map.into_iter().collect();
        if !restores {
            refuse_foreign_owner(&map, &node_id, principal)?;
        }
        if map
            .get(NODE_TENANT_PROPERTY)
            .and_then(Value::as_str)
            .is_some_and(|tenant| !same_tenant(tenant, writer.tenant))
        {
            return Err(format!(
                "ACCESS_DENIED: node '{node_id}' names a tenant other than its writer's"
            ));
        }
        // Every node this loop stamps is `staged − base_ids`: a create by
        // construction, so the owner stamp is never held back by an existence
        // probe here (a base node is skipped above, never retro-stamped).
        // The usage counter of a tenant counts for all its agents, so nobody owns it.
        // A kept result is served by a call of its query only, so it has no owner either.
        let engine_row = node_id.starts_with(crate::caller_rows::USAGE_COUNTER_PREFIX)
            || results_of
                .is_some_and(|reader| crate::caller_rows::is_result_of(reader, &node_id, &blob));
        let writer = &NodeWriter {
            owner: if engine_row {
                OwnerStamp::Never
            } else {
                writer.owner
            },
            ..*writer
        };
        let changed = stamp_properties(&mut map, writer, principal, false);
        if changed {
            let stamped = rmp_serde::to_vec_named(&map).map_err(|error| error.to_string())?;
            staged.put_node(node_id, stamped);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn add(props: Value) -> Method {
        Method::AddNode {
            node_id: "n".into(),
            properties_msgpack: rmp_serde::to_vec_named(&props).unwrap(),
        }
    }

    fn props_of(method: &Method) -> serde_json::Map<String, Value> {
        let Method::AddNode {
            properties_msgpack, ..
        } = method
        else {
            panic!("not a node write");
        };
        medulla_types::msgpack::decode_property_object(properties_msgpack)
            .unwrap()
            .into_iter()
            .collect()
    }

    #[cfg(feature = "security")]
    const WRITER: NodeWriter<'static> = NodeWriter {
        principal: Some("principal:sha256:abc"),
        tenant: "carrier-tenant:t1",
        owner: OwnerStamp::Always,
    };

    /// Verifies MEDULLA-IDENTITY-R727.1: a new node of a verified writer carries the writer's
    /// tenant and owner, and a value the writer already named is kept.
    // spec: MEDULLA-IDENTITY-R727.1
    #[cfg(feature = "security")]
    #[test]
    fn a_new_node_is_stamped_with_the_writers_tenant_and_owner() {
        let out = stamp_all(vec![add(json!({"type": "Doc"}))], &WRITER);
        let props = props_of(&out[0]);
        assert_eq!(props[NODE_TENANT_PROPERTY], "carrier-tenant:t1");
        assert_eq!(props[RLS_OWNER_ID_KEY], "principal:sha256:abc");
        let kept = stamp_all(
            vec![add(json!({"tenant": "acme", "_owner_id": "agent-1"}))],
            &WRITER,
        );
        let props = props_of(&kept[0]);
        assert_eq!(props[NODE_TENANT_PROPERTY], "acme");
        assert_eq!(props[RLS_OWNER_ID_KEY], "agent-1");
    }

    /// Verifies MEDULLA-IDENTITY-R727.1: an engine-internal write, which has no verified
    /// principal, belongs to no tenant and is not stamped.
    // spec: MEDULLA-IDENTITY-R727.1
    #[test]
    fn an_engine_internal_write_is_not_stamped() {
        let internal = NodeWriter {
            principal: None,
            tenant: "carrier-tenant:t1",
            owner: OwnerStamp::Always,
        };
        let out = stamp_all(vec![add(json!({"type": "Doc"}))], &internal);
        assert!(!props_of(&out[0]).contains_key(NODE_TENANT_PROPERTY));
    }

    /// Verifies MEDULLA-IDENTITY-R727.1: a `System` write is stamped with its tenant and no
    /// owner, and the compiler does not add one to a node the gateway already stamped.
    // spec: MEDULLA-IDENTITY-R727.1
    #[cfg(feature = "security")]
    #[test]
    fn a_system_write_gets_no_owner_and_the_compiler_leaves_it_so() {
        let system = NodeWriter {
            owner: OwnerStamp::Never,
            ..WRITER
        };
        let out = stamp_all(vec![add(json!({"type": "Doc"}))], &system);
        let props = props_of(&out[0]);
        assert_eq!(props[NODE_TENANT_PROPERTY], "carrier-tenant:t1");
        assert!(!props.contains_key(RLS_OWNER_ID_KEY));
        let compiled = stamp_all(
            out,
            &NodeWriter {
                owner: OwnerStamp::WithTenant,
                ..WRITER
            },
        );
        assert!(!props_of(&compiled[0]).contains_key(RLS_OWNER_ID_KEY));
    }

    /// Verifies MEDULLA-IDENTITY-R760.6: a `BatchUpdate` create carries the writer's tenant
    /// and owner — the op list travels as one msgpack blob in the graph-ops wire contract the
    /// apply layer's `decode_batch_operations` reads, and the stamp decodes, stamps the
    /// creates, and re-encodes it, leaving the non-create ops untouched.
    // spec: MEDULLA-IDENTITY-R760.6
    #[cfg(feature = "security")]
    #[test]
    fn a_batch_update_create_is_stamped_with_the_writers_tenant_and_owner() {
        let operations = vec![
            json!({"op": "upsert_node", "id": "n", "properties": {"type": "Doc"}}),
            json!({"op": "add_node", "id": "m", "properties": {"type": "Doc"}}),
            json!({"op": "remove_node", "id": "n"}),
            json!({
                "op": "add_edge",
                "source": "n",
                "target": "m",
                "properties": {"since": "now"},
            }),
        ];
        let out = stamp_one(
            Method::BatchUpdate {
                operations_msgpack: rmp_serde::to_vec_named(&operations).unwrap(),
            },
            &WRITER,
        );
        let Method::BatchUpdate { operations_msgpack } = out else {
            panic!("not a BatchUpdate");
        };
        let stamped: Vec<Value> = rmp_serde::from_slice(&operations_msgpack).unwrap();
        assert_eq!(
            stamped[0]["properties"][NODE_TENANT_PROPERTY].as_str(),
            Some("carrier-tenant:t1")
        );
        assert_eq!(
            stamped[0]["properties"][RLS_OWNER_ID_KEY].as_str(),
            Some("principal:sha256:abc")
        );
        assert_eq!(
            stamped[1]["properties"][RLS_OWNER_ID_KEY].as_str(),
            Some("principal:sha256:abc")
        );
        // The non-create ops survive the round trip untouched.
        assert_eq!(stamped[2], operations[2]);
        assert_eq!(stamped[3], operations[3]);
    }

    /// Verifies MEDULLA-IDENTITY-R760.6: a `BatchUpdate` create that names the writer's own
    /// tenant and owner keeps them, and one that names no properties at all is given the
    /// stamped object the apply layer would otherwise merge as empty.
    // spec: MEDULLA-IDENTITY-R760.6
    #[cfg(feature = "security")]
    #[test]
    fn a_batch_update_create_keeps_its_own_stamps_and_gains_the_absent_ones() {
        let operations = vec![
            json!({
                "op": "upsert_node",
                "id": "named",
                "properties": {
                    "type": "Doc",
                    "tenant": "carrier-tenant:t1",
                    "_owner_id": "principal:sha256:abc",
                },
            }),
            json!({"op": "add_node", "id": "bare"}),
        ];
        let out = stamp_one(
            Method::BatchUpdate {
                operations_msgpack: rmp_serde::to_vec_named(&operations).unwrap(),
            },
            &WRITER,
        );
        let Method::BatchUpdate { operations_msgpack } = out else {
            panic!("not a BatchUpdate");
        };
        let stamped: Vec<Value> = rmp_serde::from_slice(&operations_msgpack).unwrap();
        assert_eq!(stamped[0]["properties"], operations[0]["properties"]);
        assert_eq!(
            stamped[1]["properties"][NODE_TENANT_PROPERTY].as_str(),
            Some("carrier-tenant:t1")
        );
        assert_eq!(
            stamped[1]["properties"][RLS_OWNER_ID_KEY].as_str(),
            Some("principal:sha256:abc")
        );
    }

    /// Verifies MEDULLA-IDENTITY-R760.6: a `BatchUpdate` blob the stamp cannot decode, or
    /// one whose creates name their own stamps, keeps its exact bytes — the batch is only
    /// re-encoded when a stamp was injected.
    // spec: MEDULLA-IDENTITY-R760.6
    #[cfg(feature = "security")]
    #[test]
    fn a_batch_update_the_stamp_does_not_change_keeps_its_bytes() {
        let untouched = Method::BatchUpdate {
            operations_msgpack: vec![0x2a, 0xff, 0xfe, 0x9c],
        };
        let out = stamp_one(untouched, &WRITER);
        let Method::BatchUpdate { operations_msgpack } = out else {
            panic!("not a BatchUpdate");
        };
        assert_eq!(operations_msgpack, vec![0x2a, 0xff, 0xfe, 0x9c]);

        let operations = vec![json!({
            "op": "remove_node",
            "id": "n",
        })];
        let blob = rmp_serde::to_vec_named(&operations).unwrap();
        let out = stamp_one(
            Method::BatchUpdate {
                operations_msgpack: blob.clone(),
            },
            &WRITER,
        );
        let Method::BatchUpdate { operations_msgpack } = out else {
            panic!("not a BatchUpdate");
        };
        assert_eq!(operations_msgpack, blob);
    }

    /// Verifies MEDULLA-IDENTITY-R760.6 (amendment 2026-12-17): the create-aware stamp
    /// names the writer as owner only on what the write creates — an upsert onto a node
    /// the graph already holds keeps the stored owner (no `_owner_id` injected), a true
    /// create is stamped, and the tenant stamp is unconditional on both.
    // spec: MEDULLA-IDENTITY-R760.6
    #[cfg(feature = "security")]
    #[test]
    fn a_create_aware_stamp_keeps_an_existing_rows_owner_and_stamps_a_create() {
        let held = |id: &str| id == "held";
        let operations = vec![
            json!({"op": "upsert_node", "id": "held", "properties": {"type": "Doc"}}),
            json!({"op": "add_node", "id": "fresh", "properties": {"type": "Doc"}}),
        ];
        let out = stamp_one_create_aware(
            Method::BatchUpdate {
                operations_msgpack: rmp_serde::to_vec_named(&operations).unwrap(),
            },
            &WRITER,
            &held,
        );
        let Method::BatchUpdate { operations_msgpack } = out else {
            panic!("not a BatchUpdate");
        };
        let stamped: Vec<Value> = rmp_serde::from_slice(&operations_msgpack).unwrap();
        assert_eq!(
            stamped[0]["properties"][NODE_TENANT_PROPERTY].as_str(),
            Some("carrier-tenant:t1")
        );
        assert!(
            stamped[0]["properties"][RLS_OWNER_ID_KEY].is_null(),
            "the merge onto the held row must keep its stored owner"
        );
        assert_eq!(
            stamped[1]["properties"][RLS_OWNER_ID_KEY].as_str(),
            Some("principal:sha256:abc")
        );
        // The single-node shapes honour the same probe: a held id is not re-owned.
        let single =
            stamp_one_create_aware(add(json!({"type": "Doc"})), &WRITER, &|id: &str| id == "n");
        let props = props_of(&single);
        assert_eq!(props[NODE_TENANT_PROPERTY], "carrier-tenant:t1");
        assert!(!props.contains_key(RLS_OWNER_ID_KEY));
    }

    /// Verifies MEDULLA-IDENTITY-R760.6 (amendment 2026-12-17): the create-aware probe
    /// answers "held by someone else", so a writer re-saving its OWN row is still named
    /// its owner (a replace that carries no owner key must not drop the row's access),
    /// while a row another principal owns, or an unowned one, is held.
    // spec: MEDULLA-IDENTITY-R760.6
    #[cfg(feature = "security")]
    #[test]
    fn a_row_owned_by_the_writer_is_not_held_by_someone_else() {
        let row = rmp_serde::to_vec_named(&json!({"_owner_id": "principal:sha256:abc"})).unwrap();
        assert!(row_owned_by(&row, "principal:sha256:abc"));
        assert!(!row_owned_by(&row, "principal:sha256:other"));
        let unowned = rmp_serde::to_vec_named(&json!({"type": "Doc"})).unwrap();
        assert!(!row_owned_by(&unowned, "principal:sha256:abc"));
        // The writer's own row (probe false) is re-stamped with its owner on a replace.
        let own = stamp_one_create_aware(add(json!({"type": "Doc"})), &WRITER, &|_: &str| false);
        assert_eq!(props_of(&own)[RLS_OWNER_ID_KEY], "principal:sha256:abc");
    }

    #[cfg(feature = "security")]
    fn blob(value: Value) -> Vec<u8> {
        rmp_serde::to_vec_named(&value).unwrap()
    }

    #[cfg(feature = "security")]
    fn props_of_core(
        staged: &medulla_graph_core::graph::GraphCore,
        node_id: &str,
    ) -> serde_json::Map<String, Value> {
        medulla_types::msgpack::decode_property_object(
            &staged.get_node_properties(node_id).expect("node exists"),
        )
        .unwrap()
        .into_iter()
        .collect()
    }

    /// Verifies MEDULLA-IDENTITY-R760.6: the staged stamp covers exactly the nodes the write
    /// creates — a base node is never retro-stamped, a node the writer already named keeps
    /// its own values, and an unstamped create gets the writer's.
    // spec: MEDULLA-IDENTITY-R760.6
    #[cfg(feature = "security")]
    #[test]
    fn staged_created_nodes_are_stamp_and_base_nodes_are_never_retro_stamped() {
        let base = medulla_graph_core::graph::GraphCore::new();
        base.add_node("base".into(), blob(json!({"type": "Doc", "text": "base"})));
        let staged =
            medulla_graph_core::graph::GraphCore::from_snapshot(base.snapshot(), base.version())
                .unwrap();
        staged.add_node("fresh".into(), blob(json!({"type": "Doc"})));
        staged.add_node("memory-quota:t1".into(), blob(json!({"bytes": 1})));
        // The writer's OWN tenant and owner: a created node that names them keeps
        // them (a foreign one is refused, as the test below verifies).
        staged.add_node(
            "named".into(),
            blob(json!({
                "type": "Doc",
                "tenant": "carrier-tenant:t1",
                "_owner_id": "principal:sha256:abc",
            })),
        );
        let base_ids: std::collections::HashSet<String> = base.node_ids().into_iter().collect();
        stamp_staged_nodes(
            &staged,
            &base_ids,
            &NodeWriter {
                owner: OwnerStamp::WithTenant,
                ..WRITER
            },
        )
        .unwrap();
        let fresh = props_of_core(&staged, "fresh");
        assert_eq!(fresh[NODE_TENANT_PROPERTY], "carrier-tenant:t1");
        assert_eq!(fresh[RLS_OWNER_ID_KEY], "principal:sha256:abc");
        // The counter of a tenant belongs to none of its agents.
        let counter = props_of_core(&staged, "memory-quota:t1");
        assert_eq!(counter[NODE_TENANT_PROPERTY], "carrier-tenant:t1");
        assert!(!counter.contains_key(RLS_OWNER_ID_KEY));
        let named = props_of_core(&staged, "named");
        assert_eq!(named[NODE_TENANT_PROPERTY], "carrier-tenant:t1");
        assert_eq!(named[RLS_OWNER_ID_KEY], "principal:sha256:abc");
        let untouched = props_of_core(&staged, "base");
        assert!(!untouched.contains_key(NODE_TENANT_PROPERTY));
        assert!(!untouched.contains_key(RLS_OWNER_ID_KEY));
    }

    /// Verifies MEDULLA-IDENTITY-R760.6: a staged create naming a foreign owner or tenant is
    /// refused, and a node created and removed inside the same batch is absent from the
    /// staged image, so it is never stamped. An engine-internal write passes through.
    // spec: MEDULLA-IDENTITY-R760.6
    #[cfg(feature = "security")]
    #[test]
    fn staged_writes_refuse_foreign_stamps_and_skip_what_the_batch_removed() {
        let staged = medulla_graph_core::graph::GraphCore::new();
        staged.add_node(
            "foreign-owner".into(),
            blob(json!({"type": "Doc", "_owner_id": "agent-1"})),
        );
        let error = stamp_staged_nodes(
            &staged,
            &std::collections::HashSet::new(),
            &NodeWriter {
                owner: OwnerStamp::WithTenant,
                ..WRITER
            },
        )
        .unwrap_err();
        assert!(error.starts_with("ACCESS_DENIED"), "{error}");

        let staged = medulla_graph_core::graph::GraphCore::new();
        staged.add_node(
            "foreign-tenant".into(),
            blob(json!({"type": "Doc", "tenant": "tenant-other"})),
        );
        let error = stamp_staged_nodes(
            &staged,
            &std::collections::HashSet::new(),
            &NodeWriter {
                owner: OwnerStamp::WithTenant,
                ..WRITER
            },
        )
        .unwrap_err();
        assert!(error.starts_with("ACCESS_DENIED"), "{error}");

        let staged = medulla_graph_core::graph::GraphCore::new();
        staged.add_node("ephemeral".into(), blob(json!({"type": "Doc"})));
        staged.remove_node("ephemeral".into());
        stamp_staged_nodes(
            &staged,
            &std::collections::HashSet::new(),
            &NodeWriter {
                owner: OwnerStamp::WithTenant,
                ..WRITER
            },
        )
        .unwrap();
        assert!(staged.get_node_properties("ephemeral").is_none());

        let staged = medulla_graph_core::graph::GraphCore::new();
        staged.add_node("fresh".into(), blob(json!({"type": "Doc"})));
        stamp_staged_nodes(
            &staged,
            &std::collections::HashSet::new(),
            &NodeWriter {
                principal: None,
                ..WRITER
            },
        )
        .unwrap();
        assert!(!props_of_core(&staged, "fresh").contains_key(NODE_TENANT_PROPERTY));
    }
}
