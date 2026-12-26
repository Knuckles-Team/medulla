//! How a pack entry's name becomes a component id.
//!
//! `mcp:<connector>/<kind_token>/<escaped_name>`, where the escaped name
//! percent-encodes every UTF-8 byte outside `[A-Za-z0-9._-]` with uppercase
//! hex. That set is chosen so `/`, `~`, `%`, spaces and every non-ASCII byte
//! are encoded: the id is a path-shaped key in a durable store, and a name
//! that could inject a separator could address another entry's row.
//!
//! The mapping is total and injective for a given kind, so two entries collide
//! only when they really are the same `(kind, name)` -- which the importer
//! refuses as `DUPLICATE_COMPONENT_ID` rather than silently revising one.

use super::digest::entry_kind_token;
use super::index::PackEntryKind;

/// The prefix every pack-owned component id carries.
pub const PACK_COMPONENT_ID_PREFIX: &str = "mcp:";

const PACK_PROJECTION_GRAPH_DOMAIN: &[u8] = b"eg/connector-pack-projection-graph/v1";

/// The role whose holders import connector packs and whose grants write every pack graph and
/// the commons graph (MEDULLA-TYPED-PACKS-R074.1).
pub const PACK_ADMIN_ROLE: &str = "pack-admin";

/// Tenant-safe, non-reversible physical graph identity for one connector pack.
///
/// Both inputs are canonical identifiers from verified/typed authority.  The
/// physical name exposes neither tenant nor connector and the framed digest
/// preserves their boundary, while the logical GraphSchema key inside that
/// graph remains the human-readable `pack:<connector>`.
pub fn pack_projection_graph_name(
    tenant_id: &str,
    connector: &medulla_method_contract::contract::ResourceId,
) -> Result<String, String> {
    medulla_method_contract::contract::TenantId::new(tenant_id).map_err(|error| {
        format!("invalid verified tenant for connector pack projection: {error}")
    })?;
    let digest = medulla_method_contract::contract::Digest256::framed(
        PACK_PROJECTION_GRAPH_DOMAIN,
        &[tenant_id.as_bytes(), connector.as_str().as_bytes()],
    )?;
    Ok(format!("pack__{}", digest.to_hex()))
}

const NATIVE_COMPONENT_GRAPH_DOMAIN: &[u8] = b"eg/native-component-projection-graph/v1";

/// Tenant-safe, non-reversible physical graph identity for one tenant's
/// native-component projection (MEDULLA-TYPED-PACKS-R002.12). Hashed like
/// [`pack_projection_graph_name`] so the name leaks nothing about the tenant.
pub fn native_component_projection_graph_name(tenant_id: &str) -> Result<String, String> {
    medulla_method_contract::contract::TenantId::new(tenant_id).map_err(|error| {
        format!("invalid verified tenant for native component projection: {error}")
    })?;
    let digest = medulla_method_contract::contract::Digest256::framed(
        NATIVE_COMPONENT_GRAPH_DOMAIN,
        &[tenant_id.as_bytes()],
    )?;
    Ok(format!("component__{}", digest.to_hex()))
}

const HEX: &[u8; 16] = b"0123456789ABCDEF";

/// Percent-encode `name` under the pack's unreserved set.
pub fn escape_pack_name(name: &str) -> String {
    let mut escaped = String::with_capacity(name.len());
    for byte in name.as_bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-') {
            escaped.push(*byte as char);
        } else {
            escaped.push('%');
            escaped.push(HEX[usize::from(byte >> 4)] as char);
            escaped.push(HEX[usize::from(byte & 0x0f)] as char);
        }
    }
    escaped
}

/// The name [`escape_pack_name`] encoded. Text it never writes is refused.
pub fn unescape_pack_name(escaped: &str) -> Result<String, String> {
    let malformed = || format!("MALFORMED_INDEX: '{escaped}' is no escaped name");
    let mut parts = escaped.split('%');
    let mut name = parts.next().unwrap_or_default().as_bytes().to_vec();
    for part in parts {
        let (code, rest) = part.split_at_checked(2).ok_or_else(malformed)?;
        name.push(u8::from_str_radix(code, 16).map_err(|_| malformed())?);
        name.extend_from_slice(rest.as_bytes());
    }
    let name = String::from_utf8(name).map_err(|_| malformed())?;
    if escape_pack_name(&name) == escaped {
        Ok(name)
    } else {
        Err(malformed())
    }
}

/// A connector id is a [`medulla_method_contract::contract::ResourceId`] that also contains no
/// `/`: `mcp:<connector>/<kind>/<name>` is an unambiguous prefix only if the
/// connector cannot itself contain the separator. A grant-scoped probe that
/// sees a different tool set is its own connector
/// (`<server>@grant-<16 hex of the grant digest>`).
pub fn validate_connector(
    connector: &medulla_method_contract::contract::ResourceId,
) -> Result<(), String> {
    if connector.as_str().contains('/') {
        return Err("MALFORMED_INDEX: a connector id must not contain '/'".to_string());
    }
    Ok(())
}

/// The IRI of the connector instance a seed graph establishes
/// (MEDULLA-TYPED-PACKS-R104.3): `urn:medulla:connector:` and the escaped connector.
pub fn connector_instance_iri(connector: &medulla_method_contract::contract::ResourceId) -> String {
    format!(
        "urn:medulla:connector:{}",
        escape_pack_name(connector.as_str())
    )
}

/// The IRI of the seed revision node of one seed content
/// (MEDULLA-TYPED-PACKS-R104.3): `urn:medulla:seed:<escaped connector>:<content digest hex>`.
pub fn seed_revision_iri(
    connector: &str,
    content_digest: &medulla_method_contract::contract::Digest256,
) -> String {
    format!(
        "urn:medulla:seed:{}:{}",
        escape_pack_name(connector),
        content_digest.to_hex()
    )
}

/// The IRI of the receipt node of one seed part (MEDULLA-TYPED-PACKS-R104.5):
/// `urn:medulla:seed-receipt:<escaped connector>:<content digest hex>:<part token>`.
pub fn seed_receipt_iri(
    connector: &str,
    content_digest: &medulla_method_contract::contract::Digest256,
    part: super::SeedPartKey,
) -> String {
    format!(
        "urn:medulla:seed-receipt:{}:{}:{}",
        escape_pack_name(connector),
        content_digest.to_hex(),
        part.token()
    )
}

/// The component id one pack entry publishes under.
pub fn pack_component_id(connector: &str, kind: PackEntryKind, name: &str) -> String {
    format!(
        "{PACK_COMPONENT_ID_PREFIX}{connector}/{}/{}",
        entry_kind_token(kind),
        escape_pack_name(name)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use medulla_method_contract::contract::ResourceId;

    #[test]
    fn a_connector_id_never_contains_the_component_separator() {
        assert!(validate_connector(&ResourceId::new("freshrss-mcp").unwrap()).is_ok());
        assert!(validate_connector(
            &ResourceId::new("freshrss-mcp@grant-0123456789abcdef").unwrap()
        )
        .is_ok());
        let error = validate_connector(&ResourceId::new("fresh/rss").unwrap()).unwrap_err();
        assert!(error.starts_with("MALFORMED_INDEX:"), "{error}");
    }
}
