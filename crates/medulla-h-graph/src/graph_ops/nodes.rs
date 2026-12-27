use super::*;

use medulla_h_graph_ops::graph_ops::ops_context::GraphOpsContext;
use medulla_server_api_knob_config::{read_scope::UnitReads, row_sight::RowReads};

/// Intelligent overload backstop for the `GetNodes` full-graph dump
/// (CONCEPT:MEDULLA-KG.ingest.resets-socket-so-assimilation). Given the graph's node `count` and the configured `cap`,
/// returns `Some(error_message)` when the dump would exceed the cap (so the
/// handler can refuse with a typed `RESULT_TOO_LARGE` error instead of building
/// a gigabyte-scale frame that resets the client connection), or `None` when the
/// dump is within bounds and safe to materialize. The cap is always positive in
/// served state and cannot be disabled. Pure + side-effect-free so the threshold
/// logic is unit-tested directly, independent of process-global env.
fn oversize_dump_error(count: usize, cap: usize) -> Option<String> {
    if count > cap {
        Some(format!(
            "RESULT_TOO_LARGE: GetNodes would return {count} nodes (> cap {cap}); \
             the full-graph dump is refused to protect the connection. Use a \
             bounded query instead (get_nodes_by_label(label, limit) or \
             paginate), or raise MEDULLA_MAX_RESPONSE_NODES."
        ))
    } else {
        None
    }
}

/// `GetNodePropertiesBatch`: `[id, properties | nil]` in input order, each row as
/// [`handle_get_node_properties`] answers it. A knowledge unit out of the caller's scope is
/// `nil` like an absent row, so one of them does not refuse the others.
pub(super) fn handle_get_node_properties_batch(
    req_id: u64,
    core: &Arc<GraphCore>,
    read_authority: &GraphReadAuthority,
    node_ids: &[String],
) -> Response {
    if node_ids.len() > MAX_BATCH_IDS {
        return Response::err(
            req_id,
            format!(
                "batch too large: {} ids (max {})",
                node_ids.len(),
                MAX_BATCH_IDS
            ),
        );
    }
    let rows = RowReads::new(core, read_authority);
    let units = UnitReads::new(&rows);
    let mut out: Vec<(String, Option<medulla_types::types::PropertyBlob>)> =
        Vec::with_capacity(node_ids.len());
    for id in node_ids {
        let props = match core.get_node_properties_checked(id) {
            Ok(props) => props
                .and_then(|props| rows.readable(id, props))
                .filter(|props| units.check(id, props).is_ok()),
            Err(error) => return durable_read_unavailable(req_id, &error),
        };
        out.push((id.clone(), props.map(medulla_types::types::PropertyBlob)));
    }
    Response::ok(
        req_id,
        ResultPayload::of_ref::<
            medulla_protocol_types_result_contract::result_contract::graph::GetNodePropertiesBatch,
        >(&out),
    )
}

/// `HasNodesBatch`: pure extract-method from `try_handle`'s match arm,
/// byte-identical behaviour, no signature change.
fn handle_has_nodes_batch(req_id: u64, core: &Arc<GraphCore>, node_ids: &[String]) -> Response {
    if node_ids.len() > MAX_BATCH_IDS {
        return Response::err(
            req_id,
            format!(
                "batch too large: {} ids (max {})",
                node_ids.len(),
                MAX_BATCH_IDS
            ),
        );
    }
    let g = &**core;
    let out: Vec<bool> = node_ids.iter().map(|id| g.has_node(id)).collect();
    Response::ok(
        req_id,
        ResultPayload::of_ref::<
            medulla_protocol_types_result_contract::result_contract::graph::HasNodesBatch,
        >(&out),
    )
}

