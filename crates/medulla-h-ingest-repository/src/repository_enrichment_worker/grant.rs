//! Exact-graph RBAC grant for the in-process repository enrichment consumer.

use medulla_isolation::isolation::IsolationLayer;

#[cfg(any(test, not(feature = "raft")))]
pub const SERVICE_ACTOR: &str = "service:repository-enrichment-v1";

#[cfg(any(test, not(feature = "raft")))]
fn role_for(graph: &str) -> String {
    format!("repository-enrichment:{graph}")
}

#[cfg(any(test, not(feature = "raft")))]
/// Grant only the graph named by a verified, held enrichment outbox lease.
/// Idempotent across retries and restart; never consumes an unbootstrapped
/// identity policy.
pub fn ensure(isolation: &mut IsolationLayer, graph: &str) -> Result<(), String> {
    if isolation.identity_bootstrap_pending() {
        return Err("REPOSITORY_ENRICHMENT_POLICY_UNBOOTSTRAPPED".into());
    }
    medulla_server_api_knob_config::service_grant::ensure_exact_graph_grant(
        isolation,
        graph,
        SERVICE_ACTOR,
        role_for(graph),
    )
}

fn retained_source_matches(
    retained: &medulla_store::redb_store::enrichment_budget::RepositoryEnrichmentPolicyRevision,
    proposal: &medulla_compute::parser::enrichment_reactivation::BudgetRevisionProposal,
) -> bool {
    retained.schema_version == 1
        && retained.tenant_id == proposal.tenant_id
        && retained.graph == proposal.graph
        && retained.repository_id == proposal.repository_id
        && retained.source_envelope == proposal.source_envelope
        && retained.snapshot_digest == proposal.source_snapshot_digest
        && retained.policy_digest == proposal.prior_policy_digest
        && retained.sequence == proposal.expected_policy_sequence
}

fn retained_budget_allows(
    retained: &medulla_store::redb_store::enrichment_budget::RepositoryEnrichmentPolicyRevision,
    proposal: &medulla_compute::parser::enrichment_reactivation::BudgetRevisionProposal,
) -> bool {
    retained.max_total_units > 0
        && retained.total_budget_units < proposal.replacement_total_units
        && retained.max_total_units >= proposal.replacement_total_units
}

fn caller_has_authority(
    verified: &medulla_server_api_knob_config::authority_context::VerifiedRequestContext,
    isolation: &IsolationLayer,
    graph_type: medulla_protocol_types_result_contract::support_04::GraphType,
    graph_owner: Option<&str>,
    proposal: &medulla_compute::parser::enrichment_reactivation::BudgetRevisionProposal,
) -> bool {
    use medulla_compute::parser::enrichment_reactivation::TOP_UP_ACTION;
    verified.allows_action(TOP_UP_ACTION)
        && medulla_server_auth::access::principal_may_access(
            isolation,
            verified.agent_id(),
            &proposal.graph,
            graph_type,
            graph_owner,
            medulla_identity_core_types::acl::AccessCheck::Write,
        )
        && verified.tenant() == proposal.tenant_id
        && verified.principal_persistence_id() == proposal.caller_subject
        && verified.idempotency_key() == proposal.idempotency_key
        && proposal.verified_action == TOP_UP_ACTION
}

