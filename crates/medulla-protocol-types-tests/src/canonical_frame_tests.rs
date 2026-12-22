use medulla_protocol_types::protocol::Method;

fn frame(params: serde_json::Value) -> Vec<u8> {
    rmp_serde::to_vec_named(&serde_json::json!({
        "params": params,
        "method": "CancelRequest",
        "agent_id": null,
        "auth_token": "eg2.ignored",
        "graph": "g",
        "id": 1,
    }))
    .expect("a JSON frame encodes")
}

#[test]
fn a_frame_yields_the_body_its_typed_method_re_serializes() {
    let expected = Method::CancelRequest { target_req_id: 7 }.canonical_body_bytes();
    let body =
        Method::canonical_body_of_request_frame(&frame(serde_json::json!({"target_req_id": 7})));
    assert_eq!(body, Ok(expected));
}

#[test]
fn a_frame_the_transport_cannot_decode_is_refused() {
    let refused = Method::canonical_body_of_request_frame(&frame(
        serde_json::json!({"target_req_id": "seven"}),
    ));
    assert!(
        refused.is_err(),
        "an undecodable frame has no canonical body"
    );
}

/// The owned-writer encoder must give exactly the bytes of
/// `rmp_serde::to_vec_named`, including nested maps and sequences.
#[test]
fn the_canonical_body_is_the_named_messagepack_encoding() {
    let methods = [
        Method::CancelRequest { target_req_id: 7 },
        Method::StoredQueryCall {
            name: "q".to_string(),
            version: Some(2),
            args: [
                ("b".to_string(), serde_json::json!([1, "x", {"k": 1.5}])),
                ("a".to_string(), serde_json::json!(null)),
            ]
            .into_iter()
            .collect(),
        },
    ];
    for method in methods {
        let expected = rmp_serde::to_vec_named(&method).expect("the method encodes");
        assert_eq!(method.canonical_body_bytes(), expected, "{method:?}");
    }
}

/// A client and the server each write the signed body again. A JSON object is held with its
/// keys sorted, so the body, and with it the signature, does not depend on the order in which
/// the caller wrote the keys, at any depth.
#[test]
fn the_signed_body_holds_json_objects_sorted() {
    let body = |text: &str| {
        let value: serde_json::Value = serde_json::from_str(text).expect("the object parses");
        Method::StoredQueryCall {
            name: "q".to_string(),
            version: None,
            args: [("p".to_string(), value)].into_iter().collect(),
        }
        .canonical_body_bytes()
    };
    let written = body(r#"{"operation":"y","decided_by":{"b":1,"a":[{"d":2,"c":3}]}}"#);
    assert_eq!(
        written,
        body(r#"{"decided_by":{"a":[{"c":3,"d":2}],"b":1},"operation":"y"}"#)
    );
    let first = |key: &str| {
        written
            .windows(key.len())
            .position(|window| window == key.as_bytes())
            .expect("the key is in the body")
    };
    assert!(first("decided_by") < first("operation"));
}

/// The tag name is the `"method"` field serde writes, for a unit, a struct and a
/// boxed-request variant alike.
#[test]
fn the_tag_name_is_the_serialized_method_tag() {
    let methods = [
        Method::CancelRequest { target_req_id: 7 },
        Method::StoredQueryCall {
            name: "q".to_string(),
            version: None,
            args: Default::default(),
        },
    ];
    for method in methods {
        let written = serde_json::to_value(&method).expect("the method serializes");
        assert_eq!(
            Some(method.tag_name().as_str()),
            written.get("method").and_then(|m| m.as_str()),
            "{method:?}"
        );
    }
}
