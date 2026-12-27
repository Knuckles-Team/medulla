//! White-box tests of `medulla_server_api_knob_config::caller_rows`.

use medulla_catalog_source_types::stewardship::ASSIGNMENT_LABEL;
use medulla_graph_core::graph::{edge_endpoint_not_found, GraphCore};
use medulla_isolation::isolation::IsolationLayer;
use medulla_kernel::kernel::dispatch_support::MarkedRowWork;
use medulla_protocol_types::protocol::Method;
use medulla_query_types::wire::BatchOperation;
use medulla_server_api_knob_config::caller_rows::test_access::*;
use medulla_server_api_knob_config::caller_rows::*;
use medulla_server_api_knob_config::carrier::GraphReadAuthority;
use medulla_server_api_knob_config::mutation_batch::identity_metadata;
use medulla_server_api_knob_config::violation_rows::ViolationLog;
use medulla_types::tenant_identity::NODE_TENANT_PROPERTY;
use serde_json::Value;
use std::collections::HashSet;
use std::sync::Arc;

#[cfg(feature = "security")]
mod tests {
    use super::*;
    use medulla_identity_core_types::acl::{AgentIdentity, AgentRole};
    use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;
    use serde_json::json;

    fn blob(row: Value) -> Vec<u8> {
        rmp_serde::to_vec_named(&row).unwrap()
    }

    /// An owner that writes its row anew stays its owner. Whoever else writes it, and whoever
    /// takes only the owner away, gets the row as written, and the row rule judges that.
    // spec: MEDULLA-IDENTITY-R760.4
    #[test]
    fn a_row_written_anew_by_its_owner_keeps_its_owner_and_its_readers() {
        let stored = blob(
            json!({"_owner_id": "alice", "tenant": "acme", "text": "old",
            "_shared_scope": "private"}),
        );
        let written = |row: Value, agent: &str| {
            let kept = keep_own_stamps(&stored, blob(row), agent).unwrap();
            Value::Object(decode(&kept).unwrap())
        };
        assert_eq!(
            written(json!({"text": "new"}), "alice"),
            json!({"_owner_id": "alice", "tenant": "acme", "text": "new",
                "_shared_scope": "private"})
        );
        // What the owner says about the readers counts as it says it.
        assert_eq!(
            written(json!({"text": "new", "_shared_scope": "commons"}), "alice"),
            json!({"_owner_id": "alice", "tenant": "acme", "text": "new",
                "_shared_scope": "commons"})
        );
        for (row, agent) in [
            (json!({"text": "new"}), "bob"),
            (json!({"text": "new", "tenant": "acme"}), "alice"),
            (json!({"text": "new", "_owner_id": "bob"}), "alice"),
            (json!({"text": "new", "_owner": "bob"}), "alice"),
        ] {
            assert_eq!(written(row.clone(), agent), row, "{agent}");
        }
        let without_tenant = blob(json!({"_owner_id": "alice", "text": "old"}));
        let row = blob(json!({"text": "new"}));
        assert_eq!(
            keep_own_stamps(&without_tenant, row.clone(), "alice"),
            Ok(row)
        );
    }

    fn row(core: &GraphCore, id: &str) -> Value {
        medulla_types::msgpack::decode_property_value(&core.get_node_properties(id).unwrap())
            .unwrap()
    }

    fn authority(agent: &str) -> GraphReadAuthority {
        let mut isolation = IsolationLayer::new();
        for agent_id in ["alice", "bob"] {
            isolation.register_agent(AgentIdentity {
                agent_id: agent_id.to_string(),
                role: AgentRole::Agent,
                teams: Vec::new(),
                roles: Vec::new(),
            });
        }
        GraphReadAuthority::from_verified(
            &VerifiedRequestContext::verified_for_test(agent),
            &isolation,
        )
        .unwrap()
    }

    /// `private` is read by alice only, `shared` by every reader; alice owns both.
    fn image() -> Arc<GraphCore> {
        let core = GraphCore::new();
        core.add_node(
            "private".into(),
            blob(json!({"_owner_id": "alice", "_shared_scope": "private", "text": "one"})),
        );
        core.add_node(
            "shared".into(),
            blob(json!({"_owner_id": "alice", "text": "two"})),
        );
        Arc::new(core)
    }

    /// [`image`] where alice lets bob change `shared` as well.
    fn image_to_write() -> Arc<GraphCore> {
        let core = image();
        core.add_node(
            "shared".into(),
            blob(
                json!({"_owner_id": "alice", "text": "two", "_grants": ["bob"],
                "_grant_rights": {"bob": "write"}}),
            ),
        );
        core
    }

    /// The answer to a change of a row that is shared for reading.
    fn read_only(id: &str) -> String {
        format!("ACCESS_DENIED: the row '{id}' is shared with you for reading")
    }