/// Bind a proposed top-up record to the authenticated request, exact graph
/// Write RBAC, and the committed source policy before a Raft proposal. The
/// caller must fetch `retained` from persistence; only the follower's atomic
/// compare and swap makes that read authoritative at commit time.
#[allow(dead_code)]
pub fn bind_top_up_identity(
    verified: &medulla_server_api_knob_config::authority_context::VerifiedRequestContext,
    isolation: &IsolationLayer,
    graph_type: medulla_protocol_types_result_contract::support_04::GraphType,
    graph_owner: Option<&str>,
    retained: &medulla_store::redb_store::enrichment_budget::RepositoryEnrichmentPolicyRevision,
    proposal: &medulla_compute::parser::enrichment_reactivation::BudgetRevisionProposal,
    replacement: &medulla_work_types_orchestration::native_control::EnrichmentBudgetCheckpoint,
) -> Result<medulla_store::redb_store::enrichment_budget::RepositoryEnrichmentPolicyRevision, String>
{
    use medulla_compute::parser::enrichment_reactivation::TOP_UP_ACTION;
    if !caller_has_authority(verified, isolation, graph_type, graph_owner, proposal)
        || proposal.next_policy_sequence
            != proposal
                .expected_policy_sequence
                .checked_add(1)
                .ok_or("CONFLICT: repository enrichment policy sequence overflow")?
        || replacement.tenant_id != proposal.tenant_id
        || replacement.source_envelope != proposal.new_source_envelope
        || replacement.total_budget_units != proposal.replacement_total_units
        || !retained_source_matches(retained, proposal)
        || !retained_budget_allows(retained, proposal)
    {
        return Err("ACCESS_DENIED: repository enrichment top-up caller is not verified".into());
    }
    Ok(
        medulla_store::redb_store::enrichment_budget::RepositoryEnrichmentPolicyRevision {
            schema_version: 1,
            tenant_id: proposal.tenant_id.clone(),
            graph: proposal.graph.clone(),
            repository_id: proposal.repository_id.clone(),
            source_envelope: proposal.new_source_envelope.clone(),
            snapshot_digest: replacement.snapshot_digest.clone(),
            policy_digest: proposal.replacement_policy_digest.clone(),
            total_budget_units: replacement.total_budget_units,
            max_total_units: retained.max_total_units,
            sequence: proposal.next_policy_sequence,
            prior_source_envelope: Some(proposal.source_envelope.clone()),
            prior_snapshot_digest: Some(proposal.source_snapshot_digest.clone()),
            prior_policy_digest: Some(proposal.prior_policy_digest.clone()),
            caller_subject: Some(verified.principal_persistence_id()),
            verified_action: Some(TOP_UP_ACTION.into()),
            idempotency_key: Some(verified.idempotency_key().into()),
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use medulla_identity_core_types::acl::AgentIdentity;
    use medulla_identity_core_types::acl::AgentRole;
    use medulla_identity_core_types::acl::Grant;
    use medulla_identity_core_types::acl::GrantEffect;
    use medulla_identity_core_types::acl::RbacAction;
    use medulla_identity_core_types::acl::ResourceSelector;
    use medulla_identity_core_types::acl::Role;
    use medulla_isolation::isolation::AccessLevel;
    use medulla_protocol_types_result_contract::support_04::GraphType;

    #[test]
    fn top_up_identity_requires_exact_verified_scope_subject_and_key() {
        use medulla_compute::parser::enrichment_reactivation::BudgetRevisionProposal;
        use medulla_compute::parser::enrichment_reactivation::TOP_UP_ACTION;
        use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;
        let verified = VerifiedRequestContext::verified_for_test_with_scopes(
            "operator",
            "tenant-a",
            &[TOP_UP_ACTION],
        );
        let proposal = BudgetRevisionProposal {
            tenant_id: "tenant-a".into(),
            graph: "graph-a".into(),
            repository_id: "repo".into(),
            source_envelope: "source-one".into(),
            source_snapshot_digest: "a".repeat(64),
            prior_policy_digest: "b".repeat(64),
            replacement_policy_digest: "c".repeat(64),
            replacement_total_units: 14,
            new_source_envelope: "source-two".into(),
            expected_policy_sequence: 0,
            next_policy_sequence: 1,
            caller_subject: verified.principal_persistence_id(),
            verified_action: TOP_UP_ACTION.into(),
            idempotency_key: verified.idempotency_key().into(),
        };
        let checkpoint =
            medulla_work_types_orchestration::native_control::EnrichmentBudgetCheckpoint {
                schema_version: 1,
                tenant_id: "tenant-a".into(),
                snapshot_digest: "d".repeat(64),
                source_envelope: "source-two".into(),
                next_index: 1,
                page_number: 1,
                reserved_units: 6,
                spent_units: 0,
                remaining_units: 8,
                total_budget_units: 14,
                last_page_key: String::new(),
            };
        let retained =
            medulla_store::redb_store::enrichment_budget::RepositoryEnrichmentPolicyRevision {
                schema_version: 1,
                tenant_id: proposal.tenant_id.clone(),
                graph: proposal.graph.clone(),
                repository_id: proposal.repository_id.clone(),
                source_envelope: proposal.source_envelope.clone(),
                snapshot_digest: proposal.source_snapshot_digest.clone(),
                policy_digest: proposal.prior_policy_digest.clone(),
                total_budget_units: 10,
                max_total_units: 14,
                sequence: 0,
                prior_source_envelope: None,
                prior_snapshot_digest: None,
                prior_policy_digest: None,
                caller_subject: None,
                verified_action: None,
                idempotency_key: None,
            };
        let mut isolation = IsolationLayer::new();
        isolation
            .try_register_agent(AgentIdentity {
                agent_id: "operator".into(),
                role: AgentRole::Agent,
                teams: Vec::new(),
                roles: Vec::new(),
            })
            .unwrap();
        isolation.try_add_role(Role::new("top-up-writer")).unwrap();
        isolation
            .try_add_grant(Grant {
                role: "top-up-writer".into(),
                resource: ResourceSelector::Graph("graph-a".into()),
                action: RbacAction::Write,
                effect: GrantEffect::Allow,
            })
            .unwrap();
        let mut identity = isolation.get_identity("operator").unwrap();
        identity.roles.push("top-up-writer".into());
        isolation.try_register_agent(identity).unwrap();
        let bind =
            |context: &VerifiedRequestContext,
             proposed: &BudgetRevisionProposal,
             policy: &medulla_store::redb_store::enrichment_budget::RepositoryEnrichmentPolicyRevision,
             rules: &IsolationLayer| {
                bind_top_up_identity(
                    context,
                    rules,
                    GraphType::Global,
                    None,
                    policy,
                    proposed,
                    &checkpoint,
                )
            };
        let row = bind(&verified, &proposal, &retained, &isolation).unwrap();
        assert_eq!(
            row.caller_subject.as_deref(),
            Some(verified.principal_persistence_id().as_str())
        );
        let mut mismatched = retained.clone();
        mismatched.schema_version = 2;
        assert!(bind(&verified, &proposal, &mismatched, &isolation).is_err());
        mismatched = retained.clone();
        mismatched.tenant_id = "tenant-b".into();
        assert!(bind(&verified, &proposal, &mismatched, &isolation).is_err());
        mismatched = retained.clone();
        mismatched.graph = "graph-b".into();
        assert!(bind(&verified, &proposal, &mismatched, &isolation).is_err());
        mismatched = retained.clone();
        mismatched.repository_id = "other-repo".into();
        assert!(bind(&verified, &proposal, &mismatched, &isolation).is_err());
        mismatched = retained.clone();
        mismatched.source_envelope = "other-source".into();
        assert!(bind(&verified, &proposal, &mismatched, &isolation).is_err());
        mismatched = retained.clone();
        mismatched.snapshot_digest = "e".repeat(64);
        assert!(bind(&verified, &proposal, &mismatched, &isolation).is_err());
        mismatched = retained.clone();
        mismatched.policy_digest = "f".repeat(64);
        assert!(bind(&verified, &proposal, &mismatched, &isolation).is_err());
        mismatched = retained.clone();
        mismatched.sequence = 1;
        assert!(bind(&verified, &proposal, &mismatched, &isolation).is_err());
        let no_grant = VerifiedRequestContext::verified_for_test_with_scopes(
            "operator",
            "tenant-a",
            &["kg:write"],
        );
        assert!(bind(&no_grant, &proposal, &retained, &isolation).is_err());
        let mut forged = proposal.clone();
        forged.caller_subject = "attacker".into();
        assert!(bind(&verified, &forged, &retained, &isolation).is_err());
        forged = proposal.clone();
        forged.idempotency_key = "another-request".into();
        assert!(bind(&verified, &forged, &retained, &isolation).is_err());
        let mut revoked = IsolationLayer::new();
        revoked
            .try_register_agent(AgentIdentity {
                agent_id: "operator".into(),
                role: AgentRole::Agent,
                teams: Vec::new(),
                roles: Vec::new(),
            })
            .unwrap();
        assert!(bind(&verified, &proposal, &retained, &revoked).is_err());
        ensure(&mut revoked, "graph-b").unwrap();
        assert!(bind(&verified, &proposal, &retained, &revoked).is_err());
        let mut old = retained.clone();
        old.max_total_units = 0;
        assert!(bind(&verified, &proposal, &old, &isolation).is_err());
        old.max_total_units = 13;
        assert!(bind(&verified, &proposal, &old, &isolation).is_err());
        let mut legacy = serde_json::to_value(&retained).unwrap();
        legacy.as_object_mut().unwrap().remove("max_total_units");
        let legacy_bytes = rmp_serde::to_vec_named(&legacy).unwrap();
        let legacy: medulla_store::redb_store::enrichment_budget::RepositoryEnrichmentPolicyRevision =
            rmp_serde::from_slice(&legacy_bytes).unwrap();
        assert_eq!(legacy.max_total_units, 0);
        assert!(bind(&verified, &proposal, &legacy, &isolation).is_err());
    }

    #[test]
    fn service_grant_is_idempotent_and_exact_graph() {
        let mut isolation = medulla_server_api::state::ServerState::test_isolation("admin");
        ensure(&mut isolation, "code-a").unwrap();
        ensure(&mut isolation, "code-a").unwrap();
        assert!(isolation.check_access(
            SERVICE_ACTOR,
            "code-a",
            GraphType::Global,
            None,
            AccessLevel::Write
        ));
        assert!(!isolation.check_access(
            SERVICE_ACTOR,
            "code-b",
            GraphType::Global,
            None,
            AccessLevel::Write
        ));
        assert_eq!(
            isolation.get_identity(SERVICE_ACTOR).unwrap().roles,
            ["repository-enrichment:code-a"]
        );
    }
}
