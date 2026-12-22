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

    /// Verifies MEDULLA-FEDERATED-QUERY-R078.3: the raw and opaque forms of one tenant compare
    /// equal and two tenants do not.
    // spec: MEDULLA-FEDERATED-QUERY-R078.3
    #[test]
    fn raw_and_scope_forms_name_one_tenant() {
        let scope = tenant_scope_of("acme");
        assert!(scope.starts_with("carrier-tenant:"));
        assert_eq!(tenant_scope_of(&scope), scope);
        assert!(same_tenant("acme", &scope));
        assert!(!same_tenant("acme", "other"));
    }
}
