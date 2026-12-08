//! The graph access of the projection actor: exactly one pack graph per bound
//! connector (PB1).
//!
//! The standing grant names the fixed service principal [`PROJECTION_ACTOR`].
//! The pack projection itself now commits as the principal that imported the
//! pack (MEDULLA-PLACEMENT-R790.3), and the native-component worker still
//! signs as this fixed identity; the grant mechanism survives both until the
//! R762 sweep removes it. Through the same mutation gateway
//! and RBAC check as any caller -- no bypass, and not a System identity. What
//! it may write is one engine-provisioned role per pack graph,
//! `pack-projection:<graph>`, granting Read and Write on that exact graph
//! (never a `pack__*` pattern). The grant is asserted by the worker for the
//! connector of the outbox row it is projecting, and only once that
//! connector has a committed head -- i.e. only after an authorized import --
//! so there is no window between import and first projection to lose. It
//! mirrors the tenant-graph provisioning the engine already does at graph
//! creation (`provision_tenant_graph_access`). The principal that holds the
//! grant is the principal the worker's writes are verified as.
//!
//! An empty policy awaiting its signer-backed System bootstrap is never
//! touched: registering an identity there would consume the bootstrap.

use medulla_isolation::isolation::IsolationLayer;
use medulla_server_api_knob_config::service_grant::ServiceGraphGrant;

/// The service name the projection worker signs its writes as. Distinct from
/// the outbox consumer id (`worker::CONSUMER`), which names a cursor and was
/// renamed with the import topic; the signing identity holds the grants and
/// must not move with it.
pub(crate) const PROJECTION_SERVICE: &str = "connector-pack-projection";
/// The fixed service principal the projection worker writes as.
pub(crate) const PROJECTION_ACTOR: &str = "service:connector-pack-projection";

/// The graph that records the glossary terms packs define
/// (MEDULLA-FEDERATED-QUERY-R058.9); the actor holds one exact-graph grant on it
/// beside the pack graphs.
pub(crate) const COMMONS_GRAPH: &str = "__commons__";

const GRANT: ServiceGraphGrant<'static> = ServiceGraphGrant {
    actor: PROJECTION_ACTOR,
    role_prefix: "pack-projection",
    unbootstrapped: "PACK_PROJECTION_POLICY_UNBOOTSTRAPPED",
};

/// Let [`PROJECTION_ACTOR`] read and write exactly `graph`. Idempotent: an
/// already-provisioned grant writes nothing.
pub(crate) fn ensure(isolation: &mut IsolationLayer, graph: &str) -> Result<(), String> {
    GRANT.ensure(isolation, graph)
}

#[cfg(test)]
mod tests {
    use super::*;
    use medulla_isolation::isolation::AccessLevel;
    use medulla_protocol_types_result_contract::support_04::GraphType;

    fn policy() -> IsolationLayer {
        medulla_server_api::state::ServerState::test_isolation("pack-grant-admin")
    }

    fn may_write(isolation: &IsolationLayer, graph: &str) -> bool {
        isolation.check_access(
            PROJECTION_ACTOR,
            graph,
            GraphType::Global,
            None,
            AccessLevel::Write,
        )
    }

    // spec: MEDULLA-TYPED-PACKS-R074
    #[test]
    fn the_projection_actor_writes_only_the_pack_graph_it_was_granted() {
        let mut isolation = policy();
        ensure(&mut isolation, "pack__aaaa").unwrap();
        ensure(&mut isolation, "pack__aaaa").unwrap();
        assert!(may_write(&isolation, "pack__aaaa"));
        assert!(!may_write(&isolation, "pack__bbbb"), "another pack's graph");
        assert!(!may_write(&isolation, "__commons__"));
        assert_eq!(
            isolation.get_identity(PROJECTION_ACTOR).unwrap().roles,
            ["pack-projection:pack__aaaa"]
        );
    }

    #[test]
    fn the_granted_principal_is_the_principal_the_worker_signs_as() {
        // The worker's own signing context, not a re-derivation of it: the
        // outbox consumer id was renamed once and the signer silently moved
        // with it, leaving every projection denied on its pack graph. The pack
        // projection itself now acts as the pack's importer
        // (MEDULLA-PLACEMENT-R790.3); this fixed identity — the grant's
        // subject — survives for the native-component worker until the R762
        // sweep, and the standing grant is kept beside it.
        let signer = super::super::worker::service_context_for(
            &medulla_server_api_knob_config::server_context::ServerContext::fixture(),
            super::super::worker::CONSUMER,
            "record-1",
        )
        .unwrap();
        assert_eq!(signer.agent_id(), PROJECTION_ACTOR);
        assert_ne!(super::super::worker::CONSUMER, PROJECTION_SERVICE);
    }

    #[test]
    fn an_unbootstrapped_policy_is_never_consumed() {
        let mut isolation = IsolationLayer::new();
        assert!(isolation.identity_bootstrap_pending());
        let error = ensure(&mut isolation, "pack__aaaa").unwrap_err();
        assert!(
            error.starts_with("PACK_PROJECTION_POLICY_UNBOOTSTRAPPED"),
            "{error}"
        );
        assert!(isolation.identity_bootstrap_pending());
    }
}
