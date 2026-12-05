//! The write-time identity stamp of a new node (MEDULLA-IDENTITY-R727.1).
//!
//! `compile_methods` calls [`stamp_all`] on the whole write set. A node a verified writer
//! creates carries the tenant it belongs to ([`NODE_TENANT_PROPERTY`]) and the owner the row
//! rules read, so the tenant's own readers see it and another tenant's readers do not. The
//! stamp is one function at the one compile chokepoint: no writer stamps it for itself, and a
//! writer that already named a tenant or an owner keeps its value (refusing a foreign one is a
//! check of its own, not this stamp).

use medulla_graph_core::rls::{RLS_OWNER_ID_KEY, RLS_OWNER_KEY};
use medulla_protocol_types::protocol::Method;
use medulla_query_types::wire::BatchOperation;
use medulla_types::tenant_identity::NODE_TENANT_PROPERTY;
use serde_json::Value;

/// When the stamp names the writer as the owner of a node it creates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OwnerStamp {
    /// Whenever the node names no owner: a verified writer that is not `System`.
    Always,
    /// Only on a node that carries no tenant stamp yet: the batch compiler, which sees every
    /// write set, including one the gateway already judged. A `System` write the gateway left
    /// ownerless carries its tenant, so it stays ownerless here and System-only to read.
    WithTenant,
    /// Never: a `System` writer is not a per-agent owner (BUG-193), its nodes stay ownerless
    /// and only the tenant is stamped.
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

/// The stamped blob, or `None` when it needs no stamp (both keys are already present) or does
/// not decode as a property map (an undecodable blob is refused elsewhere, never masked here).
fn stamped(blob: &[u8], writer: &NodeWriter<'_>, principal: &str) -> Option<Vec<u8>> {
    let mut map: std::collections::BTreeMap<String, Value> =
        medulla_types::msgpack::decode_property_object(blob)
            .ok()?
            .into_iter()
            .collect();
    let mut changed = false;
    let had_tenant = map.contains_key(NODE_TENANT_PROPERTY);
    if !had_tenant {
        map.insert(
            NODE_TENANT_PROPERTY.to_owned(),
            Value::String(writer.tenant.to_owned()),
        );
        changed = true;
    }
    let owns = match writer.owner {
        OwnerStamp::Always => true,
        OwnerStamp::WithTenant => !had_tenant,
        OwnerStamp::Never => false,
    };
    if owns && !map.contains_key(RLS_OWNER_KEY) && !map.contains_key(RLS_OWNER_ID_KEY) {
        map.insert(
            RLS_OWNER_ID_KEY.to_owned(),
            Value::String(principal.to_owned()),
        );
        changed = true;
    }
    changed
        .then(|| rmp_serde::to_vec_named(&map).ok())
        .flatten()
}

fn stamp_blob(blob: &mut Vec<u8>, writer: &NodeWriter<'_>, principal: &str) {
    if let Some(stamped) = stamped(blob, writer, principal) {
        *blob = stamped;
    }
}

/// Stamp the nodes one method creates.
fn stamp_method(method: &mut Method, writer: &NodeWriter<'_>, principal: &str) {
    match method {
        Method::AddNode {
            properties_msgpack, ..
        }
        | Method::CreateNodeIfAbsent {
            properties_msgpack, ..
        } => stamp_blob(properties_msgpack, writer, principal),
        Method::Batch { operations } => {
            for operation in operations {
                if let BatchOperation::CreateNodeIfAbsent {
                    properties_msgpack, ..
                } = operation
                {
                    stamp_blob(properties_msgpack, writer, principal);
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
        stamp_method(&mut method, writer, principal);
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

    const WRITER: NodeWriter<'static> = NodeWriter {
        principal: Some("principal:sha256:abc"),
        tenant: "carrier-tenant:t1",
        owner: OwnerStamp::Always,
    };

    /// Verifies MEDULLA-IDENTITY-R727.1: a new node of a verified writer carries the writer's
    /// tenant and owner, and a value the writer already named is kept.
    // spec: MEDULLA-IDENTITY-R727.1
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
}