/// The readable nodes of `core` grouped by the connector that stamped them (`source_system`) and
/// by class (`type`). A node with neither counts only in the total. Each group list is ordered
/// by count descending, then by name ascending.
fn node_count_by_source(core: &GraphCore) -> medulla_types::types::NodeCountBySourceResult {
    use medulla_types::types::{ClassNodeCount, NodeCountBySourceResult, SourceNodeCount};
    use std::collections::BTreeMap;
    let mut sources: BTreeMap<String, u64> = BTreeMap::new();
    let mut classes: BTreeMap<String, u64> = BTreeMap::new();
    for id in core.node_ids() {
        let Some(properties) = core
            .get_node_properties(&id)
            .and_then(|blob| medulla_types::msgpack::decode_property_object(&blob).ok())
        else {
            continue;
        };
        let text = |key: &str| {
            properties
                .get(key)
                .and_then(serde_json::Value::as_str)
                .filter(|value| !value.is_empty())
                .map(str::to_string)
        };
        if let Some(source) = text("source_system") {
            *sources.entry(source).or_default() += 1;
        }
        if let Some(class) = text("type") {
            *classes.entry(class).or_default() += 1;
        }
    }
    // BTreeMap order is name ascending; a stable sort by count descending keeps it within ties.
    let mut by_source: Vec<SourceNodeCount> = sources
        .into_iter()
        .map(|(source, node_count)| SourceNodeCount { source, node_count })
        .collect();
    by_source.sort_by_key(|entry| std::cmp::Reverse(entry.node_count));
    let mut by_class: Vec<ClassNodeCount> = classes
        .into_iter()
        .map(|(class, node_count)| ClassNodeCount { class, node_count })
        .collect();
    by_class.sort_by_key(|entry| std::cmp::Reverse(entry.node_count));
    NodeCountBySourceResult {
        node_count: core.node_count() as u64,
        by_source,
        by_class,
    }
}

/// `GetNodeProperties`: the stored row as the caller sees it (MEDULLA-IDENTITY-R944).
///
/// The row and the right to read it are judged on the same bytes, read once from the graph
/// itself: no copy of the graph is made for one row. A hidden row answers exactly like an absent
/// one (MEDULLA-DURABLE-KERNEL-R086.5), and a fault of the durable tier answers
/// `DURABLE_READ_UNAVAILABLE`, never an empty result (MEDULLA-DURABLE-KERNEL-R086.3).
pub(super) fn handle_get_node_properties(
    req_id: u64,
    core: &Arc<GraphCore>,
    read_authority: &GraphReadAuthority,
    node_id: &str,
) -> Response {
    let rows = RowReads::new(core, read_authority);
    let props = match core.get_node_properties_checked(node_id) {
        Ok(props) => props.and_then(|props| rows.readable(node_id, props)),
        Err(error) => return durable_read_unavailable(req_id, &error),
    };
    // MEDULLA-IDENTITY-R023.4: a unit another principal keeps to itself is absent above, like
    // every row the caller may not see. Of the units it may see, a superseded version refuses
    // with the unit id only.
    if let Some(blob) = props.as_ref() {
        if let Err(refusal) = UnitReads::new(&rows).check(node_id, blob) {
            return Response::err(req_id, refusal.to_string());
        }
    }
    Response::ok(
        req_id,
        ResultPayload::of_encoded_or_null::<
            medulla_protocol_types_result_contract::result_contract::graph::GetNodeProperties,
        >(props),
    )
}

/// Typed refusal for a durable read-through fault (MEDULLA-DURABLE-KERNEL-R086.3).
fn durable_read_unavailable(
    req_id: u64,
    error: &medulla_graph_durable_tier::read_through::ReadThroughError,
) -> Response {
    tracing::warn!(
        node_id = %error.node_id,
        reason = %error.reason,
        "durable read-through unavailable"
    );
    Response::err(
        req_id,
        medulla_types_contract::storage_faults::unread_row_refusal(&error.reason),
    )
}