    fn open<'a>(
        authority: &'a GraphReadAuthority,
        owner: Option<&'a str>,
        core: &Arc<GraphCore>,
    ) -> CallerRows<'a> {
        let caller = StatementCaller::of(Some(authority), core, "g", owner).unwrap();
        CallerRows::open(caller, AccessKeys::Held, core, Arc::clone(core)).unwrap()
    }

    /// What a write tells of another row is what its writer reads of it as a person.
    // spec: MEDULLA-IDENTITY-R944
    #[test]
    fn a_writer_is_told_of_the_rows_it_reads_and_of_no_other() {
        let core = image();
        let mark = |scope: &str| {
            blob(json!({"_owner_id": "alice", "_shared_scope": scope, "_markings": ["secret"]}))
        };
        core.add_node("marked".into(), mark("org"));
        core.add_node(
            "sourced".into(),
            blob(
                json!({"_shared_scope": "org", "source_access_public": false,
                "source_access_read_roles": ["nobody"]}),
            ),
        );
        core.add_node(
            "record".into(),
            blob(json!({"_engine_record": true, "text": "kept"})),
        );
        let told = |agent: &str| {
            let authority = authority(agent);
            let writer = authority.row_writer().unwrap();
            ["private", "shared", "marked", "sourced", "record", "absent"]
                .map(|id| writer.may_be_told_of(&core, id))
        };
        assert_eq!(told("alice"), [true, true, false, false, false, false]);
        assert_eq!(told("bob"), [false, true, false, false, false, false]);
    }

    /// A result that outlives its request holds nothing of a marked row, for the holder of the
    /// marking either; the request itself reads it.
    // spec: MEDULLA-IDENTITY-R944
    #[test]
    fn a_closed_authority_reads_no_marked_row_for_a_holder_either() {
        let core = image();
        core.add_node(
            "marked".into(),
            blob(json!({"_owner_id": "alice", "_markings": ["secret"], "text": "three"})),
        );
        let mut isolation = IsolationLayer::new();
        isolation.register_agent(AgentIdentity {
            agent_id: "alice".to_string(),
            role: AgentRole::Agent,
            teams: Vec::new(),
            roles: Vec::new(),
        });
        let holder = || {
            let context = VerifiedRequestContext::verified_for_test_with_scopes(
                "alice",
                "tenant-test",
                &["*", "marking:secret"],
            );
            GraphReadAuthority::from_verified(&context, &isolation).unwrap()
        };
        let text = |core: &GraphCore, id: &str| row(core, id).get("text").cloned();
        let open = holder().project_core(&core);
        assert_eq!(text(&open, "marked"), Some(json!("three")));
        // That the row is there is no secret; what it holds is.
        let closed = holder().closed().project_core(&core);
        assert_eq!(text(&closed, "marked"), None);
        assert_eq!(text(&closed, "private"), Some(json!("one")));
    }

    // spec: MEDULLA-IDENTITY-R760.9
    #[test]
    fn a_statement_runs_on_the_rows_its_caller_may_read() {
        let (alice, bob, core) = (authority("alice"), authority("bob"), image());
        assert!(open(&alice, None, &core).core().has_node("private"));
        let rows = open(&bob, None, &core);
        assert!(!rows.core().has_node("private"));
        assert!(rows.core().has_node("shared"));
        // Settling a statement that changed nothing leaves every row in place.
        assert!(rows.settle().unwrap().has_node("private"));
        let refusal = StatementCaller::of(None, &core, "g", None).err().unwrap();
        assert!(refusal.starts_with("ACCESS_DENIED"), "{refusal}");
    }

    // spec: MEDULLA-IDENTITY-R760.9
    #[cfg(feature = "security")]
    #[test]
    fn a_stored_query_call_holds_the_results_kept_for_its_reader_only() {
        let bob = authority("bob");
        let reader = bob.result_reader();
        let own = format!("{RESULT_ID_PREFIX}q:1:{reader}:args");
        let other = format!(
            "{RESULT_ID_PREFIX}q:1:{}:args",
            authority("eve").result_reader()
        );
        let planted = format!("{RESULT_ID_PREFIX}q:2:{reader}:args");
        let image = image();
        image.add_node(own.clone(), blob(json!({"tenant": "acme", "n": 1})));
        image.add_node(other.clone(), blob(json!({"tenant": "acme", "n": 1})));
        image.add_node(
            planted.clone(),
            blob(json!({"tenant": "acme", "_owner_id": "eve"})),
        );
        let open = |results_of: Option<String>| {
            CallerRows::open_with_results(
                StatementCaller::Verified {
                    authority: &bob,
                    graph: "g",
                    graph_owner: None,
                },
                AccessKeys::Judged,
                &image,
                Arc::new(GraphCore::from_snapshot(image.snapshot(), image.version()).unwrap()),
                results_of,
            )
            .unwrap()
        };
        assert!(!open(None).core().has_node(&own));
        let call = open(Some(reader));
        assert!(call.core().has_node(&own));
        assert!(!call.core().has_node(&other) && !call.core().has_node(&planted));
        call.core()
            .add_node(own.clone(), blob(json!({"tenant": "acme", "n": 2})));
        assert_eq!(row(&call.settle().unwrap(), &own)["n"], 2);
    }

    #[test]
    fn a_change_of_an_unreadable_row_answers_like_an_absent_one() {
        let (bob, core) = (authority("bob"), image());
        let rows = open(&bob, None, &core);
        rows.core()
            .add_node("private".into(), blob(json!({"text": "changed"})));
        assert_eq!(rows.settle().err().unwrap(), absent("private"));
        assert_eq!(row(&core, "private")["text"], "one");
    }

    // spec: MEDULLA-UNIFIED-DATA-PLANE-R794.1
    #[test]
    fn a_guard_record_joins_the_log_the_statement_does_not_see() {
        use medulla_server_api_knob_config::violation_rows::{records, LABEL};
        let (bob, core) = (authority("bob"), image());
        let record = |text: &str| blob(json!({"type": LABEL, "message": text}));
        ViolationLog::append(&[&*core], vec![record("old")]).apply(&core);
        let id = records(&core)[0].0.clone();

        // The guard numbers its record on the rows the statement sees, which hold no log.
        let rows = open(&bob, None, &core);
        assert!(!rows.core().has_node(&id));
        ViolationLog::append(&[&**rows.core()], vec![record("new")]).apply(rows.core());
        let settled = rows.settle().unwrap();
        let log = records(&settled);
        assert_eq!(log.len(), 2);
        assert_eq!(row(&settled, &log[0].0)["message"], "old");
        assert_eq!(row(&settled, &log[1].0)["message"], "new");

        // A caller writes no such row itself.
        let forged = Method::AddNode {
            node_id: "__icv_violation__:00000000000000000009".into(),
            properties_msgpack: record("forged"),
        };
        let writer = bob.row_writer().unwrap();
        assert!(writer.refuse(&core, &forged).is_err());
    }

    // spec: MEDULLA-IDENTITY-R760.9
    #[test]
    fn an_edge_needs_the_right_to_read_both_ends() {
        let (bob, core) = (authority("bob"), image_to_write());
        core.add_edge("shared".into(), "private".into(), blob(json!({})))
            .unwrap();
        let writer = bob.row_writer().unwrap();
        let add = |source: &str, target: &str| Method::AddEdge {
            source_id: source.into(),
            target_id: target.into(),
            properties_msgpack: blob(json!({})),
        };
        assert_eq!(
            writer.refuse(&core, &add("shared", "private")).unwrap_err(),
            edge_endpoint_not_found("Target", "private")
        );
        // The links of a row that is only read are not changed, and the answer is the same
        // whether or not the other end is there.
        let only_read = image();
        for target in ["private", "none"] {
            assert_eq!(
                writer.refuse(&only_read, &add("shared", target)),
                Err(read_only("shared"))
            );
        }
        // A missing end is refused by the write itself.
        writer.refuse(&core, &add("shared", "none")).unwrap();
        let remove = Method::RemoveEdge {
            source_id: "shared".into(),
            target_id: "private".into(),
            relationship: None,
        };
        let Method::RemoveEdge { target_id, .. } =
            writer.with_readable_ends(&core, remove.clone()).unwrap()
        else {
            panic!("a removal stays a removal");
        };
        assert!(!core.has_node(&target_id));
        let alice = authority("alice");
        let kept = alice.row_writer().unwrap();
        assert!(matches!(
            kept.with_readable_ends(&core, remove).unwrap(),
            Method::RemoveEdge { target_id, .. } if target_id == "private"
        ));
    }

    // spec: MEDULLA-IDENTITY-R760.9
    #[test]
    fn a_missing_id_passes_the_rules_of_the_id_it_stands_for() {
        let core = GraphCore::new();
        for id in ["n", "node", "a-longer-id", "\u{e9}\u{e9}\u{e9}"] {
            core.add_node(id.into(), Vec::new());
            let first = missing_id(&core, id);
            core.add_node(first.clone(), Vec::new());
            let second = missing_id(&core, id);
            assert!(!core.has_node(&second) && first != second);
            assert!(second.len() <= id.len().max(2), "{second}");
            assert!(!second.chars().any(char::is_control));
        }
    }

    // spec: MEDULLA-IDENTITY-R760.9
    #[test]
    fn an_envelope_edge_with_an_unreadable_end_names_the_id_the_caller_sent() {
        let (bob, core) = (authority("bob"), image());
        let mut ends = ReplacedEnds::default();
        let add = Method::AddEdge {
            source_id: "shared".into(),
            target_id: "private".into(),
            properties_msgpack: Vec::new(),
        };
        let writer = bob.row_writer().unwrap();
        let Method::AddEdge {
            source_id,
            target_id,
            ..
        } = writer
            .with_readable_envelope_ends(&core, add, &mut ends)
            .unwrap()
        else {
            panic!("a new edge stays a new edge");
        };
        assert_eq!(source_id, "shared");
        assert!(!core.has_node(&target_id));
        assert_eq!(ends.restore(&format!("'{target_id}' x")), "'private' x");
    }

    // spec: MEDULLA-IDENTITY-R760.9
    #[test]
    fn every_replaced_id_is_named_again_as_it_was_sent() {
        let core = GraphCore::new();
        let mut ends = ReplacedEnds::default();
        let sent: Vec<String> = (0..12).map(|number| format!("row-{number:02}")).collect();
        let missing: Vec<String> = sent
            .iter()
            .map(|id| ends.stand_in(&core, id.clone()))
            .collect();
        assert_eq!(missing.iter().collect::<HashSet<_>>().len(), sent.len());
        assert_eq!(ends.stand_in(&core, sent[3].clone()), missing[3]);
        assert_eq!(
            ends.sent().collect::<Vec<_>>(),
            sent.iter().collect::<Vec<_>>()
        );
        assert_eq!(ends.restore(&missing.join(" ")), sent.join(" "));
        // Another graph of the transaction holds a node under the first id.
        let other = GraphCore::new();
        other.add_node(missing[3].clone(), Vec::new());
        let second = ends.stand_in(&other, sent[3].clone());
        assert!(!other.has_node(&second) && !missing.contains(&second));
        let both = format!("{} {second}", missing[3]);
        assert_eq!(ends.restore(&both), format!("{0} {0}", sent[3]));
        let stored = rmp_serde::to_vec_named(&ends).unwrap();
        let read: ReplacedEnds = rmp_serde::from_slice(&stored).unwrap();
        assert_eq!(read.restore(&missing[11]), sent[11]);
    }

    // spec: MEDULLA-IDENTITY-R760.9
    #[test]
    fn a_link_to_an_unreadable_row_leaves_that_row_as_it_is() {
        let (bob, core) = (authority("bob"), image_to_write());
        let before = row(&core, "private");
        let link = open(&bob, None, &core);
        link.core().add_node("private".into(), Vec::new());
        link.core()
            .add_edge("shared".into(), "private".into(), blob(json!({})))
            .unwrap();
        assert_eq!(link.settle().err().unwrap(), absent("private"));
        let rows = open(&bob, None, &core);
        rows.core().add_node("private".into(), Vec::new());
        rows.core()
            .add_node("mine".into(), blob(json!({"text": "b"})));
        let settled = rows.settle().unwrap();
        assert_eq!(row(&settled, "private"), before);
        assert!(settled.has_node("mine"));
    }

    // spec: MEDULLA-IDENTITY-R760.9
    #[test]
    fn a_statement_without_words_for_the_access_keys_keeps_them() {
        let (alice, core) = (authority("alice"), image());
        let rows = open(&alice, None, &core);
        rows.core()
            .add_node("private".into(), blob(json!({"text": "changed"})));
        assert_eq!(
            row(&rows.settle().unwrap(), "private"),
            json!({"_owner_id": "alice", "_shared_scope": "private", "text": "changed"})
        );
    }

    // spec: MEDULLA-IDENTITY-R760.9
    #[test]
    fn a_clear_takes_the_owner_of_the_graph_when_others_hold_rows() {
        let (bob, core) = (authority("bob"), image());
        let refusal = open(&bob, None, &core).clear().unwrap_err();
        assert!(refusal.starts_with("ACCESS_DENIED"), "{refusal}");
        assert!(core.has_node("private") && core.has_node("shared"));

        let rows = open(&bob, Some("bob"), &core);
        rows.clear().unwrap();
        rows.core()
            .add_node("private".into(), blob(json!({"text": "new"})));
        let settled = rows.settle().unwrap();
        assert!(!settled.has_node("shared"));
        // The id keeps its ownership and access keys, and none of its content.
        assert_eq!(
            row(&settled, "private"),
            json!({"_owner_id": "alice", "_shared_scope": "private", "text": "new"})
        );
    }

    /// A served media row holds sealed bytes, which say nothing about whose they are.
    // spec: MEDULLA-IDENTITY-R760.5
    #[test]
    fn a_clear_counts_a_row_it_can_not_decode_as_a_row_of_others() {
        let bob = authority("bob");
        let core = Arc::new(GraphCore::new());
        core.add_node("own".into(), blob(json!({"_owner_id": "bob"})));
        assert!(open(&bob, None, &core).admit_clear().is_ok());
        core.add_node(
            "__eg_internal_served_media_1".into(),
            vec![0xc1, 0x00, 0xff, 0x7f],
        );
        let refusal = open(&bob, None, &core).admit_clear().unwrap_err();
        assert!(refusal.starts_with("ACCESS_DENIED"), "{refusal}");
    }

    // spec: MEDULLA-IDENTITY-R760.5
    #[test]
    fn nobody_stores_a_row_that_is_no_property_map() {
        let mut layer = IsolationLayer::new();
        layer.register_agent(AgentIdentity {
            agent_id: "root".into(),
            role: AgentRole::System,
            teams: Vec::new(),
            roles: Vec::new(),
        });
        let root = RowWriter {
            isolation: &layer,
            agent: "root",
            principal: None,
            tenant: "t",
            scopes: &[],
            in_agent_run: false,
            reader: &medulla_graph_core::rls::Reader::Person,
        };
        let bob = authority("bob");
        for writer in [root, bob.row_writer().unwrap()] {
            for id in ["new", "shared"] {
                let put = |properties_msgpack: Vec<u8>| {
                    let row = Method::AddNode {
                        node_id: id.into(),
                        properties_msgpack,
                    };
                    writer.refuse_changed_rows(&image(), &[row], EngineRows::Nothing)
                };
                let refused = put(vec![0xc1, 0x00]).unwrap_err();
                assert!(refused.ends_with("are not a property map"), "{refused}");
                let root = writer.agent == "root";
                assert_eq!(put(blob(json!({"_owner_id": "alice"}))).is_ok(), root);
                assert_eq!(
                    put(blob(json!({"_owner_id": "bob"}))).is_ok(),
                    root || id == "new"
                );
            }
        }
    }

    // spec: MEDULLA-IDENTITY-R760.46
    #[test]
    fn a_granted_right_deletes_no_rows_of_others() {
        let alice = authority("alice");
        let writer = alice.row_writer().unwrap();
        let core = medulla_graph_core::graph::GraphCore::new();
        core.add_node("own".into(), blob(json!({"_owner_id": "alice"})));
        assert_eq!(writer.admit_delete(&core, "g", Some("bob")), Ok(()));
        core.add_node("other".into(), blob(json!({"_owner_id": "bob"})));
        let refused = writer.admit_delete(&core, "g", Some("bob")).unwrap_err();
        assert!(refused.starts_with("ACCESS_DENIED"), "{refused}");
        assert!(!refused.contains("other'") && !refused.contains("bob"));
        assert_eq!(writer.admit_delete(&core, "g", Some("alice")), Ok(()));
    }

    // spec: MEDULLA-IDENTITY-R944
    #[test]
    fn nobody_clears_a_graph_with_a_marking_the_writer_lacks() {
        let alice = authority("alice");
        let writer = alice.row_writer().unwrap();
        let holder = RowWriter {
            scopes: &["marking:secret".to_string()],
            ..writer
        };
        let core = image();
        let judge = |writer: &RowWriter<'_>| {
            [
                writer.admit_clear(&core, "g", Some("alice")),
                writer.refuse(&core, &Method::ClearGraph),
            ]
        };
        assert_eq!(judge(&writer), [Ok(()), Ok(())]);
        core.add_node(
            "marked".into(),
            blob(json!({"_owner_id": "alice", "_markings": ["secret"]})),
        );
        for refused in judge(&writer) {
            let refused = refused.unwrap_err();
            assert!(refused.starts_with("ACCESS_DENIED"), "{refused}");
            assert!(!refused.contains("marked'") && !refused.contains("secret"));
            assert_eq!(writer.admit_delete(&core, "g", Some("alice")), Err(refused));
        }
        assert_eq!(judge(&holder), [Ok(()), Ok(())]);
        assert_eq!(holder.admit_delete(&core, "g", Some("alice")), Ok(()));
        let mut layer = IsolationLayer::new();
        layer.register_agent(AgentIdentity {
            agent_id: "root".into(),
            role: AgentRole::System,
            teams: Vec::new(),
            roles: Vec::new(),
        });
        let root = RowWriter {
            isolation: &layer,
            agent: "root",
            principal: None,
            tenant: "t",
            scopes: &[],
            in_agent_run: false,
            reader: &medulla_graph_core::rls::Reader::Person,
        };
        assert!(root.admit_clear(&core, "g", None).is_err());
        assert_eq!(root.admit_delete(&core, "g", None), Ok(()));
    }

    /// What a change request says of its subject, its reviewers and its decision is written by the
    /// stewardship alone; its owner writes the rest of the row and removes it.
    // spec: MEDULLA-TYPED-PACKS-R802.10
    #[tokio::test]
    async fn a_change_request_changes_through_a_review_alone() {
        use medulla_kernel::kernel::dispatch_support::with_marked_row_work;
        let request = |state: &str| {
            json!({"type": "cat:CatalogChangeRequest", "request_id": "request", "state": state,
                   "reviewers": ["bob"], "_owner_id": "bob"})
        };
        let core = image();
        core.add_node("request".into(), blob(request("open")));
        core.add_node(
            "half".into(),
            blob(json!({"request_id": "half", "_owner_id": "bob"})),
        );
        let add = |id: &str, row: Value| Method::AddNode {
            node_id: id.into(),
            properties_msgpack: blob(row),
        };
        let set = |id: &str, updates: Value| Method::CompareAndSetNodeFields {
            node_id: id.into(),
            conditions_msgpack: blob(json!({})),
            updates_msgpack: blob(updates),
        };
        let batch = Method::BatchUpdate {
            operations_msgpack: blob(json!([
                {"op": "upsert_node", "id": "request", "properties": request("approved")},
            ])),
        };
        let bob = authority("bob");
        let bob = bob.row_writer().unwrap();
        let decisions = [
            add("new", request("approved")),
            Method::CreateNodeIfAbsent {
                node_id: "new".into(),
                properties_msgpack: blob(request("approved")),
            },
            add("request", request("approved")),
            set("request", json!({"state": "approved"})),
            set("request", json!({"reviewers": ["bob", "carol"]})),
            set("request", json!({"scopes": [{"asset": "mine"}]})),
            // The label comes last, or leaves first.
            set("half", json!({"type": "cat:CatalogChangeRequest"})),
            set("request", json!({"type": "Note"})),
            batch,
        ];
        for method in &decisions {
            let mut judged = vec![bob.refuse(&core, method)];
            // A staged write arrives as the whole row it leaves.
            if matches!(method, Method::AddNode { .. }) {
                let staged = std::slice::from_ref(method);
                judged.push(bob.refuse_changed_rows(&core, staged, EngineRows::Nothing));
            }
            for refused in judged {
                let refused = refused.expect_err("only a review decides");
                assert!(refused.contains("by the review alone"), "{refused}");
            }
            let reviewed = async { bob.refuse(&core, method) };
            let reviewed = with_marked_row_work(MarkedRowWork::ReviewRecord, reviewed).await;
            assert_eq!(reviewed, Ok(()), "{method:?}");
        }
        assert_eq!(
            bob.refuse(&core, &set("request", json!({"note": "seen"}))),
            Ok(())
        );
        let remove = Method::RemoveNode {
            node_id: "request".into(),
        };
        assert_eq!(bob.refuse(&core, &remove), Ok(()));
    }

    /// A term of the glossary and its history change through the glossary alone; a term that a
    /// source brought, and what else a row says, are written as before.
    // spec: MEDULLA-TYPED-PACKS-R801.9
    #[tokio::test]
    async fn a_reviewed_term_changes_through_the_glossary_alone() {
        use medulla_kernel::kernel::dispatch_support::with_marked_row_work;
        let class = medulla_types::ontology_iri!("catalog#CatalogGlossaryTerm");
        let core = image();
        core.add_node(
            "term".into(),
            blob(json!({"type": class, "record": "{}", "status": "in_review",
                        "definition": "reviewed", "_owner_id": "bob"})),
        );
        core.add_node(
            "imported".into(),
            blob(json!({"type": class, "definition": "theirs", "_owner_id": "bob"})),
        );
        let bob = authority("bob");
        let bob = bob.row_writer().unwrap();
        let set = |id: &str, updates: Value| Method::CompareAndSetNodeFields {
            node_id: id.into(),
            conditions_msgpack: blob(json!({})),
            updates_msgpack: blob(updates),
        };
        let history = Method::AddNode {
            node_id: "glossary_move:t:term:approved".into(),
            properties_msgpack: blob(
                json!({"type": "cat:GlossaryStatusMove", "subject": "term", "to": "approved"}),
            ),
        };
        for method in [
            set("term", json!({"status": "approved"})),
            set("term", json!({"definition": "another"})),
            set("term", json!({"record": "{\"status\":\"approved\"}"})),
            set("imported", json!({"record": "{}"})),
            history,
        ] {
            let refused = bob.refuse(&core, &method).expect_err("only the glossary");
            assert!(refused.contains("by the review alone"), "{refused}");
            let glossary = async { bob.refuse(&core, &method) };
            let glossary = with_marked_row_work(MarkedRowWork::ReviewRecord, glossary).await;
            assert_eq!(glossary, Ok(()), "{method:?}");
        }
        for method in [
            set("term", json!({"description": "a text"})),
            set("imported", json!({"definition": "changed at its source"})),
        ] {
            assert_eq!(bob.refuse(&core, &method), Ok(()), "{method:?}");
        }
    }

    /// What somebody decided, or what a decision was taken from, is written by its operation alone,
    /// on a row of the caller too. A row of a source with the same label, and a rule that is only
    /// proposed, are ordinary rows.
    // spec: MEDULLA-TYPED-PACKS-R802.12
    #[tokio::test]
    async fn a_record_of_a_decision_is_written_by_its_operation_alone() {
        use medulla_kernel::kernel::dispatch_support::with_marked_row_work;
        let approved = json!({"state": "approved", "approver": "alice"});
        let review = MarkedRowWork::ReviewRecord;
        let landing = MarkedRowWork::LandingRecord;
        let kinds = [
            (
                "cat:DescriptionProposal",
                json!({"target": "a", "state": "approved"}),
                ("reviewed_by", json!("alice")),
                review,
            ),
            (
                "cat:Certification",
                json!({"asset": "a", "level": "gold"}),
                ("by", json!("alice")),
                review,
            ),
            (
                "cat:TrustFlag",
                json!({"asset": "a", "flag": "endorsement"}),
                ("principal", json!("alice")),
                review,
            ),
            (
                "CriticalElement",
                json!({"element": "a", "gaps": ""}),
                ("marked_by", json!("alice")),
                review,
            ),
            (
                "QualityRule",
                json!({"rule": "{}", "state": approved}),
                ("consecutive_failures", json!(0)),
                review,
            ),
            (
                "PolicySourceBinding",
                json!({"policy_iri": "p", "source_ref": "s"}),
                ("approver", json!("alice")),
                review,
            ),
            (
                "ProgramRevision",
                json!({"held_out": {}, "program_ref": "p"}),
                ("content_digest", json!("d")),
                review,
            ),
            (
                "SourceConnection",
                json!({"connection_id": "c", "provider": "p"}),
                ("credential_ref", json!("env://X")),
                review,
            ),
            (
                "SourceMapping",
                json!({"connection_id": "c", "mapping": "{}"}),
                ("state", json!("approved")),
                review,
            ),
            (
                "Release",
                json!({"release_seal": "s"}),
                ("version", json!("2")),
                landing,
            ),
            (
                "DeployRecord",
                json!({"deploy_seal": "s"}),
                ("target", json!("t")),
                landing,
            ),
        ];
        let bob = authority("bob");
        let bob = bob.row_writer().unwrap();
        for (label, content, (key, value), work) in kinds {
            let mut row = content;
            row["type"] = json!(label);
            row["_owner_id"] = json!("bob");
            let core = image();
            core.add_node("held".into(), blob(row.clone()));
            let create = Method::AddNode {
                node_id: "new".into(),
                properties_msgpack: blob(row),
            };
            let change = Method::CompareAndSetNodeFields {
                node_id: "held".into(),
                conditions_msgpack: blob(json!({})),
                updates_msgpack: blob(json!({ key: value })),
            };
            for method in [create, change] {
                let refused = bob.refuse(&core, &method).expect_err(label);
                assert!(refused.starts_with("ACCESS_DENIED"), "{label}: {refused}");
                let own = async { bob.refuse(&core, &method) };
                assert_eq!(with_marked_row_work(work, own).await, Ok(()), "{label}");
            }
            let of_a_source = Method::AddNode {
                node_id: "sourced".into(),
                properties_msgpack: blob(json!({"type": label, "title": "theirs"})),
            };
            assert_eq!(bob.refuse(&core, &of_a_source), Ok(()), "{label}");
        }
        let proposed = Method::AddNode {
            node_id: "proposed".into(),
            properties_msgpack: blob(json!({"type": "QualityRule", "rule": "{}",
                "state": {"state": "proposed"}})),
        };
        assert_eq!(bob.refuse(&image(), &proposed), Ok(()));
    }

    /// The domain of a row names who reviews it, so nobody but the owner of the row sets, changes or
    /// ends it, in whatever form the write arrives. The ingest does so for a row it brought in.
    // spec: MEDULLA-TYPED-PACKS-R802.11
    #[tokio::test]
    async fn only_the_owner_of_a_row_puts_it_into_a_domain() {
        use medulla_graph_core::rls::BROUGHT_IN_BY_KEY;
        use medulla_kernel::kernel::dispatch_support::with_marked_row_work;
        let relation = medulla_types::ontology_iri!("catalog#inBusinessDomain").to_string();
        let edge = |relation: &str| blob(json!({ "relationship": relation }));
        let core = image_to_write();
        for domain in ["domain", "other-domain"] {
            core.add_node(domain.into(), blob(json!({"_owner_id": "bob"})));
        }
        core.add_node(
            "brought".into(),
            blob(json!({"_shared_scope": "org", BROUGHT_IN_BY_KEY: "bob"})),
        );
        for source in ["shared", "brought"] {
            core.add_edge(source.into(), "domain".into(), edge(&relation))
                .unwrap();
        }
        let (alice, bob) = (authority("alice"), authority("bob"));
        let (alice, bob) = (alice.row_writer().unwrap(), bob.row_writer().unwrap());
        let link = |source: &str, relation: &str| Method::AddEdge {
            source_id: source.into(),
            target_id: "other-domain".into(),
            properties_msgpack: edge(relation),
        };
        let unlink = |source: &str| Method::RemoveEdge {
            source_id: source.into(),
            target_id: "domain".into(),
            relationship: None,
        };
        let batch = Method::BatchUpdate {
            operations_msgpack: blob(json!([
                {"op": "add_edge", "source": "shared", "target": "other-domain",
                 "properties": {"relationship": relation}},
            ])),
        };
        let judged = |writer: &RowWriter<'_>, method: &Method| {
            [
                writer.refuse(&core, method),
                writer.refuse_changed_rows(
                    &core,
                    std::slice::from_ref(method),
                    EngineRows::Nothing,
                ),
            ]
        };
        for method in [link("shared", &relation), unlink("shared")] {
            for refused in judged(&bob, &method) {
                let refused = refused.unwrap_err();
                assert!(
                    refused.starts_with("ACCESS_DENIED: the business"),
                    "{refused}"
                );
            }
            assert_eq!(judged(&alice, &method), [Ok(()), Ok(())]);
        }
        assert!(bob.refuse(&core, &batch).is_err());
        assert_eq!(alice.refuse(&core, &batch), Ok(()));
        // The owner of the domain does not end what others put into it.
        let remove = Method::RemoveNode {
            node_id: "domain".into(),
        };
        assert!(judged(&bob, &remove).iter().all(Result::is_err));
        // Any other relation of a shared row is written as before.
        let about = link("shared", "about");
        assert_eq!(judged(&bob, &about), [Ok(()), Ok(())]);
        let ingested = async { bob.refuse(&core, &unlink("brought")) };
        let ingested = with_marked_row_work(MarkedRowWork::SourceSync, ingested).await;
        assert_eq!(ingested, Ok(()));
    }

    // spec: MEDULLA-IDENTITY-R944
    #[tokio::test]
    async fn the_stamp_of_a_promoted_claim_adds_markings_and_changes_nothing_else() {
        use medulla_kernel::kernel::dispatch_support::with_marked_row_work;
        let core = image();
        let stored = json!({
            "_owner_id": "alice", "_shared_scope": "private", "text": "one", "_markings": ["a"],
        });
        core.add_node("private".into(), blob(stored.clone()));
        core.add_node(
            "assignment".into(),
            blob(json!({
                "type": ASSIGNMENT_LABEL, "scope_kind": "asset", "scope_id": "private",
                "role": "steward", "principal": "bob",
            })),
        );
        let bob = authority("bob");
        let bob = bob.row_writer().unwrap();
        let judge = |id: &str, stored: &Value, changes: Value| {
            let mut row = stored.clone();
            for (key, value) in changes.as_object().unwrap() {
                row[key] = value.clone();
            }
            let staged = Method::AddNode {
                node_id: id.into(),
                properties_msgpack: blob(row),
            };
            bob.refuse_changed_rows(&core, &[staged], EngineRows::Nothing)
        };
        let marked = json!({"_markings": ["a", "b"]});
        let stamp = || Method::Batch {
            operations: vec![BatchOperation::CompareAndSetNodeFields {
                node_id: "private".into(),
                conditions_msgpack: blob(json!({"_markings": ["a"]})),
                updates_msgpack: blob(marked.clone()),
            }],
        };
        with_marked_row_work(MarkedRowWork::ClaimStamp, async {
            assert_eq!(judge("private", &stored, marked.clone()), Ok(()));
            assert_eq!(bob.refuse(&core, &stamp()), Ok(()));
            let named = bob.with_readable_ends(&core, stamp()).unwrap();
            assert_eq!(format!("{named:?}"), format!("{:?}", stamp()));
            for more in [
                json!({"_markings": ["a", "b"], "text": "changed"}),
                json!({"_markings": ["a", "b"], "_owner_id": "bob"}),
                json!({"_markings": ["a", "b"], "_shared_scope": "org"}),
                json!({"_markings": ["b"]}),
                json!({"_markings": []}),
                json!({"_markings": null}),
                json!({"text": "changed"}),
            ] {
                assert!(judge("private", &stored, more.clone()).is_err(), "{more}");
            }
            // Of an asset it is no steward of and does not see, not even the markings.
            let other = json!({"_owner_id": "alice", "_shared_scope": "private"});
            core.add_node("other".into(), blob(other.clone()));
            assert!(judge("other", &other, json!({"_markings": ["b"]})).is_err());
        })
        .await;
        for work in [MarkedRowWork::SourceSync, MarkedRowWork::OwnerAssignment] {
            with_marked_row_work(work, async {
                assert!(judge("private", &stored, marked.clone()).is_err());
            })
            .await;
        }
        assert!(judge("private", &stored, marked.clone()).is_err());
        assert!(bob.refuse(&core, &stamp()).is_err());
    }

    // spec: MEDULLA-DECISION-ENGINE-R617.10
    #[tokio::test]
    async fn an_operation_on_participants_writes_the_rows_of_the_engine_and_no_other() {
        use medulla_kernel::kernel::dispatch_support::with_marked_row_work;
        let core = image();
        let (participant, thread) = ("urn:medulla:participant:ws:ada", "transcript-thread:t");
        let row = json!({"type": "Participant", "tenant_scope": "t", "json": "{}"});
        core.add_node(participant.into(), blob(row.clone()));
        let mut planted = row.clone();
        planted["_owner_id"] = json!("alice");
        core.add_node("urn:medulla:participant:ws:planted".into(), blob(planted));
        let restricted = json!({"type": "Transcript", "source_access_public": false,
            "source_access_read_roles": ["source:transcript:read"],
            "source_classification": "restricted"});
        core.add_node(thread.into(), blob(restricted.clone()));
        core.add_node("transcript-message:m".into(), blob(restricted));
        let bob = authority("bob");
        let bob = bob.row_writer().unwrap();
        let edge = |source: &str, target: &str| Method::AddEdge {
            source_id: source.into(),
            target_id: target.into(),
            properties_msgpack: blob(json!({"relationship": "hasParticipant"})),
        };
        let replace = |id: &str| Method::AddNode {
            node_id: id.into(),
            properties_msgpack: blob(row.clone()),
        };
        let admits = |method: Method| {
            let Ok(named) = bob.with_readable_ends(&core, method.clone()) else {
                return false;
            };
            format!("{named:?}") == format!("{method:?}") && bob.refuse(&core, &named).is_ok()
        };
        let own = [edge(thread, participant), replace(participant)];
        for method in own.clone() {
            assert!(!admits(method.clone()), "unmarked {method:?}");
        }
        with_marked_row_work(MarkedRowWork::ParticipantRecord, async {
            for method in own {
                assert!(admits(method.clone()), "{method:?}");
            }
            for method in [
                edge(thread, "urn:medulla:participant:ws:planted"),
                edge("transcript-message:m", participant),
                edge(thread, "private"),
                replace("urn:medulla:participant:ws:planted"),
                replace(thread),
                replace("private"),
            ] {
                assert!(!admits(method.clone()), "{method:?}");
            }
        })
        .await;
    }

    // spec: MEDULLA-TYPED-PACKS-R072.102
    #[tokio::test]
    async fn an_operation_of_the_registry_writes_the_fields_of_its_record_and_nothing_else() {
        use medulla_kernel::kernel::dispatch_support::with_marked_row_work;
        let core = image();
        let private = |node_type: &str| json!({"node_type": node_type, "_owner": "alice", "_visibility": "private"});
        core.add_node(
            "fleetobs:t:s:tenant".into(),
            blob(private("ServerDiscovery")),
        );
        core.add_node("srv:s".into(), blob(json!({"node_type": "Server"})));
        core.add_node("srv:note".into(), blob(private("Note")));
        core.add_node("note".into(), blob(private("Server")));
        let mut elsewhere = private("ServerDiscovery");
        elsewhere[NODE_TENANT_PROPERTY] = json!("another");
        core.add_node("fleetobs:other:s:tenant".into(), blob(elsewhere));
        let bob = authority("bob");
        let bob = bob.row_writer().unwrap();
        let write = |id: &str, updates: Value| Method::CompareAndSetNodeFields {
            node_id: id.into(),
            conditions_msgpack: blob(json!({})),
            updates_msgpack: blob(updates),
        };
        let admits = |id: &str, updates: Value| {
            let method = write(id, updates);
            let named = bob.with_readable_ends(&core, method.clone()).unwrap();
            let kept = format!("{named:?}") == format!("{method:?}");
            kept && bob.refuse(&core, &named).is_ok()
        };
        let revision = || json!({"revision": 2, "body": {}});
        let renewal = || json!({"last_heartbeat_ms": 2, "lease_expires_at_ms": 3});
        with_marked_row_work(MarkedRowWork::RegistryRecord, async {
            assert!(admits("fleetobs:t:s:tenant", revision()));
            assert!(admits("srv:s", renewal()));
            for (id, updates) in [
                (
                    "fleetobs:t:s:tenant",
                    json!({"revision": 2, "_owner": "bob"}),
                ),
                ("fleetobs:t:s:tenant", json!({"_visibility": "public"})),
                ("fleetobs:t:s:tenant", json!({"node_type": "Note"})),
                ("fleetobs:other:s:tenant", revision()),
                ("srv:s", json!({"url": "x", "_owner_id": "bob"})),
                ("srv:s", revision()),
                ("srv:s", json!({})),
                ("srv:note", renewal()),
                ("note", renewal()),
                ("private", json!({"text": "changed"})),
            ] {
                assert!(!admits(id, updates.clone()), "{id} {updates}");
            }
            let remove = Method::RemoveNode {
                node_id: "srv:s".into(),
            };
            assert!(bob.refuse(&core, &remove).is_err());
        })
        .await;
        // A method that keeps records of the engine makes no registration either.
        let planted = Method::AddNode {
            node_id: "srv:new".into(),
            properties_msgpack: blob(json!({"node_type": "Server"})),
        };
        let judged = bob.refuse_changed_rows(&core, &[planted], EngineRows::Records);
        assert!(judged.unwrap_err().starts_with("ACCESS_DENIED"));
        for work in [
            MarkedRowWork::ClaimStamp,
            MarkedRowWork::SourceSync,
            MarkedRowWork::OwnerAssignment,
        ] {
            with_marked_row_work(work, async {
                assert!(!admits("fleetobs:t:s:tenant", revision()));
                assert!(!admits("srv:s", renewal()));
            })
            .await;
        }
        assert!(!admits("fleetobs:t:s:tenant", revision()));
        assert!(!admits("srv:s", renewal()));
    }

    // spec: MEDULLA-IDENTITY-R760.5
    #[test]
    fn a_batch_answers_for_a_hidden_row_as_for_a_missing_one() {
        let core = image();
        let batch = |id: &str| Method::Batch {
            operations: vec![
                BatchOperation::GetNodeProperties { node_id: id.into() },
                BatchOperation::Reinforce {
                    node_id: id.into(),
                    now_ms: 1,
                    weight: 1.0,
                },
            ],
        };
        let bob = authority("bob");
        let bob = bob.row_writer().unwrap();
        for (id, seen) in [("private", false), ("shared", true)] {
            let Ok(Method::Batch { operations }) = bob.with_readable_ends(&core, batch(id)) else {
                panic!("a batch stays a batch");
            };
            for operation in &operations {
                let (BatchOperation::GetNodeProperties { node_id }
                | BatchOperation::Reinforce { node_id, .. }) = operation
                else {
                    panic!("{operation:?}");
                };
                assert_eq!(node_id == id, seen, "{operation:?}");
                assert_eq!(core.has_node(node_id), seen, "{operation:?}");
            }
        }
    }

    // spec: MEDULLA-IDENTITY-R760.5
    #[test]
    fn a_claim_passes_over_the_rows_of_others() {
        let core = GraphCore::new();
        for (id, owner, seq) in [("first", "alice", 1), ("second", "bob", 2)] {
            core.add_node(
                id.into(),
                blob(json!({
                    "type": "Job", "status": "pending", "seq": seq,
                    "_owner_id": owner, "_shared_scope": "private",
                })),
            );
        }
        let bob = authority("bob");
        let hidden = bob.row_writer().unwrap().unclaimable(&core, "Job", true);
        assert_eq!(hidden, ["first"]);
        core.withhold_from_claims(hidden);
        let claimed = json!({"status": "claimed"});
        let claim = || core.claim_next_fields("Job", claimed.as_object().unwrap());
        assert_eq!(claim().unwrap().0, "second");
        assert!(claim().is_none());
        assert_eq!(row(&core, "first")["status"], "pending");
    }

    // spec: MEDULLA-IDENTITY-R760.5
    #[test]
    fn a_staged_difference_changes_no_row_its_writer_cannot_read() {
        let core = image_to_write();
        core.add_node("engine".into(), blob(json!({"type": "Queue", "next": 1})));
        let bob = authority("bob");
        let bob = bob.row_writer().unwrap();
        let put = |id: &str| Method::AddNode {
            node_id: id.into(),
            properties_msgpack: blob(json!({"text": "taken"})),
        };
        let embed = Method::AddEmbedding {
            node_id: "private".into(),
            embedding: vec![0.5],
        };
        let remove = Method::RemoveNode {
            node_id: "private".into(),
        };
        let refused = Err(absent("private"));
        for change in [put("private"), remove, embed.clone()] {
            for kept in [EngineRows::Nothing, EngineRows::Records] {
                let judged = bob.refuse_changed_rows(&core, std::slice::from_ref(&change), kept);
                assert_eq!(judged, refused, "{change:?}");
            }
        }
        assert_eq!(bob.refuse(&core, &embed), refused);
        let shared = |changes: Value| {
            let mut after = row(&core, "shared");
            let changes = changes.as_object().unwrap().clone();
            after.as_object_mut().unwrap().extend(changes);
            Method::AddNode {
                node_id: "shared".into(),
                properties_msgpack: blob(after),
            }
        };
        let taken = shared(json!({"text": "taken"}));
        assert_eq!(
            bob.refuse_changed_rows(&core, &[taken, put("new")], EngineRows::Nothing),
            Ok(())
        );
        assert_eq!(
            bob.refuse_changed_rows(&image(), &[put("shared")], EngineRows::Nothing),
            Err(read_only("shared"))
        );
        // A right to write gives no say in who else may, and none to remove the row.
        let removed = Method::RemoveNode {
            node_id: "shared".into(),
        };
        for access in [
            shared(json!({"_owner_id": "bob"})),
            shared(json!({"_grants": "bob"})),
            put("shared"),
        ] {
            let judged = bob.refuse_changed_rows(&core, &[access], EngineRows::Nothing);
            let refused = judged.unwrap_err();
            assert!(refused.contains("only its owner"), "{refused}");
        }
        assert_eq!(
            bob.refuse_changed_rows(&core, &[removed], EngineRows::Nothing),
            Err(read_only("shared"))
        );
        let planted = Method::AddNode {
            node_id: "planted".into(),
            properties_msgpack: blob(json!({"_owner_id": "alice"})),
        };
        assert!(bob
            .refuse_changed_rows(&core, &[planted], EngineRows::Nothing)
            .is_err());
        // A record of the engine names no owner: only the method that keeps it may change it.
        assert!(bob
            .refuse_changed_rows(&core, &[put("engine")], EngineRows::Nothing)
            .is_err());
        assert_eq!(
            bob.refuse_changed_rows(&core, &[put("engine")], EngineRows::Records),
            Ok(())
        );
    }

    // spec: MEDULLA-IDENTITY-R760.5
    #[test]
    fn a_method_whose_rows_nobody_stated_is_refused() {
        let bob = authority("bob");
        let refused = bob.row_writer().unwrap().refuse(&image(), &Method::Ping);
        assert!(refused.unwrap_err().starts_with("ACCESS_DENIED"));
    }

    // spec: MEDULLA-IDENTITY-R760.5
    #[test]
    fn nobody_names_a_row_only_the_engine_writes() {
        let core = image();
        let bob = authority("bob");
        let bob = bob.row_writer().unwrap();
        let own = format!("memory-quota:{}", bob.tenant);
        for id in [own.as_str(), "__icv_violation__:00000000000000000001"] {
            let props = || blob(json!({"id": id, "bytes": 0}));
            let named = [
                Method::StartTrajectory {
                    props_msgpack: props(),
                },
                Method::CreateSummaryNode {
                    level: 1,
                    child_ids: Vec::new(),
                    props_msgpack: props(),
                },
                Method::AddNode {
                    node_id: id.into(),
                    properties_msgpack: props(),
                },
                Method::CreateNodeIfAbsent {
                    node_id: id.into(),
                    properties_msgpack: props(),
                },
            ];
            // The same answer before the row exists and after.
            for stored in [false, true] {
                if stored {
                    core.add_node(id.into(), blob(json!({"bytes": 5})));
                }
                for method in &named {
                    assert_eq!(bob.refuse(&core, method), Err(absent(id)), "{method:?}");
                }
            }
        }
        let counter = &Method::AddNode {
            node_id: own.clone(),
            properties_msgpack: blob(json!({"bytes": 5})),
        };
        assert_eq!(
            bob.refuse_before_admission(&core, counter, EngineRows::UsageCounter),
            Ok(())
        );
    }

    // spec: MEDULLA-IDENTITY-R023.18
    #[test]
    fn a_record_of_a_person_is_written_for_its_writer_only() {
        let core = image();
        let bob = authority("bob");
        let bob = bob.row_writer().unwrap();
        let add = |row: Value| Method::AddNode {
            node_id: "fresh".into(),
            properties_msgpack: blob(row),
        };
        let stamped = |who: &str| {
            let who = identity_metadata::principal_persistence_id(who);
            json!({
                "type": "Preference", "owner": who, "actor": who, "owner_tenant": bob.tenant,
                "schema_digest": identity_metadata::schema_digest()
            })
        };
        let written =
            |row: Value| bob.refuse_before_admission(&core, &add(row), EngineRows::Nothing);
        let staged = |row: Value| bob.refuse_changed_rows(&core, &[add(row)], EngineRows::Nothing);
        let sent = |row: Value| bob.refuse(&core, &add(row));
        let bob_reads = authority("bob");
        let copied = |clear: bool, row: Value| {
            let core = image();
            let rows = open(&bob_reads, Some("bob"), &core);
            if clear {
                rows.core().clear();
                rows.mark_cleared_for_test();
            }
            let Method::AddNode {
                node_id,
                properties_msgpack,
            } = add(row)
            else {
                unreachable!("add makes a node write");
            };
            rows.core().add_node(node_id, properties_msgpack);
            rows.settle().map(|_| ())
        };
        let changed = |row: Value| copied(false, row);
        let after_clear = |row: Value| copied(true, row);
        let finished: [&dyn Fn(Value) -> Result<(), String>; 4] =
            [&staged, &sent, &changed, &after_clear];
        // A record without its stamps passes only where the admission follows and stamps it.
        let body = json!({"type": "Preference", "key": "theme", "owner": "alice"});
        assert_eq!(written(body.clone()), Ok(()));
        for judge in finished {
            let refusal = judge(body.clone()).unwrap_err();
            assert!(refusal.starts_with("ACCESS_DENIED"), "{refusal}");
        }
        for judge in finished
            .into_iter()
            .chain([&written as &dyn Fn(Value) -> Result<(), String>])
        {
            assert_eq!(judge(stamped("bob")), Ok(()));
            let refusal = judge(stamped("alice")).unwrap_err();
            assert!(refusal.starts_with("ACCESS_DENIED"), "{refusal}");
        }
    }

    // spec: MEDULLA-DECISION-ENGINE-R154.1
    #[test]
    fn a_remember_writes_the_counter_of_its_tenant_and_no_other_row_without_an_owner() {
        let core = image();
        let bob = authority("bob");
        let bob = bob.row_writer().unwrap();
        let refused = |id: &str, kept| {
            let write = Method::AddNode {
                node_id: id.into(),
                properties_msgpack: blob(json!({"bytes": 2})),
            };
            bob.refuse_before_admission(&core, &write, kept).is_err()
        };
        let counter = format!("memory-quota:{}", bob.tenant);
        let others = [
            format!("memory-quota:{}-other", bob.tenant),
            format!("memory:{}:1", bob.tenant),
            "engine".to_string(),
        ];
        for id in others.iter().chain([&counter]) {
            core.add_node(id.clone(), blob(json!({"bytes": 1})));
            assert!(refused(id, EngineRows::Nothing), "{id}");
            assert_eq!(
                refused(id, EngineRows::UsageCounter),
                *id != counter,
                "{id}"
            );
        }
    }

    // spec: MEDULLA-IDENTITY-R760.5
    #[test]
    fn a_usage_counter_changes_only_with_a_memory_row_of_its_tenant() {
        let core = image();
        let bob = authority("bob");
        let bob = bob.row_writer().unwrap();
        let put = |id: &str, value: Value| Method::AddNode {
            node_id: id.into(),
            properties_msgpack: blob(value),
        };
        let (own, id) = (bob.tenant, format!("memory-quota:{}", bob.tenant));
        let counter = |bytes: u64| put(&id, json!({"bytes": bytes}));
        let memory = |tenant: &str| put(&format!("memory:{tenant}:1"), json!({"text": "m"}));
        let judge =
            |changes: &[Method], kept| bob.refuse_changed_rows(&core, changes, kept).is_ok();
        // Its first value comes from the write that counts, never from another one.
        assert!(!judge(&[memory(own), counter(1)], EngineRows::Nothing));
        assert!(judge(&[memory(own), counter(1)], EngineRows::UsageCounter));
        core.add_node(id.clone(), blob(json!({"bytes": 1})));
        assert!(judge(&[memory(own), counter(2)], EngineRows::Nothing));
        let gone = Method::RemoveNode {
            node_id: id.clone(),
        };
        for alone in [
            vec![counter(0)],
            vec![memory("other"), counter(0)],
            vec![memory(own), put(&id, json!({"bytes": 2, "text": "x"}))],
            vec![memory(own), gone],
        ] {
            for kept in [EngineRows::Nothing, EngineRows::Records] {
                assert!(!judge(&alone, kept), "{alone:?}");
            }
        }
    }

    // spec: MEDULLA-IDENTITY-R760.5
    #[test]
    fn the_violation_log_changes_only_as_the_engine_changes_it() {
        let core = image();
        let bob = authority("bob");
        let bob = bob.row_writer().unwrap();
        // The log numbers its records from 0 and finds them by their label.
        let record = || {
            blob(
                json!({"type": medulla_server_api_knob_config::violation_rows::LABEL, "message": "one"}),
            )
        };
        ViolationLog::append(&[&*core], vec![record(), record()]).apply(&core);
        let id = |number: u64| {
            format!(
                "{}{number:020}",
                medulla_server_api_knob_config::violation_rows::ID_PREFIX
            )
        };
        let put = |number| Method::AddNode {
            node_id: id(number),
            properties_msgpack: blob(json!({"message": "x"})),
        };
        let gone = Method::RemoveNode { node_id: id(1) };
        let judge = |changes: &[Method]| {
            bob.refuse_changed_rows(&core, changes, EngineRows::Records)
                .is_ok()
        };
        assert!(judge(&[put(2), put(3)]));
        for forged in [
            vec![put(1)],
            vec![put(3)],
            vec![gone.clone()],
            vec![put(2), gone],
        ] {
            assert!(!judge(&forged), "{forged:?}");
        }
    }

    // spec: MEDULLA-IDENTITY-R944
    #[test]
    fn a_marking_is_registered_before_a_row_carries_it() {
        let core = image();
        let bob = authority("bob");
        let bob = bob.row_writer().unwrap();
        let marked = |id: &str| Method::AddNode {
            node_id: id.into(),
            properties_msgpack: blob(json!({"_markings": ["pii"]})),
        };
        let refusal = bob.refuse(&core, &marked("new")).unwrap_err();
        assert!(refusal.contains("marking:pii"), "{refusal}");
        core.add_node(
            "marking:pii".into(),
            blob(json!({"type": "Marking", "_shared_scope": "org"})),
        );
        bob.refuse(&core, &marked("new")).unwrap();
    }

    // spec: MEDULLA-IDENTITY-R760.5
    #[test]
    fn a_method_keeps_only_the_records_that_say_nothing_about_who_may_read_them() {
        let core = image();
        let bob = authority("bob");
        let bob = bob.row_writer().unwrap();
        for (id, stored, kept) in [
            ("plain", json!({"next": 1}), true),
            ("marked", json!({"next": 1, "_markings": ["pii"]}), false),
            (
                "marked by its source",
                json!({"next": 1, "source_access_markings": ["pii"]}),
                false,
            ),
            (
                "governed by its source",
                json!({"next": 1, "source_access_public": false}),
                false,
            ),
            (
                "foreign",
                json!({"next": 1, NODE_TENANT_PROPERTY: "elsewhere"}),
                false,
            ),
        ] {
            core.add_node(id.into(), blob(stored.clone()));
            let mut after = stored;
            after["next"] = json!(2);
            let change = Method::AddNode {
                node_id: id.into(),
                properties_msgpack: blob(after),
            };
            let judged = bob.refuse_changed_rows(&core, &[change], EngineRows::Records);
            assert_eq!(judged.is_ok(), kept, "{id}: {judged:?}");
        }
    }

    // spec: MEDULLA-IDENTITY-R760.17
    #[test]
    fn a_reserved_id_is_written_only_by_the_operations_that_keep_it() {
        use medulla_graph_core::broker_keys as keys;
        let core = image();
        let bob = authority("bob");
        let bob = bob.row_writer().unwrap();
        let queue = [
            keys::queue_policy_node_id("q"),
            keys::queue_seq_node_id("q"),
            keys::message_node_id("q", 0),
            keys::stream_offset_node_id("s"),
            keys::stream_msg_node_id("s", 0),
            keys::dtag_seq_node_id(),
            keys::dtag_lookup_node_id(1),
        ]
        .map(|id| (id, EngineRows::QueueRows));
        let finance = ["TradingPolicy:p", "OrderAdmissionReceipt:o:1", "Account:a"]
            .map(|id| (format!("finance:{id}"), EngineRows::FinanceRecords));
        for (id, keeper) in queue.into_iter().chain(finance) {
            let put = Method::AddNode {
                node_id: id.clone(),
                properties_msgpack: blob(json!({"type": "Row"})),
            };
            assert!(bob
                .refuse(&core, &put)
                .unwrap_err()
                .starts_with("ACCESS_DENIED"));
            for kept in [
                EngineRows::Nothing,
                EngineRows::Records,
                EngineRows::UsageCounter,
                EngineRows::TenantRecords,
                EngineRows::PackRecords,
                EngineRows::FinanceRecords,
                EngineRows::QueueRows,
            ] {
                let judged = bob.refuse_changed_rows(&core, std::slice::from_ref(&put), kept);
                assert_eq!(judged.is_ok(), kept == keeper, "{id} {kept:?}: {judged:?}");
            }
        }
        // An id of a caller that only looks similar is an ordinary one.
        for id in ["broker:interactive", "finance:report", "finance:Note:n"] {
            let put = Method::AddNode {
                node_id: id.into(),
                properties_msgpack: blob(json!({"type": "Row"})),
            };
            bob.refuse(&core, &put).unwrap();
        }
    }

    // spec: MEDULLA-IDENTITY-R760.18
    #[tokio::test]
    async fn only_the_operations_on_conversations_write_their_ids_and_their_mark() {
        use medulla_kernel::kernel::dispatch_support::with_marked_row_work;
        let core = image();
        core.add_node("bobs".into(), blob(json!({"_owner_id": "bob"})));
        let bob = authority("bob");
        let bob = bob.row_writer().unwrap();
        let put = |id: &str, row: Value| Method::AddNode {
            node_id: id.into(),
            properties_msgpack: blob(row),
        };
        // A row is judged as it is sent, and again as it is staged.
        let admits = |method: &Method| {
            let staged = std::slice::from_ref(method);
            let judged = [
                bob.refuse(&core, method),
                bob.refuse_changed_rows(&core, staged, EngineRows::Nothing),
                bob.refuse_changed_rows(&core, staged, EngineRows::Records),
            ];
            for refused in judged.iter().filter_map(|judged| judged.as_ref().err()) {
                assert!(refused.starts_with("ACCESS_DENIED"), "{refused}");
            }
            judged.iter().all(Result::is_ok)
        };
        let ids = [
            "transcript-thread:t",
            "urn:medulla:participant:ws:ada",
            "memory_scope:t:s",
            "observation_config:t:s:ada",
            "derive_payload:t:d",
            "derive_checkpoint:t:d",
        ];
        let plain = |id: &str| put(id, json!({"type": "Row"}));
        let marked = [
            put("new", json!({"_engine_record": true})),
            put("bobs", json!({"_owner_id": "bob", "_engine_record": true})),
        ];
        let edge = json!({"relationship": "hasParticipant", "_engine_record": true});
        let edges = [
            Method::AddEdge {
                source_id: "bobs".into(),
                target_id: "bobs".into(),
                properties_msgpack: blob(edge.clone()),
            },
            Method::BatchUpdate {
                operations_msgpack: rmp_serde::to_vec_named(&json!([{
                    "op": "upsert_edge", "source": "bobs", "target": "bobs", "properties": edge,
                }]))
                .unwrap(),
            },
        ];
        for method in ids.map(plain).iter().chain(&marked) {
            assert!(!admits(method), "{method:?}");
        }
        for method in &edges {
            assert!(bob.refuse(&core, method).is_err(), "{method:?}");
        }
        with_marked_row_work(MarkedRowWork::SourceSync, async {
            for id in ids {
                assert_eq!(admits(&plain(id)), id == ids[0], "{id}");
            }
            assert!(marked.iter().all(|method| !admits(method)));
            assert!(edges.iter().all(|edge| bob.refuse(&core, edge).is_err()));
        })
        .await;
        with_marked_row_work(MarkedRowWork::ParticipantRecord, async {
            assert!(ids.iter().all(|id| admits(&plain(id))));
            assert!(marked.iter().all(&admits));
            assert!(edges.iter().all(|edge| bob.refuse(&core, edge).is_ok()));
        })
        .await;
    }

    // spec: MEDULLA-IDENTITY-R760.18
    #[test]
    fn a_pack_changes_its_own_rows_and_links_to_rows_of_packs_only() {
        let core = image();
        let bob = authority("bob");
        let bob = bob.row_writer().unwrap();
        let row = |more: Value| {
            let mut row = json!({"tenant": bob.tenant});
            for (key, value) in more.as_object().unwrap() {
                row[key] = value.clone();
            }
            row
        };
        let pack = |name: &str| row(json!({"type": "Person", "domain_pack": name}));
        for (id, stored) in [
            ("hr:1", pack("hr")),
            ("it:1", pack("it")),
            ("workflow:1", row(json!({"type": "WorkflowRegistration"}))),
            ("edit:1", row(json!({"_harness_edit": true}))),
        ] {
            core.add_node(id.into(), blob(stored));
        }
        let judge = |id: &str, written: Value, kept: EngineRows| {
            let put = Method::AddNode {
                node_id: id.into(),
                properties_msgpack: blob(written),
            };
            bob.refuse_changed_rows(&core, &[put], kept).is_ok()
        };
        assert!(judge("hr:1", pack("hr"), EngineRows::PackRecords));
        for id in ["it:1", "workflow:1", "edit:1"] {
            assert!(!judge(id, pack("hr"), EngineRows::PackRecords), "{id}");
        }
        assert!(judge(
            "edit:1",
            row(json!({"_harness_edit": true, "editStatus": "shipped"})),
            EngineRows::TenantRecords
        ));
        let ends = |target: &str, kept: EngineRows| {
            let link = Method::AddEdge {
                source_id: "hr:1".into(),
                target_id: target.into(),
                properties_msgpack: blob(json!({"relationship": "knows"})),
            };
            bob.refuse_keeping(&core, &link, kept).is_ok()
        };
        assert!(ends("it:1", EngineRows::PackRecords));
        for target in ["workflow:1", "edit:1", "private"] {
            assert!(!ends(target, EngineRows::PackRecords), "{target}");
        }
        assert!(!ends("it:1", EngineRows::TenantRecords));
    }

    // spec: MEDULLA-IDENTITY-R760.5
    #[cfg(feature = "broker")]
    #[test]
    fn a_reject_reaches_only_a_message_of_its_queue() {
        let core = image();
        let bob = authority("bob");
        let bob = bob.row_writer().unwrap();
        let label = medulla_graph_core::broker_keys::queue_msg_label("jobs");
        let message = medulla_graph_core::broker_keys::message_node_id("jobs", 0);
        // The label alone makes no message: anybody may give it to a row of its own.
        for id in [message.as_str(), "planted"] {
            core.add_node(id.into(), blob(json!({"type": label, "status": "claimed"})));
        }
        core.add_node(
            "other".into(),
            blob(json!({"type": "Job", "status": "claimed"})),
        );
        for (id, queue, reached) in [
            (message.as_str(), "jobs", true),
            (message.as_str(), "elsewhere", false),
            ("planted", "jobs", false),
            ("other", "jobs", false),
        ] {
            let reject = Method::BrokerReject {
                queue: queue.into(),
                node_id: id.into(),
                requeue: true,
                now_ms: 1,
            };
            let Ok(Method::BrokerReject { node_id, .. }) = bob.with_readable_ends(&core, reject)
            else {
                panic!("a reject stays a reject");
            };
            assert_eq!(node_id == id, reached, "{queue}/{id}");
        }
    }
}
