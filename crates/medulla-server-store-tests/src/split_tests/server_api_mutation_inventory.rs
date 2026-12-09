//! Cross-crate check: the server-api mutation ledger against raft's native consensus methods (moved up from
//! medulla-server-api because it needs medulla-raft; MEDULLA-CONTRACT-R056).
#[cfg(feature = "raft")]
use medulla_server_mutation::{mutation::plan, mutation::plan::*};

/// Clustered admission has no deferred mutation family. The union of the
/// graph state-machine gateway, bounded native commands, specialized governed
/// envelope/modality commands, self-routed admin handlers, and process
/// shutdown exactly equals the current mutating capability ledger.
#[cfg(feature = "raft")]
#[test]
fn clustered_mutation_inventory_is_complete() {
    use std::collections::BTreeSet;

    let expected: BTreeSet<&'static str> = medulla_capabilities::method_policy_entries()
        .filter(|(_, policy, _)| policy.mutates)
        .map(|(name, _, _)| name)
        .collect();
    let mut covered: BTreeSet<&'static str> = GATEWAY_ROUTED.iter().copied().collect();
    covered.extend(
        medulla_raft_command::command::NATIVE_CONSENSUS_METHODS
            .iter()
            .copied(),
    );
    covered.extend(CONSENSUS_FANOUT_METHODS.iter().copied());
    covered.extend(SELF_ROUTED_ADMIN_METHODS.iter().copied());
    covered.extend(plan::LOCAL_ONLY_METHODS.iter().copied());
    covered.insert("ApplyChangeEnvelope");
    // Drafts become ApplyChangeEnvelope(s) at the request boundary, before
    // consensus routing, so the cluster sees only the governed form.
    covered.insert("ApplyChangeEnvelopeDraft");
    covered.insert("ApplyChangeEnvelopeDrafts");
    covered.insert("SourceIngest");
    covered.insert("IndexRepository");
    covered.insert("EnrichDocument");
    covered.insert("OntologySample");
    covered.insert("ProposalRevise");
    covered.insert("CompetencyCheck");
    covered.insert("SemanticEnrich");
    covered.insert("MeetingSummaryCommit");
    covered.insert("MeetingSummaryContext");
    covered.insert("MeetingTranscriptRevision");
    covered.insert("DocumentDelete");
    covered.insert("VerifyIngestReadback");
    covered.insert("DataPrepDeclare");
    covered.insert("LineageIngest");
    covered.insert("ServedModality");
    covered.insert("Shutdown");
    covered.insert("KgDelegate");
    // RF-020's four agent layers are no longer inserted here: X7 gave them
    // the typed `LOCAL_ONLY_METHODS` classification they always had in
    // substance, so `plan::LOCAL_ONLY_METHODS` above already covers them
    // and a second, silent insert would hide a future regression in it.
    // RF-019. Self-routes in router.rs and commits into its own semantic
    // owner through `medulla-transaction`, so it never reaches a
    // `NativeMutationCommand` or the gateway -- same reason as the four
    // agent layers above.
    covered.insert("SemanticIndex");
    covered.insert("PlacementAdmin");
    // Self-translates into a gateway-routed `Method::AddNode` before this
    // classifier ever runs on it -- see `cluster_mutation_route`'s
    // `RegisterServer` arm (`VolatileControl`) for the full explanation.
    covered.insert("RegisterServer");
    // Same self-translation into gateway-routed graph primitives.
    covered.insert("FleetCatalog");
    covered.insert("PolicyEvolution");
    covered.insert("TelemetryDerive");
    covered.insert("IncidentRecordAnomaly");
    covered.insert("IncidentCorrelate");
    covered.insert("IncidentSetStatus");
    covered.insert("QualityRulePut");
    covered.insert("ClassificationClaim");
    covered.insert("Glossary");
    covered.insert("Stewardship");
    covered.insert("DashboardAsset");
    covered.insert("RecordRelease");
    covered.insert("RecordGateVerdict");
    covered.insert("RecordDeployment");
    covered.insert("DeployRecordPut");
    covered.insert("GoalControl");
    covered.insert("ConnectorRunRecord");
    covered.insert("SourceConnectionControl");
    covered.insert("SourceMappingControl");
    covered.insert("GoalPut");
    covered.insert("ProjectModeSet");
    covered.insert("ProposalPut");
    covered.insert("LandingPolicyPut");
    covered.insert("FileDefect");
    covered.insert("DeliveryOpen");
    covered.insert("DeliveryFeedback");
    covered.insert("DeliveryReport");
    covered.insert("DeliveryStop");
    covered.insert("DeliveryRetry");
    covered.insert("DeliveryRespond");
    covered.insert("TriageDefect");
    covered.insert("SchemaRepairPropose");
    covered.insert("SchemaRepairApprove");
    covered.insert("TransitionDefect");
    covered.insert("ProposalDecide");
    covered.insert("ActionRegister");
    covered.insert("ActionSubmit");
    // Each translates into gateway-routed graph writes before consensus routing
    // (see their NON_GATEWAY_COORDINATED reasons): a credential use receipt node,
    // one run-bound visual observation, and the memory snapshot sync, which the
    // router commits as the engine-internal `SyncMemorySnapshotStore`.
    covered.insert("CredentialReceipt");
    covered.insert("PutObservation");
    covered.insert("SyncMemorySnapshot");
    // State-changing methods the router serves before consensus routing, each with its own
    // owner transaction instead of a gateway `MutationBatch` (their NON_GATEWAY_COORDINATED
    // reasons name the owner): one observer event in the tenant's redb log, one staged RDF
    // chunk in the store's staging directory, and the staged commit as ordered segments in one
    // owner transaction.
    covered.insert("ObserverAppend");
    covered.insert("RdfStageChunk");
    covered.insert("RdfStageCommit");

    let missing: Vec<_> = expected.difference(&covered).copied().collect();
    let stale: Vec<_> = covered.difference(&expected).copied().collect();
    assert!(
        missing.is_empty() && stale.is_empty(),
        "cluster mutation inventory drift: missing={missing:?}, stale={stale:?}"
    );

    // The same discriminator explained on `SELF_ROUTED_ADMIN_METHODS`: NOT
    // ALSO present in `raft::NATIVE_CONSENSUS_METHODS`, or `cluster_mutation_route`
    // would be ambiguous about which route wins.
    let native_consensus: BTreeSet<&'static str> =
        medulla_raft_command::command::NATIVE_CONSENSUS_METHODS
            .iter()
            .copied()
            .collect();
    for name in SELF_ROUTED_ADMIN_METHODS
        .iter()
        .chain(plan::LOCAL_ONLY_METHODS)
    {
        assert!(
            !native_consensus.contains(name),
            "'{name}' is both self-routed or local-only and in \
             raft::NATIVE_CONSENSUS_METHODS -- cluster_mutation_route would be ambiguous"
        );
    }
}