/// Route gateway-owned node creation and removal operations.
pub(super) async fn try_handle_node_gateway_writes(
    ctx: GraphOpsContext<'_>,
    method: Method,
) -> ControlFlow<Response, Method> {
    let _ = ctx;
    match method {
        Method::AddNode { .. } => unreachable!(
            "AddNode is mutation::GATEWAY_ROUTED; dispatch_graph_op must route it \
                 through try_handle_gateway before it ever reaches this terminal handler"
        ),
        Method::CreateNodeIfAbsent { .. } => unreachable!(
            "CreateNodeIfAbsent is mutation::GATEWAY_ROUTED; dispatch_graph_op must route it \
                 through try_handle_gateway before it ever reaches this terminal handler"
        ),
        Method::RemoveNode { .. } => unreachable!(
            "RemoveNode is mutation::GATEWAY_ROUTED; dispatch_graph_op must route it \
                 through try_handle_gateway before it ever reaches this terminal handler"
        ),
        other => ControlFlow::Continue(other),
    }
}

/// Handle point and paginated node reads.
pub(super) async fn try_handle_node_reads(
    ctx: GraphOpsContext<'_>,
    method: Method,
) -> ControlFlow<Response, Method> {
    let GraphOpsContext {
        state: ctx_state,
        req_id,
        read_authority,
        core,
        raw_core,
        ..
    } = ctx;
    ControlFlow::Break(match method {
        Method::HasNode { node_id } => {
            let g = core;
            Response::ok(req_id, ResultPayload::Bool(g.has_node(&node_id)))
        }
        Method::GetNodes => {
            let g = core;
            // Intelligent overload backstop (CONCEPT:MEDULLA-KG.ingest.resets-socket-so-assimilation): a `GetNodes` is an
            // UNBOUNDED full-graph dump. On a large graph (e.g. `__commons__` with
            // 166K+ nodes carrying 1024-dim embeddings) materializing every node's
            // properties into ONE response frame is a gigabyte-scale payload that
            // overruns/resets the client connection. Check the cheap topology count
            // BEFORE building the Vec, and return a typed, catchable error instead of
            // the pathological frame. The bounded reads (`GetNodesByLabel`, per-id)
            // are intentionally unaffected.
            let cap = ctx_state.read().await.max_response_nodes;
            if let Some(msg) = oversize_dump_error(g.node_count(), cap) {
                return ControlFlow::Break(Response::err(req_id, msg));
            }
            let nodes: Vec<(String, serde_json::Value)> = g
                .get_nodes()
                .into_iter()
                .map(|(k, p)| {
                    let val = medulla_types::msgpack::decode_property_value(&p)
                        .unwrap_or(serde_json::json!({}));
                    (k, val)
                })
                .collect();
            Response::ok(req_id, ResultPayload::NodeList(nodes))
        }
        Method::GetNodesByLabel {
            label,
            after,
            limit,
        } => {
            let g = core;
            let nodes: Vec<(String, serde_json::Value)> = g
                .get_nodes_by_label_page(&label, after.as_deref(), limit)
                .into_iter()
                .map(|(k, p)| {
                    let val = medulla_types::msgpack::decode_property_value(&p)
                        .unwrap_or(serde_json::json!({}));
                    (k, val)
                })
                .collect();
            Response::ok(req_id, ResultPayload::NodeList(nodes))
        }
        // MEDULLA-DURABLE-KERNEL-R095.1001: the agent bus roster read.
        Method::BusRoster { tenant, now_ms } => {
            medulla_h_graph_gateway::graph_ops::bus::roster(req_id, core, &tenant, now_ms)
        }
        Method::ReadMemorySnapshot {
            doc_id,
            revision,
            owner,
        } => medulla_h_graph_gateway::graph_ops::memory_snapshot::read(
            req_id,
            core,
            raw_core,
            read_authority,
            (&doc_id, owner.as_deref()),
            revision,
        ),
        Method::ListMemorySnapshots {
            prefix,
            limit,
            cursor,
        } => {
            let secret = ctx.state.read().await.auth_secret.clone();
            let scope = medulla_h_graph_gateway::graph_ops::memory_snapshot::ListScope {
                secret: &secret,
                authority: read_authority,
                graph_name: ctx.graph_name,
                now_s: medulla_h_graph_gateway::graph_ops::memory_snapshot::now_s(),
            };
            medulla_h_graph_gateway::graph_ops::memory_snapshot::list(
                req_id,
                core,
                &scope,
                &prefix,
                limit,
                cursor.as_deref(),
            )
        }
        // CompareAndSetNodeFields/ClaimNext (CONCEPT:MEDULLA-P0-2 bypass guard, L11):
        // GATEWAY_ROUTED — see the AddNode/RemoveNode comment above.
        other => return ControlFlow::Continue(other),
    })
}

