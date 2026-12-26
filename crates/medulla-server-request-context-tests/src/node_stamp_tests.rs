//! White-box tests of `medulla_server_request_context::mutation_batch::node_stamp`.

#[cfg(feature = "security")]
use medulla_graph_row_rules::rls::RLS_OWNER_ID_KEY;
use medulla_protocol_types::protocol::Method;
use medulla_server_request_context::mutation_batch::node_stamp::*;
use medulla_types::tenant_identity::NODE_TENANT_PROPERTY;
use serde_json::Value;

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