/// The mutation inventory lists the bundle import and no other bundle method
/// (MEDULLA-DURABLE-KERNEL-R877.4).
// spec: MEDULLA-DURABLE-KERNEL-R877.4
#[test]
fn bundle_import_is_classified_as_a_write() {
    use medulla_protocol_types::protocol::Method;
    use medulla_types::knowledge_bundle::BundleOnConflict;
    let import = Method::BundleImport {
        bundle_ref: "cas:sha256:00".to_string(),
        target_graph_prefix: String::new(),
        on_conflict: BundleOnConflict::Refuse,
    };
    let export = Method::BundleExport {
        graphs: vec!["g".to_string()],
        include_embeddings: true,
        include_documents: true,
    };
    assert!(medulla_server_auth::access::requires_write(&import));
    assert!(!medulla_server_auth::access::requires_write(&export));
    let mutating: Vec<&str> = medulla_capabilities::method_policy_entries()
        .filter(|(name, policy, _)| name.starts_with("Bundle") && policy.mutates)
        .map(|(name, _, _)| name)
        .collect();
    assert_eq!(mutating, ["BundleImport"]);
    let reading = medulla_capabilities::policy(&export);
    assert!(!reading.mutates);
    assert_eq!(reading.authz_action, "graph:read");
    assert_eq!(
        medulla_capabilities::policy(&import).authz_action,
        "graph:write"
    );
}
