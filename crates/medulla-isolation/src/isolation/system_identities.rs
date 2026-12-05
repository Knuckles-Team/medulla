//! The guard on `System` identities (MEDULLA-IDENTITY-R760.1).
//!
//! `System` bypasses every grant and row rule, so only the engine core holds it: the one
//! bootstrap identity and the anonymous local owner. A registration that arrives as a request
//! never creates one, and the bootstrap path creates one only while the bootstrap is pending.

#[cfg(all(test, feature = "security"))]
mod tests {
    use super::super::IsolationLayer;
    use medulla_identity_core_types::acl::{AgentIdentity, AgentRole};

    fn identity(agent_id: &str, role: AgentRole) -> AgentIdentity {
        AgentIdentity {
            agent_id: agent_id.into(),
            role,
            teams: Vec::new(),
            roles: Vec::new(),
        }
    }

    // spec: MEDULLA-IDENTITY-R760.1
    #[test]
    fn only_engine_root_and_the_anonymous_owner_are_system() {
        let mut layer = IsolationLayer::new();
        assert!(layer.system_agent_ids().is_empty());
        layer
            .try_bootstrap_system_identity(identity("engine-root", AgentRole::System))
            .unwrap();
        assert_eq!(layer.system_agent_ids(), vec!["engine-root".to_string()]);
        for service in [
            "engine:commons-reconcile",
            "service:product-steward-delegate",
        ] {
            let refused =
                layer.try_register_agent_from_request(identity(service, AgentRole::System));
            assert!(refused.is_err(), "{service} must not become System");
        }
        layer
            .try_register_agent_from_request(identity("worker", AgentRole::Agent))
            .unwrap();
        let second =
            layer.try_bootstrap_system_identity(identity("engine:other", AgentRole::System));
        assert!(
            second.is_err(),
            "the bootstrap creates one System identity once"
        );
        assert_eq!(layer.system_agent_ids(), vec!["engine-root".to_string()]);
    }
}
