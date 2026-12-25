//! Graph names reserved for non-graph RBAC resources (EH-378 follow-up).
//!
//! The RBAC model has no typed resource kinds: a grant's `ResourceSelector::Graph(name)`
//! is a bare string, and non-graph resources reuse it under a reserved prefix. The
//! server's foreign-source sharing names `foreign-source:<owner agent>|<name>`. If a
//! graph could carry such a name, a grant written for that graph would also convey use
//! of a registered (credential-bearing) foreign source, and vice versa. So every graph
//! creation refuses a reserved prefix with a typed `RESERVED_GRAPH_NAME` error, at the
//! registry chokepoint every creation path reaches.

use medulla_identity_core_types_relations::tenancy::names_tenant;
use medulla_protocol_types_result_contract::support_04::GraphType;

/// The RBAC resource namespace of a shared foreign source (`foreign-source:<agent>|<name>`).
pub const FOREIGN_SOURCE_RESOURCE_PREFIX: &str = "foreign-source:";

/// Name prefixes that belong to non-graph RBAC resources and are never graph names.
pub const RESERVED_RBAC_RESOURCE_PREFIXES: &[&str] = &[FOREIGN_SOURCE_RESOURCE_PREFIX];

/// Refuse a graph name that falls inside a reserved RBAC resource namespace,
/// or that would name a tenant's read-audit chain
/// ([`medulla_types_contract::contract::READ_AUDIT_CHAIN_PREFIX`], MEDULLA-IDENTITY-R023.5).
pub fn validate_graph_name(name: &str) -> Result<(), String> {
    if name.starts_with(medulla_types_contract::contract::READ_AUDIT_CHAIN_PREFIX) {
        return Err(format!(
            "RESERVED_GRAPH_NAME: graph names starting with '{}' are reserved for read-audit chains",
            medulla_types_contract::contract::READ_AUDIT_CHAIN_PREFIX
        ));
    }
    if name.starts_with(medulla_types_contract::contract::OBSERVER_LOG_PREFIX) {
        return Err(format!(
            "RESERVED_GRAPH_NAME: graph names starting with '{}' are reserved for observer logs",
            medulla_types_contract::contract::OBSERVER_LOG_PREFIX
        ));
    }
    match RESERVED_RBAC_RESOURCE_PREFIXES
        .iter()
        .find(|prefix| name.starts_with(*prefix))
    {
        Some(prefix) => Err(format!(
            "RESERVED_GRAPH_NAME: graph names starting with '{prefix}' are reserved for \
             non-graph RBAC resources"
        )),
        None => Ok(()),
    }
}

/// Refuse the name of a new graph that is kept for another owner (MEDULLA-IDENTITY-R765.13).
///
/// A host and the engine look for the graphs of a tenant and for the graph of a branch under
/// names they build themselves. A caller whose verified tenant is `tenant` creates such a graph
/// only for that tenant, and with the type that records the tenant as the owner. The engine
/// creates the graph of a branch with the first write to the branch.
pub fn admit_new_graph_name(name: &str, graph_type: GraphType, tenant: &str) -> Result<(), String> {
    if medulla_mutation_types::branch::branch_base_graph(name).is_some() {
        return Err(format!(
            "RESERVED_GRAPH_NAME: '{name}' is the name of the graph of a branch, which the \
             engine creates with the first write to the branch"
        ));
    }
    match names_tenant(name, tenant) {
        None => Ok(()),
        Some(true) if graph_type == GraphType::Tenant => Ok(()),
        Some(_) => Err(format!(
            "RESERVED_GRAPH_NAME: '{name}' has the form of a tenant's own graph; a member of \
             that tenant creates it with the graph type Tenant"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: MEDULLA-IDENTITY-R765.13
    #[test]
    fn a_new_graph_takes_no_name_that_is_kept_for_another_owner() {
        let admit = |name: &str, graph_type| admit_new_graph_name(name, graph_type, "Acme Corp");
        for name in ["tenant__Acme-20Corp____commons__", "tenant__Acme-20Corp"] {
            admit(name, GraphType::Tenant).unwrap();
            for other in [GraphType::Global, GraphType::Team, GraphType::Agent] {
                let refused = admit(name, other).unwrap_err();
                assert!(refused.starts_with("RESERVED_GRAPH_NAME"), "{refused}");
            }
        }
        for (name, graph_type) in [
            ("tenant__acme____commons__", GraphType::Tenant),
            ("tenant__acme__default", GraphType::Global),
            ("tenant__Acme Corp", GraphType::Tenant),
            ("tenant__", GraphType::Tenant),
            ("notes~branch~0123456789abcdef", GraphType::Agent),
        ] {
            let refused = admit(name, graph_type).unwrap_err();
            assert!(refused.starts_with("RESERVED_GRAPH_NAME"), "{refused}");
        }
        for name in ["notes", "__control__", "tenants", "notes~branch~01"] {
            admit(name, GraphType::Global).unwrap();
        }
    }

    #[test]
    fn reserved_rbac_resource_prefixes_are_not_graph_names() {
        let err = validate_graph_name("foreign-source:worker1/remote_docs").unwrap_err();
        assert!(err.starts_with("RESERVED_GRAPH_NAME"), "{err}");
        assert!(validate_graph_name("foreign-sources-graph").is_ok());
        assert!(validate_graph_name("__commons__").is_ok());
        // MEDULLA-IDENTITY-R023.5: a read-audit chain's name is never a graph's.
        let err = validate_graph_name("read-audit:tenant/__commons__").unwrap_err();
        assert!(err.starts_with("RESERVED_GRAPH_NAME"), "{err}");
        // MEDULLA-IDENTITY-R023.16: an observer log's name is never a graph's.
        let err = validate_graph_name("observer-log:tenant").unwrap_err();
        assert!(err.starts_with("RESERVED_GRAPH_NAME"), "{err}");
    }
}