/// Route gateway-owned node coordination operations.
pub(super) async fn try_handle_node_gateway_claims(
    ctx: GraphOpsContext<'_>,
    method: Method,
) -> ControlFlow<Response, Method> {
    let _ = ctx;
    match method {
        Method::CompareAndSetNodeFields { .. } => unreachable!(
            "CompareAndSetNodeFields is mutation::GATEWAY_ROUTED; dispatch_graph_op must \
                 route it through try_handle_gateway before it ever reaches this terminal handler"
        ),
        Method::Batch { .. } => unreachable!(
            "Batch is mutation::GATEWAY_ROUTED; dispatch_graph_op must route it \
             through the gateway"
        ),
        Method::ClaimNext { .. } => unreachable!(
            "ClaimNext is mutation::GATEWAY_ROUTED; dispatch_graph_op must route it \
                 through try_handle_gateway before it ever reaches this terminal handler"
        ),
        // ── Message broker admin + data (CONCEPT:MEDULLA-KG.compute.message-broker-exchanges) ─────────────────
        // Built on the KG-2.303 queue: exchanges/bindings are nodes on this target
        // graph; publish routes + enqueues; consume/ack REUSE ClaimNext + CAS above.
        // Same handler home + precedent as ClaimNext. Gated `broker`; a slim build
        // drops the variants (they fall to the catch-all "not available").
        // Broker/stream admin+data family (CONCEPT:MEDULLA-P0-2 bypass guard, L11):
        // GATEWAY_ROUTED — see the AddNode/RemoveNode comment above. `StreamRead`/
        // `StreamCommittedOffset` are pure reads (not in GATEWAY_ROUTED) and keep
        // their normal arms below.
        other => ControlFlow::Continue(other),
    }
}

