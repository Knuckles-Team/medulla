//! The IRIs under which the entries of the Agent Library stand in a graph.

/// The core ontology namespace the projected terms belong to.
pub const CORE: &str = "https://knuckles-team.github.io/ontology/core#";

/// One IRI path segment: unreserved bytes kept, every other byte
/// percent-encoded, so any valid tenant or agent id is a valid IRI segment.
pub fn segment(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// The IRI of one tenant's agent.
pub fn agent_iri(tenant: &str, agent_id: &str) -> String {
    format!("{CORE}agent/{}/{}", segment(tenant), segment(agent_id))
}

/// The id of the node of one tenant's agent.
pub fn agent_node_id(tenant: &str, agent_id: &str) -> String {
    format!("<{}>", agent_iri(tenant, agent_id))
}
