//! The one tenant identity every read and write path shares (MEDULLA-FEDERATED-QUERY-R078.3).
//!
//! The canonical tenant identity is the carrier's verified tenant scope. A node is placed in a
//! tenant by exactly one property, [`NODE_TENANT_PROPERTY`]; every writer stamps it and every
//! reader filter compares it after [`tenant_scope_of`], so the raw tenant id and the opaque
//! `carrier-tenant:<digest>` form of one tenant compare equal. A graph name is a storage
//! address and never carries authorization.

use sha2::{Digest, Sha256};

/// The node property that places a node in a tenant.
pub const NODE_TENANT_PROPERTY: &str = "tenant";

const SCOPE_NAMESPACE: &str = "carrier-tenant";
const SCOPE_GRAPH: &str = "verified";

/// The scope tenant of every graph row in a shard file.
pub const GRAPH_SHARD_TENANT: &str = "__shard__";
/// The control scope of a shard file.
pub const GRAPH_SHARD_CONTROL_GRAPH: &str = "__shard_control__";
/// The tenant of the engine's own upkeep jobs.
pub const ENGINE_TENANT: &str = "__engine__";

/// The names the engine keeps for itself. No tenant bears one: the engine refuses it as its
/// configured tenant, in a request claim and as the recorded owner of a graph, and no role is
/// matched against one (MEDULLA-IDENTITY-R777).
const RESERVED_TENANTS: [&str; 3] = [GRAPH_SHARD_TENANT, GRAPH_SHARD_CONTROL_GRAPH, ENGINE_TENANT];

/// Whether `value` names a tenant the engine keeps for itself, by its id or by its scope.
pub fn is_reserved(value: &str) -> bool {
    let value = value.trim();
    if is_internal_form(value) {
        return RESERVED_TENANTS
            .iter()
            .any(|reserved| tenant_scope_of(reserved) == value);
    }
    RESERVED_TENANTS.contains(&value)
}

/// The opaque carrier tenant scope of `tenant`: the scope itself when `tenant` already is one,
/// else its one-way digest.
pub fn tenant_scope_of(tenant: &str) -> String {
    if is_internal_form(tenant) {
        return tenant.to_string();
    }
    let mut digest = Sha256::new();
    for field in [SCOPE_NAMESPACE, SCOPE_GRAPH] {
        digest.update(field.as_bytes());
        digest.update([0]);
    }
    digest.update(tenant.as_bytes());
    format!("{SCOPE_NAMESPACE}:{}", hex::encode(digest.finalize()))
}

/// Whether two tenant spellings name one tenant.
pub fn same_tenant(left: &str, right: &str) -> bool {
    left == right || tenant_scope_of(left) == tenant_scope_of(right)
}

/// Whether `value` has the form of an internal tenant name. Only the engine writes this form,
/// so the request boundary refuses it in a claim (MEDULLA-IDENTITY-R777).
pub fn is_internal_form(value: &str) -> bool {
    value
        .strip_prefix(SCOPE_NAMESPACE)
        .and_then(|rest| rest.strip_prefix(':'))
        .is_some_and(|digest| {
            digest.len() == 64
                && digest
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f'))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: MEDULLA-IDENTITY-R777
    #[test]
    fn the_names_of_the_engine_are_reserved_in_both_forms() {
        for reserved in RESERVED_TENANTS {
            assert!(is_reserved(reserved));
            assert!(is_reserved(&format!(" {reserved} ")));
            assert!(is_reserved(&tenant_scope_of(reserved)));
        }
        for tenant in ["acme", "__commons__", "shard", ""] {
            assert!(!is_reserved(tenant), "{tenant}");
        }
    }

    /// Verifies MEDULLA-FEDERATED-QUERY-R078.3: the raw and opaque forms of one tenant compare
    /// equal and two tenants do not.
    // spec: MEDULLA-FEDERATED-QUERY-R078.3
    #[test]
    fn raw_and_scope_forms_name_one_tenant() {
        let scope = tenant_scope_of("acme");
        assert!(scope.starts_with("carrier-tenant:"));
        assert_eq!(tenant_scope_of(&scope), scope);
        assert!(same_tenant("acme", &scope));
        for other in [
            "other",
            "Acme",
            "ACME",
            " acme",
            "acme ",
            "acme\0",
            "",
            "carrier-tenant:acme",
            "acme:",
            ":acme",
            "verified",
            "verified\0acme",
            "carrier-tenant",
        ] {
            assert!(!same_tenant("acme", other), "{other:?}");
            assert!(!same_tenant(&scope, other), "{other:?}");
            assert!(!same_tenant(&tenant_scope_of(other), "acme"), "{other:?}");
        }
        // A scope is one only in the exact form the engine writes; anything else is an id.
        for near in [
            scope.to_uppercase(),
            format!("{scope}0"),
            format!(" {scope}"),
        ] {
            assert!(!same_tenant("acme", &near), "{near}");
            assert!(!same_tenant(&scope, &near), "{near}");
        }
    }
}