/// Handle batched and indexed node reads.
pub(super) async fn try_handle_node_batch(
    ctx: GraphOpsContext<'_>,
    method: Method,
) -> ControlFlow<Response, Method> {
    let GraphOpsContext { req_id, core, .. } = ctx;
    ControlFlow::Break(match method {
        Method::HasNodesBatch { node_ids } => handle_has_nodes_batch(req_id, core, &node_ids),
        Method::NodeCount => {
            let g = core;
            Response::ok(req_id, ResultPayload::Count(g.node_count() as u64))
        }
        // MEDULLA-FEDERATED-QUERY-R755, R755.1: the same projected core as `NodeCount`, so the
        // counts cover only nodes the caller may read.
        Method::NodeCountBySource => Response::ok(
            req_id,
            ResultPayload::of::<
                medulla_protocol_types_result_contract::result_contract::graph::NodeCountBySource,
            >(node_count_by_source(core)),
        ),
        Method::NodeIds => {
            let g = core;
            Response::ok(req_id, ResultPayload::Ids(g.node_ids()))
        }
        Method::MatchOntologyTerms { query } => {
            // CONCEPT:MEDULLA-ORCH.routing.lexical-capability-escalation — lexical capability gate; cached aho-corasick scan.
            let g = core;
            Response::ok(
                req_id,
                ResultPayload::of::<
                    medulla_protocol_types_result_contract::result_contract::compute::MatchOntologyTerms,
                >(g.match_ontology_terms(&query)),
            )
        }
        // AddEmbedding (CONCEPT:MEDULLA-P0-2 bypass guard, L11): GATEWAY_ROUTED — see
        // the AddNode/RemoveNode comment above.
        other => return ControlFlow::Continue(other),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn under_cap_returns_no_error_so_data_is_served() {
        // A graph at or below the cap is dumped normally — the guard is inert.
        assert_eq!(oversize_dump_error(0, 50_000), None);
        assert_eq!(oversize_dump_error(1, 50_000), None);
        assert_eq!(oversize_dump_error(49_999, 50_000), None);
        // Exactly at the cap is allowed (the guard fires only when EXCEEDED).
        assert_eq!(oversize_dump_error(50_000, 50_000), None);
    }

    #[test]
    fn over_cap_returns_typed_error_not_a_giant_payload() {
        // The pathological full-graph dump (e.g. 166K __commons__ nodes with
        // 1024-dim embeddings) is refused with a clean, catchable error rather
        // than serialized into one gigabyte-scale frame that resets the client.
        let err = oversize_dump_error(166_000, 50_000)
            .expect("over-cap dump must produce an error, not the data");
        assert!(err.starts_with("RESULT_TOO_LARGE"), "got: {err}");
        // The message must steer the caller to the bounded alternative.
        assert!(err.contains("get_nodes_by_label"), "got: {err}");
        assert!(
            err.contains("166000") && err.contains("50000"),
            "got: {err}"
        );
    }

    #[test]
    fn zero_cap_fails_safe() {
        assert!(oversize_dump_error(1, 0).is_some());
    }

    /// A graph with every kind of row the read rules know: owners, sharing, tenants and their
    /// links, markings, source access with groups, stewardship and knowledge units.
    #[cfg(feature = "security")]
    fn graph_of_every_rule() -> Arc<GraphCore> {
        use serde_json::json;
        let core = Arc::new(GraphCore::new());
        let put = |id: String, row: serde_json::Value| {
            core.add_node(id, rmp_serde::to_vec_named(&row).unwrap());
        };
        let owners = [
            json!({}),
            json!({"_owner_id": "alice"}),
            json!({"_owner_id": "bob", "_shared_scope": "private"}),
            json!({"_owner": "bob", "_visibility": "public"}),
            json!({"_owner_id": "bob", "_shared_scope": "private", "_grants": ["alice"]}),
        ];
        let tenants = [
            json!({}),
            json!({"tenant": "acme"}),
            json!({"tenant": "parent"}),
            json!({"tenant": "elsewhere"}),
        ];
        let markings = [
            json!({}),
            json!({"_markings": ["secret"]}),
            json!({"source_access_markings": "no list"}),
        ];
        let sources = [
            json!({}),
            json!({"source_access_public": true}),
            json!({"source_access_public": false, "source_access_read_roles": ["group:g"],
                   "_brought_in_by": "etl"}),
            json!({"source_access_public": false, "source_access_read_roles": ["group:g"],
                   "_brought_in_by": "another"}),
            json!({"source_access_public": true, "source_classification": "confidential",
                   "acl_synced_at_ms": 1}),
        ];
        let kinds = [
            json!({"type": "Doc"}),
            json!({"node_type": "KnowledgeUnit", "owner": "principal:alice",
                   "owner_tenant": "acme", "version": 1, "share_scope": "private"}),
            json!({"node_type": "KnowledgeUnit", "owner": "principal:bob",
                   "owner_tenant": "acme", "version": 1, "share_scope": "tenant"}),
        ];
        let (markings, sources, kinds) = (&markings, &sources, &kinds);
        let rows = owners.iter().flat_map(|owner| {
            tenants.iter().flat_map(move |tenant| {
                markings.iter().flat_map(move |marking| {
                    sources.iter().flat_map(move |source| {
                        kinds
                            .iter()
                            .map(move |kind| [owner, tenant, marking, source, kind])
                    })
                })
            })
        });
        for (count, parts) in rows.enumerate() {
            let mut row = serde_json::Map::new();
            for part in parts {
                row.extend(part.as_object().unwrap().clone());
            }
            put(format!("row-{count:04}"), row.into());
        }
        for (id, tenant, parent) in [
            ("link-a", "acme", "parent"),
            ("link-b", "acme", "elsewhere"),
        ] {
            put(
                id.into(),
                json!({"node_type": "TenantParent", "tenant": tenant, "parent": parent,
                       "shared": true}),
            );
        }
        // A unit with a newer version, for the readers of each tenant.
        for tenant in ["acme", "parent"] {
            for version in 1..=2_u64 {
                let mut unit = json!({"_owner": "bob", "_visibility": "public",
                    "node_type": "KnowledgeUnit", "owner": "principal:bob",
                    "owner_tenant": tenant, "version": version, "share_scope": "tenant"});
                if version == 2 {
                    unit["supersedes"] = json!(format!("unit-{tenant}-1"));
                }
                put(format!("unit-{tenant}-{version}"), unit);
            }
        }
        put(
            "source_group:g".into(),
            json!({"group_id": "g", "members": ["alice"], "_brought_in_by": "etl"}),
        );
        for id in ["row-0100", "row-0400"] {
            put(
                format!("steward-{id}"),
                json!({"type": "cat:StewardshipAssignment", "scope_kind": "asset",
                       "scope_id": id, "role": "steward", "principal": "bob"}),
            );
        }
        core.mark_dirty();
        core
    }

    /// Verifies MEDULLA-IDENTITY-R760.7: every row read by its id answers what the copy of the
    /// graph made for the same reader answers, and no copy is made for it.
    // spec: MEDULLA-IDENTITY-R760.7
    #[cfg(feature = "security")]
    #[test]
    fn a_row_read_by_its_id_answers_what_the_readers_copy_answers() {
        use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;
        use medulla_server_api_knob_config::read_scope::{scan_units, ReadCaller};
        let core = graph_of_every_rule();
        let isolation = medulla_server_auth::access::two_agent_isolation();
        let mut ids = core.node_ids();
        ids.push("absent".into());
        for (agent, tenant) in [("alice", "acme"), ("bob", "acme"), ("alice", "parent")] {
            let context = VerifiedRequestContext::verified_for_test_in_tenant(agent, tenant);
            let reader = || {
                let reader = GraphReadAuthority::from_verified(&context, &isolation).unwrap();
                reader.attach_source(&core);
                reader
            };
            let copy = reader().project_core(&core);
            let units = scan_units(
                &copy.analysis_snapshot(),
                &ReadCaller::from_authority(Some(&reader()), ""),
            );
            let copies = core.whole_copies();
            let mut kinds = [0; 4];
            let expected: Vec<_> = ids
                .iter()
                .map(|id| {
                    let row = copy.get_node_properties(id);
                    let refused = units.hidden.contains(id);
                    let redacted = row
                        .as_ref()
                        .is_some_and(|row| row.windows(9).any(|part| part == b"_redacted"));
                    kinds[match (&row, refused, redacted) {
                        (None, ..) => 0,
                        (_, true, _) => 1,
                        (_, _, true) => 2,
                        _ => 3,
                    }] += 1;
                    (row, refused)
                })
                .collect();
            assert!(kinds.iter().all(|count| *count > 0), "{agent}: {kinds:?}");
            for (id, (row, refused)) in ids.iter().zip(&expected) {
                let answer = handle_get_node_properties(1, &core, &reader(), id);
                if *refused {
                    assert_eq!(
                        answer.refusal_text(),
                        Some(format!("UNIT_OUT_OF_SCOPE: {id}"))
                    );
                    continue;
                }
                assert_eq!(answer.error, None, "{agent} {id}");
                match (row, answer.result) {
                    (Some(row), Some(ResultPayload::Raw(read))) => assert_eq!(&read, row),
                    (None, Some(ResultPayload::Json(serde_json::Value::Null))) => {}
                    (row, read) => panic!("{agent} {id}: {row:?} {read:?}"),
                }
            }
            let answer = handle_get_node_properties_batch(2, &core, &reader(), &ids);
            let Some(ResultPayload::Raw(bytes)) = answer.result else {
                panic!("{:?}", answer.error)
            };
            let rows: Vec<(String, Option<medulla_types::types::PropertyBlob>)> =
                rmp_serde::from_slice(&bytes).unwrap();
            for ((id, read), (row, refused)) in rows.iter().zip(&expected) {
                let row = row.as_ref().filter(|_| !refused);
                assert_eq!(read.as_ref().map(|blob| &blob.0), row, "{agent} {id}");
            }
            assert_eq!(
                core.whole_copies(),
                copies,
                "{agent}: a read copied the graph"
            );
        }
    }

    #[cfg(feature = "security")]
    #[test]
    fn evicted_point_read_stays_graph_scoped_and_rechecks_row_visibility() {
        #[derive(Debug)]
        struct FixedReadThrough(Vec<u8>);

        impl medulla_graph_durable_tier::read_through::ReadThrough for FixedReadThrough {
            fn read_node_blob(
                &self,
                node_id: &str,
            ) -> medulla_graph_durable_tier::read_through::NodeReadOutcome {
                medulla_graph_durable_tier::read_through::NodeReadOutcome::from_option(
                    (node_id == "shared-node").then(|| self.0.clone()),
                )
            }
        }

        fn blob(owner: &str, visibility: Option<&str>, marker: &str) -> Vec<u8> {
            let mut properties = serde_json::Map::new();
            if let Some(visibility) = visibility {
                properties.insert("_owner".into(), serde_json::json!(owner));
                properties.insert("_visibility".into(), serde_json::json!(visibility));
            } else {
                properties.insert("_owner_id".into(), serde_json::json!(owner));
            }
            properties.insert("marker".into(), serde_json::json!(marker));
            rmp_serde::to_vec_named(&serde_json::Value::Object(properties)).unwrap()
        }

        fn cold_graph(properties: Vec<u8>) -> Arc<GraphCore> {
            let core = Arc::new(GraphCore::new());
            core.set_read_through(Arc::new(FixedReadThrough(properties)));
            core
        }

        let isolation = medulla_server_auth::access::two_agent_isolation();
        let context =
            medulla_server_api_knob_config::authority_context::VerifiedRequestContext::verified_for_test(
                "alice",
            );
        let authority = GraphReadAuthority::from_verified(&context, &isolation).unwrap();

        // A cache miss for the same ID must resolve through each graph's own
        // read-through authority, never another graph's durable row.
        for (owner, marker) in [("store-a", "graph-a"), ("store-b", "graph-b")] {
            let properties = blob(owner, None, marker);
            let core = cold_graph(properties.clone());
            let response = handle_get_node_properties(7, &core, &authority, "shared-node");
            assert_eq!(response.error, None);
            assert!(
                matches!(response.result, Some(ResultPayload::Raw(bytes)) if bytes == properties)
            );
        }

        // A row read from the durable tier is judged by the verified actor's row policy too;
        // a private row owned by another actor is indistinguishable from absence.
        let hidden = blob("bob", Some("private"), "bob-private");
        let core = cold_graph(hidden);
        let response = handle_get_node_properties(8, &core, &authority, "shared-node");
        assert_eq!(response.error, None);
        assert!(matches!(
            response.result,
            Some(ResultPayload::Json(serde_json::Value::Null))
        ));
    }
}
