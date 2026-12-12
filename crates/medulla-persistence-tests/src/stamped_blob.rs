//! The subset check of a node blob a served write persisted with the engine's writer stamps.

/// The writer keys the engine stamps onto every node blob (MEDULLA-IDENTITY-R760.6):
/// `tenant` — the writer's tenant scope — plus, under `security`, the RLS owner keys
/// `_owner` and `_owner_id`. The stamp is the visible read contract: these keys travel with the
/// blob and a read reports them, so a test that knows the caller's properties
/// subset-checks on the writer keys instead of comparing the blob byte-for-byte.
pub(crate) fn assert_user_props(blob: &[u8], want: serde_json::Value) {
    let object = medulla_types::msgpack::decode_property_object(blob)
        .unwrap_or_else(|error| panic!("node blob must decode as a property map: {error:?}"));
    let want = want
        .as_object()
        .expect("the wanted properties are an object");
    for (key, value) in want {
        assert_eq!(
            object.get(key),
            Some(value),
            "the caller's property {key:?} is missing or altered: {object:?}"
        );
    }
    for key in object.keys() {
        // The caller's own properties are already checked above; every
        // remaining key must be one the engine's writer stamp added.
        if want.contains_key(key) {
            continue;
        }
        assert!(
            matches!(key.as_str(), "tenant" | "_owner" | "_owner_id"),
            "unexpected non-writer property {key:?} on a stamped blob: {object:?}"
        );
    }
}
