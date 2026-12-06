//! Test-only helpers shared by crate unit-test modules.

/// Decode a successful raw typed server response in route-level tests.
#[cfg(feature = "server")]
pub fn decode_raw_response<T: serde::de::DeserializeOwned>(
    label: &str,
    response: medulla_protocol_types_result_contract::support_04::Response,
) -> T {
    assert!(
        response.error.is_none(),
        "{label} was refused: {:?} {:?}",
        response.error,
        response.error_detail
    );
    let Some(medulla_protocol_types_result_contract::support_04::ResultPayload::Raw(bytes)) =
        response.result
    else {
        panic!("{label} did not return a raw typed result");
    };
    rmp_serde::from_slice(&bytes).expect("decode raw typed server response")
}

#[cfg(test)]
#[test]
fn concurrent_temporary_paths_are_unique() {
    let paths = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..8)
            .map(|_| {
                scope.spawn(|| {
                    (0..256)
                        .map(|_| {
                            medulla_kernel::kernel::persistence::temp_dir(
                                "medulla-path",
                                "parallel",
                            )
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        workers
            .into_iter()
            .flat_map(|worker| worker.join().unwrap())
            .collect::<Vec<_>>()
    });
    let unique: std::collections::HashSet<_> = paths.iter().collect();
    assert_eq!(unique.len(), paths.len());
}

/// Common terminal fixture used by durable and transport retry identity tests.
#[cfg(any(feature = "server", feature = "redb"))]
pub fn terminal_method(
    lease_epoch: u64,
    fencing_token: u64,
) -> medulla_protocol_types::protocol::Method {
    medulla_protocol_types::protocol::Method::CommitWorkItemResult {
        tenant: "tenant-a".into(),
        work_item_id: "work-1".into(),
        worker_id: "worker-a".into(),
        lease_epoch,
        fencing_token,
        idempotency_key: "terminal-key".into(),
        outcome: "succeeded".into(),
        result_ref: Some("result:sha256:one".into()),
        outcome_extension: None,
        run_completion: None,
        error_ref: None,
        retryable: false,
        now_ms: 1_000,
    }
}

/// Add the Commons RBAC grant shared by authenticated protocol fixtures.
/// Keeping this beside the other shared fixtures lets query and wire tests reuse the
/// exact policy shape without copying an agent-registration block.
pub fn grant_commons_user(isolation: &mut medulla_isolation::isolation::IsolationLayer) {
    #[cfg(not(feature = "security"))]
    let _ = &isolation;
    #[cfg(feature = "security")]
    {
        use medulla_identity_core_types::acl::Grant;
        use medulla_identity_core_types::acl::GrantEffect;
        use medulla_identity_core_types::acl::RbacAction;
        use medulla_identity_core_types::acl::ResourceSelector;
        use medulla_identity_core_types::acl::Role;
        isolation.add_role(Role::new("commons-user"));
        let commons_graph = ResourceSelector::Graph("__commons__".to_string());
        for action in [RbacAction::Read, RbacAction::Write] {
            isolation.add_grant(Grant {
                role: "commons-user".to_string(),
                resource: commons_graph.clone(),
                action,
                effect: GrantEffect::Allow,
            });
        }
    }
}

/// Register a non-System fixture principal with the shared Commons role.
/// Both query and protocol round-trip tests use this helper; the caller
/// remains responsible for choosing the principal's identity and any
/// additional roles required by its scenario.
pub fn register_commons_agent(
    isolation: &mut medulla_isolation::isolation::IsolationLayer,
    agent_id: &str,
) {
    isolation.register_agent(medulla_identity_core_types::acl::AgentIdentity {
        agent_id: agent_id.to_string(),
        role: medulla_identity_core_types::acl::AgentRole::Agent,
        teams: Vec::new(),
        #[cfg(feature = "security")]
        roles: vec!["commons-user".to_string()],
        #[cfg(not(feature = "security"))]
        roles: Vec::new(),
    });
}
