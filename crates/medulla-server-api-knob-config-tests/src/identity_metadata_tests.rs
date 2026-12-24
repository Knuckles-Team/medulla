//! White-box tests of `medulla_server_api_knob_config::mutation_batch::identity_metadata`.

use medulla_protocol_types::protocol::Method;
use medulla_server_api_knob_config::mutation_batch::identity_metadata::*;
use serde_json::{json, Map, Value};

mod tests {
    use super::*;

    fn add_node(id: &str, props: Value) -> Method {
        Method::AddNode {
            node_id: id.into(),
            properties_msgpack: rmp_serde::to_vec_named(&props).unwrap(),
        }
    }

    fn caller() -> MetadataCaller<'static> {
        MetadataCaller {
            principal: Some("usr:alice"),
            tenant: "acme",
        }
    }

    fn props_of_first(out: &[Method]) -> Map<String, Value> {
        let Method::AddNode {
            properties_msgpack, ..
        } = &out[0]
        else {
            panic!("first method is the node write");
        };
        medulla_types::msgpack::decode_property_object(properties_msgpack).unwrap()
    }

    // spec: MEDULLA-IDENTITY-R023.9
    #[test]
    fn untyped_and_foreign_writes_are_refused_before_compilation() {
        // A label without a valid body.
        let untyped = admit(add_node("p1", json!({"type": "Preference"})), &caller());
        assert_eq!(untyped.unwrap_err().code, "METADATA_UNTYPED");
        // A statement route cannot write the label.
        let statement = Method::ApplyMutation {
            event_type: "x".into(),
            query: "CREATE (:Preference {key: 'a'})".into(),
            idempotency_key: None,
        };
        assert_eq!(
            admit(statement, &caller()).unwrap_err().code,
            "METADATA_UNTYPED"
        );
        // Other writes pass untouched.
        let plain = add_node("d1", json!({"type": "Doc"}));
        let out = admit(plain, &caller()).unwrap();
        assert!(matches!(out.as_slice(), [Method::AddNode { .. }]));
    }

    #[cfg(feature = "rdf")]
    fn add_triples(syntax: &str, document: &str) -> Method {
        let body = |name: &str| {
            if name == syntax {
                document.to_owned()
            } else {
                String::new()
            }
        };
        Method::AddTriples {
            turtle: body("turtle"),
            ntriples: body("ntriples"),
            nquads: body("nquads"),
            trig: body("trig"),
            replace_named: false,
        }
    }

    // spec: MEDULLA-IDENTITY-R023.17
    #[cfg(feature = "rdf")]
    #[test]
    fn a_metadata_label_is_refused_in_every_form_a_document_can_write_it() {
        const TYPE: &str = "<http://www.w3.org/1999/02/22-rdf-syntax-ns#type>";
        let documents = [
            (
                "turtle",
                "<urn:r:1> a <https://x.example/o#Preference> .".to_owned(),
            ),
            (
                "turtle",
                "@prefix o: <https://x.example/o#> . <urn:r:1> a o:ClientMetadata .".to_owned(),
            ),
            (
                "turtle",
                "@prefix p: <https://x.example/o#Pref> . <urn:r:1> a p:erence .".to_owned(),
            ),
            (
                "turtle",
                "@base <https://x.example/o> . <urn:r:1> a <#InteractionNetwork> .".to_owned(),
            ),
            (
                "turtle",
                format!("<urn:r:1> {TYPE} <https://x.example/o#\\u0050reference> ."),
            ),
            ("turtle", format!("<urn:r:1> {TYPE} \"Preference\" .")),
            (
                "turtle",
                "<urn:r:1> a <urn:t:Doc>, <urn:Preference> .".to_owned(),
            ),
            (
                "turtle",
                "<urn:r:1> a <https://x.example/Preference/v1> .".to_owned(),
            ),
            (
                "turtle",
                "<urn:r:1> <urn:p> [ a <https://x.example/o#Preference> ] .".to_owned(),
            ),
            (
                "turtle",
                "<urn:r:1> <urn:f:node_type> \"Preference\" .".to_owned(),
            ),
            (
                "turtle",
                "<urn:r:1> <urn:f:type> \"\"\"Preference\"\"\" .".to_owned(),
            ),
            (
                "turtle",
                "<urn:r:1> <urn:f:label> \"Preference\"@en .".to_owned(),
            ),
            (
                "turtle",
                "<urn:r:1> <urn:f:labels> \"\\u0050reference\" .".to_owned(),
            ),
            (
                "turtle",
                "<urn:c:Mine> <urn:s:subClassOf> <https://x.example/o#Preference> .".to_owned(),
            ),
            (
                "ntriples",
                format!("<urn:r:1> {TYPE} <https://x.example/o#Preference> .\n"),
            ),
            (
                "nquads",
                format!("<urn:r:1> {TYPE} <https://x.example/o#Preference> <urn:g:1> .\n"),
            ),
            (
                "trig",
                "<urn:g:1> { <urn:r:1> a <https://x.example/o#Preference> . }".to_owned(),
            ),
            // A document no parser reads is judged by its bare text.
            ("turtle", "<urn:r:1> a Preference".to_owned()),
        ];
        for (syntax, document) in documents {
            let refused = admit(add_triples(syntax, &document), &caller());
            assert_eq!(
                refused.map_err(|refusal| refusal.code).err(),
                Some("METADATA_UNTYPED"),
                "{syntax}: {document}"
            );
        }
    }

    // spec: MEDULLA-IDENTITY-R023.17
    #[cfg(feature = "rdf")]
    #[test]
    fn a_text_that_uses_the_word_of_a_metadata_label_is_content() {
        let turtle = "@prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .\n\
            # Preference\n\
            <urn:tool:1> a <https://x.example/o#Tool> ;\n\
              rdfs:label \"Get Preference Center Data\" ;\n\
              rdfs:comment \"Direct Preference Optimization; ClientMetadata\", \"Preference\" .";
        let ntriples = "<urn:tool:1> <urn:p:description> \"a <urn:x#Preference> .\" .\n";
        let nquads = "<urn:tool:1> <urn:p:description> \"InteractionNetwork\" <urn:g:1> .\n";
        let trig = "<urn:g:1> { <urn:tool:1> <urn:p:description> \"Preference\" . }";
        for (syntax, document) in [
            ("turtle", turtle),
            ("ntriples", ntriples),
            ("nquads", nquads),
            ("trig", trig),
        ] {
            let admitted = admit(add_triples(syntax, document), &caller());
            assert!(
                matches!(admitted.as_deref(), Ok([Method::AddTriples { .. }])),
                "{syntax}: {admitted:?}"
            );
        }
        // A statement language is not read here: its bare text decides as before.
        let sql = Method::ApplyMutation {
            event_type: "x".into(),
            query: "CREATE (:Doc {note: 'Preference'})".into(),
            idempotency_key: None,
        };
        assert_eq!(admit(sql, &caller()).unwrap_err().code, "METADATA_UNTYPED");
    }

    // spec: MEDULLA-IDENTITY-R023.8
    #[test]
    fn accepted_record_is_stamped_with_version_and_owner() {
        let out = admit(
            add_node(
                "p1",
                json!({"type": "Preference", "key": "theme", "value": "dark",
                       "share": "tenant", "owner": "usr:mallory"}),
            ),
            &caller(),
        )
        .unwrap();
        let props = props_of_first(&out);
        assert_eq!(props["owner"], "usr:alice");
        assert_eq!(props["owner_tenant"], "acme");
        assert_eq!(props["revision"], 1);
        assert_eq!(props["schema_version"], 1);
        assert_eq!(props["schema_digest"], schema_digest());
    }

    // spec: MEDULLA-IDENTITY-R023.10
    #[test]
    fn invalid_records_are_refused_with_their_code() {
        let long_key = "k".repeat(65);
        let over = admit(
            add_node(
                "p1",
                json!({"type": "Preference", "key": long_key, "value": "v", "share": "private"}),
            ),
            &caller(),
        );
        assert_eq!(over.unwrap_err().code, "METADATA_SCHEMA_INVALID");
        let foreign = admit(
            add_node(
                "n1",
                json!({"type": "InteractionNetwork", "subject": "usr:bob",
                       "peer": "usr:alice", "relation": "follows", "weight_milli": 5}),
            ),
            &caller(),
        );
        // An unknown subject does not resolve; a known non-writer is ACCESS_DENIED
        // (driven over the wire, where the identity store holds the peer).
        assert_eq!(foreign.unwrap_err().code, "METADATA_PRINCIPAL_UNKNOWN");
        let unknown = admit(
            add_node(
                "n2",
                json!({"type": "InteractionNetwork", "subject": "usr:alice",
                       "peer": "usr:nobody", "relation": "follows", "weight_milli": 5}),
            ),
            &caller(),
        );
        assert_eq!(unknown.unwrap_err().code, "METADATA_PRINCIPAL_UNKNOWN");
        let anonymous = admit(
            add_node(
                "p2",
                json!({"type": "Preference", "key": "a", "value": "b", "share": "private"}),
            ),
            &MetadataCaller {
                principal: None,
                tenant: "acme",
            },
        );
        assert_eq!(anonymous.unwrap_err().code, "ACCESS_DENIED");
    }

    // spec: MEDULLA-IDENTITY-R023.10
    #[test]
    fn a_hashed_writer_is_checked_and_stamped_in_the_hashed_domain() {
        let hashed = principal_persistence_id("usr:alice");
        let writer = MetadataCaller {
            principal: Some(&hashed),
            tenant: "acme",
        };
        let out = admit(
            add_node(
                "p1",
                json!({"type": "Preference", "key": "theme", "value": "dark",
                       "share": "private", "owner": "usr:mallory", "actor": "usr:mallory"}),
            ),
            &writer,
        )
        .unwrap();
        let props = props_of_first(&out);
        assert_eq!(props["owner"], hashed.as_str());
        assert_eq!(props["actor"], hashed.as_str());
        // A later compile under the carrying agent's id keeps the admitted stamp.
        let recompiled = admit(out[0].clone(), &caller()).unwrap();
        assert_eq!(props_of_first(&recompiled)["owner"], hashed.as_str());
        // The writer's own raw id is the subject; another, unknown id does not resolve.
        let own = admit(
            add_node(
                "n1",
                json!({"type": "InteractionNetwork", "subject": "usr:alice",
                       "peer": "usr:alice", "relation": "follows", "weight_milli": 5}),
            ),
            &writer,
        );
        assert!(own.is_ok(), "{own:?}");
        let unknown = admit(
            add_node(
                "n2",
                json!({"type": "InteractionNetwork", "subject": "usr:nobody",
                       "peer": "usr:alice", "relation": "follows", "weight_milli": 5}),
            ),
            &writer,
        );
        assert_eq!(unknown.unwrap_err().code, "METADATA_PRINCIPAL_UNKNOWN");
    }

    // spec: MEDULLA-IDENTITY-R023.11
    #[test]
    fn provenance_keys_are_filled_and_validated() {
        let digest = "a".repeat(64);
        let out = admit(
            add_node(
                "c1",
                json!({"type": "ClientMetadata", "client_id": "cli:1", "kind": "cli",
                       "version": "1.0", "capabilities": ["read"],
                       "source_digest": digest, "mapping_version": "m1",
                       "supersedes": "c0", "parent_revision": 1}),
            ),
            &caller(),
        )
        .unwrap();
        let props = props_of_first(&out);
        assert_eq!(props["actor"], "usr:alice");
        assert_eq!(props["revision"], 2);
        assert_eq!(props["parent_revision"], 1);
        assert_eq!(props["source_digest"], digest.as_str());
        let bad = admit(
            add_node(
                "c2",
                json!({"type": "ClientMetadata", "client_id": "cli:1", "kind": "cli",
                       "version": "1.0", "capabilities": [], "source_digest": "XYZ",
                       "mapping_version": "m1"}),
            ),
            &caller(),
        );
        assert_eq!(bad.unwrap_err().code, "METADATA_SCHEMA_INVALID");
    }
}
