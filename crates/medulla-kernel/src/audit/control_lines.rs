//! Audit lines for the durable admin, ledger and graph-schema methods.
//!
//! Free functions in their own module rather than closures inside
//! `audit::audit_line`: that function already holds a dozen of them, and each
//! one is a statement, a local and a call it has no room for.

use sha2::{Digest, Sha256};

use crate::protocol::Method;

pub(super) fn admin_audit_line(method: &Method) -> Option<String> {
    match method {
        // ── W1c: close the 9-method audit/CDC-visibility gap. These durable
        // admin/ledger methods previously fell through to `_ => return None`
        // (never chained into the tamper-evident audit log) despite being
        // GraphRedb-durable and GATEWAY_ROUTED. Each line below is a canonical,
        // deterministic "who/what" summary (the chain's `graph`+`seq` already
        // bind the "who" via the durable-commit call site; `redb_store`'s
        // `(graph, seq)` key plus the chain hash supply the "when"/ordering). ──
        // MEDULLA-OBSERVE-R010.1: the on-demand profile is audited by its capability row.
        Method::Profile { kind, seconds } => Some(format!(
            "PROFILE|{}|{seconds}",
            match kind {
                medulla_types_contract::introspect::ProfileKind::Stacks => "stacks",
                medulla_types_contract::introspect::ProfileKind::TaskDump => "task_dump",
            }
        )),
        Method::FromMsgpack { msgpack } => Some(format!(
            "FROM_MSGPACK|sha256:{}",
            hex::encode(Sha256::digest(msgpack))
        )),
        Method::Reconcile {
            graph_name,
            msgpack,
        } => Some(format!(
            "RECONCILE|{graph_name}|sha256:{}",
            hex::encode(Sha256::digest(msgpack))
        )),
        Method::ApplyMultisigMutation {
            signatures,
            threshold,
            mutation_type,
            query,
        } => Some(format!(
            "APPLY_MULTISIG_MUTATION|{mutation_type}|threshold={threshold}|signers={}|sha256:{}",
            signatures.len(),
            hex::encode(Sha256::digest(query.as_bytes()))
        )),
        // W2.5 fleet server registry: this variant self-translates into `Method::AddNode`
        // in `dispatch.rs` BEFORE ever reaching a durable commit (mirroring
        // `ApplyMultisigMutation` above, which translates into `ApplyMutation`), so the
        // REAL audit line durable-committed for a registration is `ADD_NODE|srv:<name>`
        // (AddNode's own arm above). This arm is defense-in-depth only, matching
        // `ApplyMultisigMutation`'s precedent.
        Method::RegisterServer { name, .. } => Some(format!("REGISTER_SERVER|srv:{name}")),
        #[cfg(feature = "shacl")]
        Method::IcvConfigure { graph, mode, .. } => Some(format!(
            "ICV_CONFIGURE|{}|{mode}",
            graph.as_deref().unwrap_or("<default>")
        )),
        _ => op_family_audit_line(method),
    }
}

// X9. The line names WHAT was done and to WHICH keyed source, and nothing
// else: the documents themselves are graph content, and an audit line is
// not a place to copy them.
/// Defense-in-depth, like `REGISTER_SERVER` above, for the op families whose
/// writes lower into graph primitives: a fleet catalog (EH-345) write lowers
/// into one `CREATE_NODE_IF_ABSENT`/`CAS_NODE` line and a policy-evolution
/// (EH-346/EH-347) write into one `CREATE_NODE_IF_ABSENT` line, which are the
/// durable ones. Reads are never audited, and a record body is graph content,
/// never copied here.
fn op_family_audit_line(method: &Method) -> Option<String> {
    let (family, mutation, name) = match method {
        Method::FleetCatalog { op } => ("FLEET_CATALOG", op.is_mutation(), op.name()),
        Method::PolicyEvolution { op } => ("POLICY_EVOLUTION", op.is_mutation(), op.name()),
        _ => return rbac_elevation_audit_line(method),
    };
    mutation.then(|| format!("{family}|{name}"))
}

/// EH-404: defense-in-depth marker. An elevation never reaches a graph
/// commit; its durable record is the hash-chained audit trail inside the
/// elevation ledger, written in the same rbac.redb transaction as the
/// transition. Reads are never audited.
fn rbac_elevation_audit_line(method: &Method) -> Option<String> {
    let Method::RbacElevation { op, .. } = method else {
        return telemetry_derive_audit_line(method);
    };
    op.is_mutation().then(|| {
        format!(
            "RBAC_ELEVATION|{}|{}",
            op.name(),
            op.elevation_id().unwrap_or_default()
        )
    })
}

/// EH-408/EH-409: defense-in-depth, like `FLEET_CATALOG` -- a derivation lowers
/// into exactly one `BATCH_UPDATE` line against the request graph, which is the
/// durable one. The line names the window, never the telemetry.
fn telemetry_derive_audit_line(method: &Method) -> Option<String> {
    let Method::TelemetryDerive { from_ms, to_ms, .. } = method else {
        return incident_audit_line(method);
    };
    Some(format!("TELEMETRY_DERIVE|{from_ms}|{to_ms}"))
}

/// MEDULLA-UNIFIED-DATA-PLANE-R760.3: defense-in-depth, like `TELEMETRY_DERIVE` --
/// an incident write lowers into one `BATCH_UPDATE` line against the request
/// graph, which is the durable one. The line names the call, never the evidence.
fn incident_audit_line(method: &Method) -> Option<String> {
    match method {
        Method::IncidentRecordAnomaly { window_ms, .. } => {
            Some(format!("INCIDENT_RECORD_ANOMALY|{window_ms}"))
        }
        Method::IncidentCorrelate {
            anomalies,
            window_ms,
        } => Some(format!(
            "INCIDENT_CORRELATE|{}|{window_ms}",
            anomalies.len()
        )),
        Method::IncidentSetStatus {
            incident_id,
            status,
        } => Some(format!("INCIDENT_SET_STATUS|{incident_id}|{status:?}")),
        // MEDULLA-SDLC-R002.3: the line names the record, never its digests.
        Method::RecordRelease { release } => Some(format!(
            "RECORD_RELEASE|{}|{}",
            release.repo, release.version
        )),
        // MEDULLA-SCM-R008: the line names the changeset, the gate and the verdict, never the digests.
        Method::RecordGateVerdict {
            changeset,
            gate_id,
            verdict,
            ..
        } => Some(format!(
            "RECORD_GATE_VERDICT|{changeset}|{gate_id}|{}",
            verdict.name()
        )),
        Method::RecordDeployment { deployment } => Some(format!(
            "RECORD_DEPLOYMENT|{}|{}",
            deployment.environment, deployment.workload
        )),
        // MEDULLA-SDLC-R002.7: the line names the plan and its target, never a node outcome.
        Method::DeployRecordPut { record } => Some(format!(
            "DEPLOY_RECORD_PUT|{}|{}",
            record.plan_digest, record.target
        )),
        // MEDULLA-DECISION-ENGINE-R901: the line names the operation and the goal, never the title.
        Method::GoalControl { op } => Some(format!("GOAL_CONTROL|{}|{}", op.name(), op.goal_id())),
        // MEDULLA-UNIFIED-DATA-PLANE-R790: the line names the run and its connection, never a count.
        Method::ConnectorRunRecord { run } => Some(format!(
            "CONNECTOR_RUN_RECORD|{}|{}",
            run.connection_id, run.run_id
        )),
        // MEDULLA-UNIFIED-DATA-PLANE-R791: the lines name the operation and the connection, never
        // a setting, a credential locator or a mapping.
        Method::SourceConnectionControl { op } => Some(format!(
            "SOURCE_CONNECTION_CONTROL|{}|{}",
            op.name(),
            op.connection_id()
        )),
        Method::SourceMappingControl { op } => Some(format!(
            "SOURCE_MAPPING_CONTROL|{}|{}",
            op.name(),
            op.connection_id()
        )),
        // MEDULLA-TYPED-PACKS-R652.3: the line names the op and the claim, never the evidence.
        Method::ClassificationClaim { op } => Some(match op {
            medulla_identity_types::classification::ClassificationClaimOp::Propose { claim } => {
                format!("CLASSIFICATION_CLAIM|propose|{}", claim.claim_id())
            }
            medulla_identity_types::classification::ClassificationClaimOp::Promote {
                claim_id,
                ..
            } => format!("CLASSIFICATION_CLAIM|promote|{claim_id}"),
            medulla_identity_types::classification::ClassificationClaimOp::Reject { claim_id } => {
                format!("CLASSIFICATION_CLAIM|reject|{claim_id}")
            }
        }),
        // MEDULLA-TYPED-PACKS-R801.3: the line names the op and the addressed IRI.
        Method::Glossary { op } => {
            use medulla_catalog_source_types::glossary::GlossaryOp;
            Some(match op.as_ref() {
                GlossaryOp::PutScheme { scheme, .. } => format!("GLOSSARY|put_scheme|{scheme}"),
                GlossaryOp::PutTerm { iri, .. } => format!("GLOSSARY|put_term|{iri}"),
                GlossaryOp::Transition { iri, .. } => format!("GLOSSARY|transition|{iri}"),
                GlossaryOp::Bind { term, .. } => format!("GLOSSARY|bind|{term}"),
                GlossaryOp::ProposeDescription { proposal } => {
                    format!("GLOSSARY|propose_description|{}", proposal.target)
                }
                GlossaryOp::ReviewDescription { proposal, .. } => {
                    format!("GLOSSARY|review_description|{proposal}")
                }
            })
        }
        // MEDULLA-IDENTITY-R753: the line names the client and the connector, never a secret.
        Method::CredentialReceipt { op } => {
            let medulla_identity_core_types_relations::credential_receipt::CredentialReceiptOp::Record {
                receipt,
            } = op.as_ref();
            Some(format!(
                "CREDENTIAL_RECEIPT|record|{}|{}",
                receipt.client, receipt.connector
            ))
        }
        // MEDULLA-TYPED-PACKS-R802.3: the line names the op and the node it addresses.
        Method::Stewardship { op } => {
            use medulla_catalog_source_types::stewardship::StewardshipOp;
            Some(match op.as_ref() {
                StewardshipOp::Assign { assignment } => {
                    format!("STEWARDSHIP|assign|{}", assignment.principal)
                }
                StewardshipOp::Revoke { assignment } => {
                    format!("STEWARDSHIP|revoke|{}", assignment.principal)
                }
                StewardshipOp::OpenChangeRequest { target, .. } => {
                    format!("STEWARDSHIP|open_change_request|{target}")
                }
                StewardshipOp::Review { request_id, .. } => {
                    format!("STEWARDSHIP|review|{request_id}")
                }
                StewardshipOp::Apply { request_id } => format!("STEWARDSHIP|apply|{request_id}"),
                StewardshipOp::Certify { asset, .. } => format!("STEWARDSHIP|certify|{asset}"),
                StewardshipOp::MarkCritical { element } => {
                    format!("STEWARDSHIP|mark_critical|{element}")
                }
                StewardshipOp::SetTrustFlag { asset, flag, .. } => {
                    format!("STEWARDSHIP|set_trust_flag|{asset}|{flag}")
                }
            })
        }
        // MEDULLA-TYPED-PACKS-R109.3: the line names the op and the dashboard id, never the body.
        Method::DashboardAsset { op } => {
            use medulla_types_contract::dashboard::DashboardAssetOp;
            Some(match op.as_ref() {
                DashboardAssetOp::Save { id, .. } => format!("DASHBOARD|save|{id}"),
                DashboardAssetOp::Share { id, .. } => format!("DASHBOARD|share|{id}"),
                DashboardAssetOp::Grant { id, grant } => {
                    format!("DASHBOARD|grant|{id}|{}", grant.principal_or_group)
                }
                DashboardAssetOp::Revoke {
                    id,
                    principal_or_group,
                } => format!("DASHBOARD|revoke|{id}|{principal_or_group}"),
                DashboardAssetOp::Delete { id, .. } => format!("DASHBOARD|delete|{id}"),
                DashboardAssetOp::Restore { id } => format!("DASHBOARD|restore|{id}"),
                DashboardAssetOp::Get { id } => format!("DASHBOARD|get|{id}"),
            })
        }
        // MEDULLA-SDLC-R017.1: the line names the project, never the statement.
        Method::GoalPut { goal } => Some(format!("GOAL_PUT|{}", goal.project)),
        // MEDULLA-SDLC-R017.3: the line names the project and the kind, never the statement.
        Method::ProposalPut { proposal } => Some(format!(
            "PROPOSAL_PUT|{}|{:?}",
            proposal.project, proposal.kind
        )),
        // MEDULLA-ORCH-VOCAB-R810: the line names the run and the observation, never the content ref.
        Method::PutObservation { observation } => Some(format!(
            "PUT_OBSERVATION|{}|{}",
            observation.run_id, observation.observation_id
        )),
        // MEDULLA-SCM-R008: the line names the policy, never the approval.
        Method::LandingPolicyPut { request } => Some(format!(
            "LANDING_POLICY_PUT|{}|{}",
            request.policy.repo, request.policy.branch
        )),
        // MEDULLA-SDLC-R003.3: the line names the repository and the intake path, never the symptom text.
        Method::FileDefect { request } => {
            Some(format!("FILE_DEFECT|{}|{:?}", request.repo, request.intake))
        }
        // MEDULLA-SDLC-R003.4: the line names the defect and the move, never the reason text.
        Method::TransitionDefect { request } => Some(format!(
            "TRANSITION_DEFECT|{}|{}|{:?}",
            request.repo, request.defect_id, request.to
        )),
        // MEDULLA-SDLC-R017.6: the line names the proposal and the decision, never the reason.
        Method::ProposalDecide { request } => Some(format!(
            "PROPOSAL_DECIDE|{}|{:?}",
            request.id, request.decision
        )),
        // MEDULLA-SDLC-R012.8: the line names the project and the mode, never the approval.
        Method::ProjectModeSet { request } => Some(format!(
            "PROJECT_MODE_SET|{}|{}",
            request.project,
            request.mode.name()
        )),
        _ => record_write_audit_line(method),
    }
}

/// Defense-in-depth, like `INCIDENT_*`: these writes commit their own durable
/// rows (graph nodes through the gateway, or rbac.redb policy rows with that
/// store's hash-chained trail). The line names the call and its target, never
/// the record body. Reads of the op families log nothing.
fn record_write_audit_line(method: &Method) -> Option<String> {
    match method {
        Method::WorkflowRegistry { op } => {
            op.is_mutation().then(|| "WORKFLOW_REGISTRY".to_string())
        }
        Method::SchemaProjections { op } => {
            op.is_mutation().then(|| "SCHEMA_PROJECTIONS".to_string())
        }
        Method::ObservationState { op } => {
            op.is_mutation().then(|| "OBSERVATION_STATE".to_string())
        }
        Method::HarnessEdit { op } => op.is_mutation().then(|| "HARNESS_EDIT".to_string()),
        Method::MemoryRemember { request } => Some(format!(
            "MEMORY_REMEMBER|{}",
            request.record.memory_id.as_str()
        )),
        Method::AssistantProfile { op } => {
            op.is_mutation().then(|| "ASSISTANT_PROFILE".to_string())
        }
        Method::DomainPack { op } => op.is_mutation().then(|| "DOMAIN_PACK_RUN".to_string()),
        Method::Participant { .. } => Some("PARTICIPANT".to_string()),
        Method::FinanceRecordPut { kind, .. } => Some(format!("FINANCE_RECORD_PUT|{kind:?}")),
        Method::FinanceAlertRaise { envelope } => {
            Some(format!("FINANCE_ALERT_RAISE|{}", envelope.event_id))
        }
        Method::FinanceReceiptTransition { receipt_id, event } => {
            Some(format!("FINANCE_RECEIPT_TRANSITION|{receipt_id}|{event:?}"))
        }
        Method::NlQueryCorrect { .. } => Some("NL_QUERY_CORRECT".to_string()),
        Method::FinanceFactorRecord { factor_ids, .. } => {
            Some(format!("FINANCE_FACTOR_RECORD|{}", factor_ids.len()))
        }
        Method::FinanceOrderStage { snapshot, .. } => Some(format!(
            "FINANCE_ORDER_STAGE|{}|{}",
            snapshot.proposal_id, snapshot.revision
        )),
        Method::FinanceOrderPromote { request } => Some(format!(
            "FINANCE_ORDER_PROMOTE|{}|{}",
            request.proposal_id, request.candidate_revision
        )),
        Method::SourceSync {
            connection_iri,
            class_iri,
            ..
        } => Some(format!("SOURCE_SYNC|{connection_iri}|{class_iri}")),
        Method::ProcessModelDeploy {
            model_iri,
            connection_iri,
        } => Some(format!("PROCESS_MODEL_DEPLOY|{connection_iri}|{model_iri}")),
        Method::PolicySourceBind { request } => Some(format!(
            "POLICY_SOURCE_BIND|{}|{}",
            request.policy_iri, request.source_revision
        )),
        Method::RetentionCleanupRun { request } => Some(format!(
            "RETENTION_CLEANUP_RUN|{}|{}",
            request.graph, request.dry_run
        )),
        Method::ArchitectureModelImport { document, .. } => Some(format!(
            "ARCHITECTURE_MODEL_IMPORT|{}",
            medulla_types::archimate_exchange::sha256_hex(document.as_bytes())
        )),
        Method::ProcessCompile {
            process_iri,
            expected_version,
            ..
        } => Some(format!(
            "PROCESS_COMPILE|{process_iri}|{}",
            expected_version.map_or_else(|| "-".to_string(), |v| v.to_string())
        )),
        Method::ProcessModelImport {
            workflow,
            workflow_id,
            ..
        } => Some(format!(
            "PROCESS_MODEL_IMPORT|{workflow_id}|{}",
            workflow.digest
        )),
        Method::ProcessDocumentImport {
            document,
            model_iri,
            ..
        } => Some(format!(
            "PROCESS_DOCUMENT_IMPORT|{model_iri}|{}",
            medulla_types::archimate_exchange::sha256_hex(&document.document)
        )),
        Method::IndexHarnessSessionBatch { batch } => Some(format!(
            "INDEX_HARNESS_SESSION_BATCH|{}|{}",
            batch.manifest_id, batch.sync_receipt_digest
        )),
        Method::LiveArtifactPut { artifact } => Some(format!(
            "LIVE_ARTIFACT_PUT|{}|{}",
            artifact.id, artifact.version
        )),
        Method::LiveArtifactRefresh {
            id,
            expected_version,
        } => Some(format!("LIVE_ARTIFACT_REFRESH|{id}|{expected_version}")),
        Method::EncodeDocument {
            document_id,
            token_ids,
            text,
            ..
        } => Some(format!(
            "ENCODE_DOCUMENT|{document_id}|{}|{}",
            token_ids.len(),
            text.as_ref().map_or(0, String::len)
        )),
        Method::StoredQueryPut { query } => {
            Some(format!("STORED_QUERY_PUT|{}|{}", query.name, query.version))
        }
        Method::ApproveEntityLink { left, right } => Some(format!(
            "APPROVE_ENTITY_LINK|{}|{}",
            left.node_id(),
            right.node_id()
        )),
        Method::StoredQueryCall { name, version, .. } => Some(format!(
            "STORED_QUERY_CALL|{name}|{}",
            version.map_or_else(|| "latest".to_string(), |v| v.to_string())
        )),
        Method::StoredQueryRetire { name, reason } => {
            Some(format!("STORED_QUERY_RETIRE|{name}|{reason:?}"))
        }
        Method::DataProductRegister { product, .. } => {
            Some(format!("DATA_PRODUCT_REGISTER|{}", product.id))
        }
        Method::AccessRequestOpen { request, .. } => {
            Some(format!("ACCESS_REQUEST_OPEN|{}", request.product))
        }
        Method::AccessRequestDecide {
            product, approve, ..
        } => Some(format!("ACCESS_REQUEST_DECIDE|{product}|{approve}")),
        _ => identity_audit_line(method),
    }
}

/// Defense-in-depth markers. The durable record of each is
/// the identity store's hash-chained trail, written in the same rbac.redb
/// image as the change. The line names the op and its target, never a
/// secret (every secret field was cleared at the request boundary).
fn identity_audit_line(method: &Method) -> Option<String> {
    match method {
        Method::Identity { op, .. } => op.is_mutation().then(|| format!("IDENTITY|{}", op.name())),
        Method::RegisterIdentity { agent_id, .. } => Some(format!("REGISTER_IDENTITY|{agent_id}")),
        Method::RbacAdmin { op } => rbac_admin_audit_line(op),
        Method::GovernedChange { op, .. } => op
            .is_mutation()
            .then(|| format!("GOVERNED_CHANGE|{}", op.name())),
        _ => None,
    }
}

fn rbac_admin_audit_line(op: &medulla_identity_core_types::acl::RbacAdminOp) -> Option<String> {
    use medulla_identity_core_types::acl::RbacAdminOp;
    match op {
        RbacAdminOp::AddRole(role) => Some(format!("RBAC_ADMIN|add_role|{}", role.name)),
        RbacAdminOp::RemoveRole(name) => Some(format!("RBAC_ADMIN|remove_role|{name}")),
        RbacAdminOp::AddGrant(grant) => Some(format!("RBAC_ADMIN|add_grant|{}", grant.role)),
        RbacAdminOp::RemoveGrant(grant) => Some(format!("RBAC_ADMIN|remove_grant|{}", grant.role)),
        RbacAdminOp::GrantResource(grant) => {
            Some(format!("RBAC_ADMIN|grant_resource|{}", grant.grant_id))
        }
        RbacAdminOp::RevokeResource { grant_id } => {
            Some(format!("RBAC_ADMIN|revoke_resource|{grant_id}"))
        }
        // The share audit line is the graph audit-chain entry of the share
        // transition (MEDULLA-IDENTITY-R023.13.5), not an RBAC line.
        RbacAdminOp::ShareGrant(_) | RbacAdminOp::ShareRevoke(_) => None,
        // The identity trail records the ownership apply and rollback
        // (MEDULLA-IDENTITY-R700.5); they write no RBAC line.
        RbacAdminOp::ApplyOwnership(_) | RbacAdminOp::RollbackOwnership(_) => None,
        RbacAdminOp::List => None,
    }
}

pub(super) fn graph_schema_audit_line(method: &Method) -> Option<String> {
    match method {
        #[cfg(feature = "shacl")]
        Method::GraphSchema { op } => Some(format!(
            "GRAPH_SCHEMA|{}|{}",
            op.action_token(),
            op.source_token()
        )),
        _ => None,
    }
}

pub(super) fn graph_crud_audit_line(method: &Method) -> Option<String> {
    match method {
        // ── Core node/edge CRUD (audited since MEDULLA-P0-2) ──────────────────────
        Method::AddNode { node_id, .. } => Some(format!("ADD_NODE|{node_id}")),
        Method::CreateNodeIfAbsent { node_id, .. } => {
            Some(format!("CREATE_NODE_IF_ABSENT|{node_id}"))
        }
        Method::RemoveNode { node_id } => Some(format!("REMOVE_NODE|{node_id}")),
        Method::CompareAndSetNodeFields { node_id, .. } => Some(format!("CAS_NODE|{node_id}")),
        Method::AddEdge {
            source_id,
            target_id,
            ..
        } => Some(format!("ADD_EDGE|{source_id}|{target_id}")),
        Method::RemoveEdge {
            source_id,
            target_id,
            relationship: None,
        } => Some(format!("REMOVE_EDGE|{source_id}|{target_id}")),
        Method::RemoveEdge {
            source_id,
            target_id,
            relationship: Some(relationship),
        } => Some(format!(
            "REMOVE_TYPED_EDGE|{source_id}|{target_id}|{relationship}"
        )),
        Method::BatchUpdate { .. } => Some("BATCH_UPDATE".to_string()),
        Method::ClearGraph => Some("CLEAR_GRAPH".to_string()),
        // MEDULLA-FEDERATED-QUERY-R700.3: the argument-map upsert commits one
        // atomic batch of graph nodes.
        Method::ArgumentMapPut { map_id, .. } => Some(format!("ARGUMENT_MAP_PUT|{map_id}")),
        // MEDULLA-FEDERATED-QUERY-R705.3: one explicit retrieval feedback event.
        Method::RetrievalFeedbackRecord {
            document_ref, kind, ..
        } => Some(format!(
            "RETRIEVAL_FEEDBACK_RECORD|{document_ref}|{}",
            kind.as_str()
        )),
        _ => None,
    }
}

pub(super) fn change_envelope_audit_line(method: &Method) -> Option<String> {
    match method {
        Method::ApplyChangeEnvelope { envelope } => Some(format!(
            "APPLY_CHANGE_ENVELOPE|{}|{}|{}",
            envelope.envelope_id, envelope.mutation.batch_id, envelope.content_version.digest
        )),
        // The batch coordinator's per-envelope rows are audited individually inside the
        // shared transaction (one `audit_line` per envelope operation); this method-level
        // line keeps policy `audited: true` consistent for the coordinator itself.
        Method::ApplyChangeEnvelopes { envelopes } => {
            Some(format!("APPLY_CHANGE_ENVELOPES|{}", envelopes.len()))
        }
        _ => source_control_audit_line(method),
    }
}

fn source_control_audit_line(method: &Method) -> Option<String> {
    match method {
        Method::SourceIngest { request, .. } => request
            .batch_digest()
            .ok()
            .map(|digest| format!("SOURCE_INGEST|{digest}")),
        Method::IndexRepository {
            scope: Some(scope), ..
        } => Some(format!(
            "INDEX_REPOSITORY|{}|{}",
            scope.repository_id,
            scope.file_versions.len()
        )),
        Method::EnrichDocument { request } => {
            Some(format!("ENRICH_DOCUMENT|{}", request.document_id))
        }
        Method::OntologySample { request } => Some(format!("ONTOLOGY_SAMPLE|{}", request.seed)),
        Method::ProposalRevise { request } => {
            Some(format!("PROPOSAL_REVISE|{}", request.base_proposal_id))
        }
        Method::CompetencyCheck { request } => Some(format!(
            "COMPETENCY_CHECK|{}|{}",
            request.proposal_id, request.sample_id
        )),
        Method::SemanticEnrich { op } => {
            Some(format!("SEMANTIC_ENRICH|{}|{}", op.name(), op.subject()))
        }
        Method::MeetingTranscriptRevision { request } => Some(format!(
            "MEETING_TRANSCRIPT_REVISION|{}|{}",
            request.meeting_id, request.new_revision
        )),
        Method::MeetingSummaryContext { request } => {
            Some(format!("MEETING_SUMMARY_CONTEXT|{}", request.meeting_id))
        }
        Method::MeetingSummaryCommit { request } => Some(format!(
            "MEETING_SUMMARY_COMMIT|{}|{}",
            request.meeting_id, request.summary_id
        )),
        Method::VerifyIngestReadback { request } => Some(format!(
            "VERIFY_INGEST_READBACK|{}",
            request.write_receipt_digest
        )),
        Method::DataPrepDeclare { request } => {
            Some(format!("DATA_PREP_DECLARE|{}", request.tenant))
        }
        Method::DocumentDelete { request } => {
            Some(format!("DOCUMENT_DELETE|{}", request.document_id))
        }
        Method::LineageIngest { events } => Some(format!("LINEAGE_INGEST|{}", events.len())),
        Method::WriteBack { op } => Some(format!(
            "WRITE_BACK|{}|{}",
            op.tenant_id(),
            write_back_operation(op)
        )),
        _ => None,
    }
}

fn write_back_operation(op: &medulla_mutation_types::write_back::WriteBackOp) -> &'static str {
    match op {
        medulla_mutation_types::write_back::WriteBackOp::Create { .. } => "create",
        medulla_mutation_types::write_back::WriteBackOp::Get { .. } => "get",
        medulla_mutation_types::write_back::WriteBackOp::RecordAttempt { .. } => "record_attempt",
        medulla_mutation_types::write_back::WriteBackOp::RecordReconciliation { .. } => {
            "record_reconciliation"
        }
        medulla_mutation_types::write_back::WriteBackOp::Receipts { .. } => "receipts",
    }
}

#[cfg(feature = "modality-serving")]
fn modality_operation_name(
    op: &medulla_types_contract::modality::ServedModalityOp,
) -> Option<(
    &'static str,
    medulla_types_contract::modality::ServedModalityKind,
)> {
    match op {
        medulla_types_contract::modality::ServedModalityOp::Ingest { modality, .. } => {
            Some(("INGEST", *modality))
        }
        medulla_types_contract::modality::ServedModalityOp::IngestStream { modality, .. } => {
            Some(("INGEST_STREAM", *modality))
        }
        medulla_types_contract::modality::ServedModalityOp::Delete { modality, .. } => {
            Some(("DELETE", *modality))
        }
        medulla_types_contract::modality::ServedModalityOp::MoveToCold { modality, .. } => {
            Some(("MOVE_TO_COLD", *modality))
        }
        medulla_types_contract::modality::ServedModalityOp::Restore { modality, .. } => {
            Some(("RESTORE", *modality))
        }
        medulla_types_contract::modality::ServedModalityOp::CollectTombstones {
            modality, ..
        } => Some(("COLLECT_TOMBSTONES", *modality)),
        _ => None,
    }
}

#[cfg(feature = "modality-serving")]
fn modality_kind_name(
    modality: medulla_types_contract::modality::ServedModalityKind,
) -> &'static str {
    match modality {
        medulla_types_contract::modality::ServedModalityKind::Document => "DOCUMENT",
        medulla_types_contract::modality::ServedModalityKind::Image => "IMAGE",
        medulla_types_contract::modality::ServedModalityKind::Audio => "AUDIO",
        medulla_types_contract::modality::ServedModalityKind::Video => "VIDEO",
    }
}

#[cfg(feature = "modality-serving")]
pub(super) fn modality_audit_line(method: &Method) -> Option<String> {
    let medulla_protocol_types::protocol::Method::ServedModality { op } = method else {
        return None;
    };
    let (operation, modality) = modality_operation_name(op)?;
    Some(format!(
        "SERVED_MODALITY|{}|{operation}",
        modality_kind_name(modality)
    ))
}

#[cfg(not(feature = "modality-serving"))]
pub(super) fn modality_audit_line(_method: &Method) -> Option<String> {
    None
}

fn is_authoritative_state_receipt(event_type: &str, query: &str) -> bool {
    event_type == "authoritative_state_operation"
        && query.len() == 71
        && query.starts_with("sha256:")
        && query[7..].bytes().all(|byte| byte.is_ascii_hexdigit())
}

pub(super) fn mutation_audit_line(method: &Method) -> Option<String> {
    match method {
        Method::ApplyMutation {
            event_type, query, ..
        } if is_authoritative_state_receipt(event_type, query) => {
            // State-backed mutations persist a complete, digest-verified graph
            // image in the same transaction. Their canonical operation is opaque
            // by design, so the audit line binds only its SHA-256 receipt.
            Some(format!("AUTHORITATIVE_STATE_MUTATION|{query}"))
        }
        // Fallback for a caller-supplied `ApplyMutation` that is NOT the opaque
        // digest receipt above (e.g. a direct SPARQL UPDATE `event_type`/`query`
        // pair) -- W1c: this durable admin/ledger method previously fell through
        // to `_ => return None`; it is now audited like every other durable
        // mutation. The query text itself is digested (not persisted verbatim)
        // for the same reason `Sql`/`CypherQuery`/`GraphQl` hash their query.
        Method::ApplyMutation {
            event_type, query, ..
        } => Some(format!(
            "APPLY_MUTATION|{event_type}|sha256:{}",
            hex::encode(Sha256::digest(query.as_bytes()))
        )),
        _ => None,
    }
}

pub(super) fn ledger_audit_line(method: &Method) -> Option<String> {
    match method {
        #[cfg(feature = "reasoning")]
        Method::RunDatalogReasoning { .. } => Some("RUN_DATALOG_REASONING".to_string()),
        #[cfg(feature = "reasoning")]
        Method::RunTemporalRules { text } => Some(format!(
            "RUN_TEMPORAL_RULES|text_sha256={}",
            hex::encode(Sha256::digest(text.as_bytes()))
        )),
        Method::ClearLedger => Some("CLEAR_LEDGER".to_string()),
        Method::ApplyLedger { transactions } => {
            Some(format!("APPLY_LEDGER|count={}", transactions.len()))
        }
        Method::CompactNodesByType {
            node_type,
            threshold,
        } => Some(format!(
            "COMPACT_NODES_BY_TYPE|{node_type}|threshold={threshold}"
        )),
        _ => None,
    }
}

pub(super) fn edge_audit_line(method: &Method) -> Option<String> {
    match method {
        // ── Remaining GraphRedb-durable node/edge/RDF primitives (MEDULLA-P0-6) ──
        Method::InvalidateEdge {
            source_id,
            target_id,
            ..
        } => Some(format!("INVALIDATE_EDGE|{source_id}|{target_id}")),
        Method::SupersedeEdge {
            source_id,
            target_id,
            ..
        } => Some(format!("SUPERSEDE_EDGE|{source_id}|{target_id}")),
        Method::ClaimNext { label, .. } => Some(format!("CLAIM_NEXT|{label}")),
        Method::Batch { operations } => Some(format!("BATCH|{}", operations.len())),
        _ => None,
    }
}

pub(super) fn capacity_audit_line(method: &Method) -> Option<String> {
    match method {
        Method::AcquireCapacity { request } => Some(format!(
            "ACQUIRE_CAPACITY|{}|{}|{}",
            request.tenant_ref,
            request.idempotency_key,
            request.demands.len()
        )),
        Method::RenewCapacity { request } => Some(format!(
            "RENEW_CAPACITY|{}|{}",
            request.tenant_ref,
            request.leases.len()
        )),
        Method::ReleaseCapacity { request } => Some(format!(
            "RELEASE_CAPACITY|{}|{}",
            request.tenant_ref,
            request.leases.len()
        )),
        Method::StartCapacity { request } => Some(format!(
            "START_CAPACITY|{}|{}",
            request.tenant_ref,
            request.leases.len()
        )),
        // The reason is free text an administrator typed: the chain keeps its length, not it.
        Method::RevokeCapacity { request } => Some(format!(
            "REVOKE_CAPACITY|{}|{}|{}",
            request.tenant_ref,
            request.lease_id,
            request.reason.chars().count()
        )),
        Method::ReclaimExpiredCapacity { request } => Some(format!(
            "RECLAIM_EXPIRED_CAPACITY|{}|{}",
            request.tenant_ref, request.max_count
        )),
        Method::ThrottleCapacityCell { request } => Some(format!(
            "THROTTLE_CAPACITY_CELL|{}|requests={}|errors={}|window_end={}",
            request.cell_id,
            request.sample.requests,
            request.sample.errors,
            request.sample.window_end_ms
        )),
        Method::UpdateCapacityCell { request } => Some(format!(
            "UPDATE_CAPACITY_CELL|{}|{}",
            request.cell.cell_id, request.cell.epoch
        )),
        other => work_admission_audit_line(other),
    }
}

/// Work admission and claim records share the control audit chain with capacity.
fn work_admission_audit_line(method: &Method) -> Option<String> {
    match method {
        // MEDULLA-IDENTITY-R763.3: the person the claimant names stands beside the claimant.
        Method::ClaimWorkItem { request } => {
            Some(match (&request.work_item_id, &request.expected_submitter) {
                (Some(item), Some(submitter)) => {
                    format!("CLAIM_WORK_ITEM|{}|{item}|{submitter}", request.tenant_ref)
                }
                _ => format!("CLAIM_WORK_ITEM|{}", request.tenant_ref),
            })
        }
        Method::KgDelegate { request } => Some(format!(
            "KG_DELEGATE|{}|{}|{}",
            request.context.tenant_id, request.delegation_id, request.idempotency_key
        )),
        Method::SubmitWorkItem { request } => Some(format!(
            "SUBMIT_WORK_ITEM|{}|{}",
            request.context.tenant_id, request.idempotency_key
        )),
        Method::SubmitWorkItems { request } => Some(format!(
            "SUBMIT_WORK_ITEMS|{}|{}|{}",
            request.context.tenant_id,
            request.idempotency_key,
            request.requests.len()
        )),
        _ => None,
    }
}

pub(super) fn work_item_audit_line(method: &Method) -> Option<String> {
    match method {
        Method::RenewWorkItemLease {
            tenant,
            work_item_id,
            lease_epoch,
            ..
        } => Some(format!(
            "RENEW_WORK_ITEM|{tenant}|{work_item_id}|{lease_epoch}"
        )),
        Method::CommitWorkItemResult {
            tenant,
            work_item_id,
            lease_epoch,
            outcome,
            ..
        } => Some(format!(
            "COMMIT_WORK_ITEM|{tenant}|{work_item_id}|{lease_epoch}|{outcome}"
        )),
        Method::CancelWorkItem {
            tenant,
            work_item_id,
            ..
        } => Some(format!("CANCEL_WORK_ITEM|{tenant}|{work_item_id}")),
        Method::DeleteRunCheckpoints {
            tenant,
            work_item_id,
            run_id,
            remover,
            ..
        } => {
            let by = remover
                .as_ref()
                .map_or("", |actor| actor.principal.as_str());
            Some(format!(
                "DELETE_RUN_CHECKPOINTS|{tenant}|{work_item_id}|{run_id}|{by}"
            ))
        }
        Method::RecoverWorkItemLease {
            tenant,
            work_item_id,
            recoverer,
            ..
        } => {
            let by = recoverer
                .as_ref()
                .map_or("", |actor| actor.principal.as_str());
            Some(format!(
                "RECOVER_WORK_ITEM_LEASE|{tenant}|{work_item_id}|{by}"
            ))
        }
        Method::DeferWorkItem {
            tenant,
            work_item_id,
            lease_epoch,
            next_retry_at_ms,
            ..
        } => Some(format!(
            "DEFER_WORK_ITEM|{tenant}|{work_item_id}|{lease_epoch}|{next_retry_at_ms}"
        )),
        // BUG-111: never logs the checkpoint/metadata/prio_bucket VALUE itself
        // (privacy) -- only the identity + which single field class changed.
        Method::CasWorkItemMetadata { request } => {
            let field = if request.set_checkpoint_id.is_some() {
                "checkpoint_id"
            } else if request.set_metadata_msgpack.is_some() {
                "metadata"
            } else {
                "prio_bucket"
            };
            Some(format!(
                "CAS_WORK_ITEM_METADATA|{}|{}|{field}",
                request.tenant_ref, request.work_item_id
            ))
        }
        other => control_lease_audit_line(other),
    }
}

/// graph-os MEDULLA-2 control-lease writes, reached through `work_item_audit_line`'s
/// fall-through. Never logs the grant body: identity and the lifecycle edge only.
fn control_lease_audit_line(method: &Method) -> Option<String> {
    match method {
        // MEDULLA-DURABLE-KERNEL-R820.3: identity and attempt only, never the
        // receipt or request body.
        Method::MarkWorkItemEffectStarted { request } => Some(format!(
            "MARK_WORK_ITEM_EFFECT_STARTED|{}|{}|{}",
            request.tenant, request.work_item_id, request.lease_epoch
        )),
        Method::RecordEffectReceipt { request } => Some(format!(
            "RECORD_EFFECT_RECEIPT|{}|{}|{}",
            request.tenant, request.work_item_id, request.attempt
        )),
        Method::SubmitAdmittedRequest { request } => Some(format!(
            "SUBMIT_ADMITTED_REQUEST|{}|{}|{}",
            request.request.tenant, request.work_item_id, request.attempt
        )),
        Method::IssueHostStartGrant { request } => Some(format!(
            "ISSUE_HOST_START_GRANT|{}|{}",
            request.tenant, request.lease_id
        )),
        Method::ApproveSourceQuery { request, .. } => Some(format!(
            "APPROVE_SOURCE_QUERY|{}|{}",
            request.tenant,
            request
                .admission
                .as_ref()
                .map_or("-", |admission| admission.approval_id.as_str())
        )),
        Method::IssueControlLease { request } => Some(format!(
            "ISSUE_CONTROL_LEASE|{}|{}|{}",
            request.tenant, request.lease_id, request.kind
        )),
        Method::TransitionControlLease { request } => Some(format!(
            "TRANSITION_CONTROL_LEASE|{}|{}|{}|{:?}",
            request.tenant, request.lease_id, request.expected_revision, request.to
        )),
        // EH-346: identity only; the record body is graph content.
        Method::PolicyEvolutionStore { request } => Some(format!(
            "POLICY_EVOLUTION_STORE|{}|{}",
            request.tenant_id, request.record_id
        )),
        // EH-558: identity, seal and actor only; never the retired content.
        Method::RetireSealedRecord { request } => Some(format!(
            "RETIRE_SEALED_RECORD|{}|{}|{}|{}|{}",
            request.tenant,
            request.node_id,
            request.digest,
            request.retired_by,
            request.retired_at_ms
        )),
        other => work_market_audit_line(other),
    }
}

/// EH-348 work-market writes, reached through `control_lease_audit_line`'s
/// fall-through. Identity and the operation only -- never evidence, statement
/// or pricing bodies.
fn work_market_audit_line(method: &Method) -> Option<String> {
    let operation = match method {
        Method::GapUpsert { .. } => "GAP_UPSERT",
        Method::GapTransition { .. } => "GAP_TRANSITION",
        Method::GapSettle { .. } => "GAP_SETTLE",
        Method::WorkOfferPut { .. } => "WORK_OFFER_PUT",
        _ => return None,
    };
    let (tenant, key) = medulla_protocol_types::protocol::market_write_scope(method)?;
    Some(format!("{operation}|{tenant}|{key}"))
}

pub(super) fn resource_audit_line(method: &Method) -> Option<String> {
    match method {
        Method::ReserveWorkItemResources { request } => Some(format!(
            "RESERVE_WORK_ITEM_RESOURCES|{}|{}|{}",
            request.tenant_ref, request.work_item_id, request.attempt
        )),
        Method::ReleaseWorkItemResources { request } => Some(format!(
            "RELEASE_WORK_ITEM_RESOURCES|{}|{}|{}",
            request.tenant_ref, request.work_item_id, request.attempt
        )),
        Method::ReclaimWorkItemResources { request } => Some(format!(
            "RECLAIM_WORK_ITEM_RESOURCES|{}|{}|{}",
            request.tenant_ref, request.work_item_id, request.attempt
        )),
        Method::UpdateResourceHost { request } => Some(format!(
            "UPDATE_RESOURCE_HOST|{}|{}|{}",
            request.tenant_ref, request.host_ref, request.revision
        )),
        _ => None,
    }
}

pub(super) fn query_audit_line(method: &Method) -> Option<String> {
    match method {
        Method::Sql { query, .. } => Some(format!(
            "SQL_MUTATION|sha256:{}",
            hex::encode(Sha256::digest(query.as_bytes()))
        )),
        Method::CypherQuery { query, .. } => Some(format!(
            "CYPHER_MUTATION|sha256:{}",
            hex::encode(Sha256::digest(query.as_bytes()))
        )),
        #[cfg(feature = "graphql")]
        Method::GraphQl { query, .. } => Some(format!(
            "GRAPHQL_MUTATION|sha256:{}",
            hex::encode(Sha256::digest(query.as_bytes()))
        )),
        Method::AddEmbedding { node_id, .. } => Some(format!("ADD_EMBEDDING|{node_id}")),
        Method::DeclareEmbeddingSpace {
            space,
            replace_vectors,
        } => {
            let act = if *replace_vectors {
                "REPLACE"
            } else {
                "DECLARE"
            };
            Some(format!("{act}_EMBEDDING_SPACE|{}", space.digest))
        }
        #[cfg(feature = "rdf")]
        Method::AddTriples { .. } => Some("ADD_TRIPLES".to_string()),
        // MEDULLA-FEDERATED-QUERY-R747.3: the staged bulk RDF write.
        #[cfg(feature = "rdf")]
        Method::RdfStageChunk { stage_id, seq, .. } => {
            Some(format!("RDF_STAGE_CHUNK|{stage_id}|{seq}"))
        }
        #[cfg(feature = "rdf")]
        Method::RdfStageCommit {
            stage_id,
            graph,
            mode,
            chunk_count,
            sha256,
        } => Some(format!(
            "RDF_STAGE_COMMIT|{stage_id}|{graph}|{mode}|{chunk_count}|{sha256}"
        )),
        #[cfg(feature = "rdf")]
        Method::RemoveTriples { .. } => Some("REMOVE_TRIPLES".to_string()),
        #[cfg(feature = "rdf")]
        Method::DropNamedGraph => Some("DROP_NAMED_GRAPH".to_string()),
        _ => None,
    }
}

pub(super) fn memory_audit_line(method: &Method) -> Option<String> {
    match method {
        // ── Agent-memory / scene-graph / trajectory mutations (CONCEPT:MEDULLA-KG.memory.medulla-batch-decay-caller) ──
        Method::CreateSummaryNode { .. } => Some("CREATE_SUMMARY_NODE".to_string()),
        Method::Consolidate { .. } => Some("CONSOLIDATE".to_string()),
        Method::Reinforce { node_id, .. } => Some(format!("REINFORCE|{node_id}")),
        Method::DecayNode { node_id, .. } => Some(format!("DECAY_NODE|{node_id}")),
        Method::DecayMemories { .. } => Some("DECAY_MEMORIES".to_string()),
        Method::EvictBelow { .. } => Some("EVICT_BELOW".to_string()),
        Method::Maintain { .. } => Some("MAINTAIN".to_string()),
        Method::BusRegister { participant, .. } => {
            Some(format!("BUS_REGISTER|{}", participant.session_ref))
        }
        Method::BusHeartbeat { session_ref, .. } => Some(format!("BUS_HEARTBEAT|{session_ref}")),
        Method::SyncMemorySnapshot { request, .. }
        | Method::SyncMemorySnapshotStore { request, .. } => {
            Some(format!("MEMORY_SYNC|{}", request.doc_id.as_str()))
        }
        _ => None,
    }
}

pub(super) fn scene_audit_line(method: &Method) -> Option<String> {
    match method {
        Method::AddSceneObject { .. } => Some("ADD_SCENE_OBJECT".to_string()),
        Method::SetPose { node_id, .. } => Some(format!("SET_POSE|{node_id}")),
        Method::Reparent { node_id, .. } => Some(format!("REPARENT|{node_id}")),
        Method::StartTrajectory { .. } => Some("START_TRAJECTORY".to_string()),
        Method::AppendStep { traj_id, .. } => Some(format!("APPEND_STEP|{traj_id}")),
        _ => None,
    }
}

pub(super) fn mining_audit_line(method: &Method) -> Option<String> {
    match method {
        // ── Data-mining / graph-learning writeback (CONCEPT:MEDULLA-KG.mining.*) ──────────────
        // Durability is `writeback`-conditional; `wal.rs::is_durable_mutation` already
        // gates on the exact condition, so this arm only ever fires when the call
        // actually reached the durable-commit path — no extra guard needed here.
        #[cfg(feature = "mining")]
        Method::MineAssociate { .. } => Some("MINE_ASSOCIATE".to_string()),
        #[cfg(feature = "mining")]
        Method::MineCluster { .. } => Some("MINE_CLUSTER".to_string()),
        #[cfg(feature = "mining")]
        Method::MineAnomaly { .. } => Some("MINE_ANOMALY".to_string()),
        #[cfg(feature = "mining")]
        Method::MineClassifyPredict { .. } => Some("MINE_CLASSIFY_PREDICT".to_string()),
        #[cfg(feature = "mining")]
        Method::MineReduce { .. } => Some("MINE_REDUCE".to_string()),
        #[cfg(feature = "mining")]
        Method::MineSequence { .. } => Some("MINE_SEQUENCE".to_string()),
        #[cfg(feature = "mining")]
        Method::MineForecast { .. } => Some("MINE_FORECAST".to_string()),
        #[cfg(feature = "mining")]
        Method::MineText { .. } => Some("MINE_TEXT".to_string()),
        _ => None,
    }
}

pub(super) fn mining_extended_audit_line(method: &Method) -> Option<String> {
    match method {
        #[cfg(feature = "mining")]
        Method::MineSubgraph { .. } => Some("MINE_SUBGRAPH".to_string()),
        #[cfg(feature = "mining")]
        Method::MineEntityResolve { .. } => Some("MINE_ENTITY_RESOLVE".to_string()),
        #[cfg(feature = "mining")]
        Method::MineCausalImpact { .. } => Some("MINE_CAUSAL_IMPACT".to_string()),
        #[cfg(feature = "mining")]
        Method::MineProcess { .. } => Some("MINE_PROCESS".to_string()),
        #[cfg(feature = "mining")]
        Method::MineRootCause { .. } => Some("MINE_ROOT_CAUSE".to_string()),
        #[cfg(feature = "mining")]
        Method::MineRiskPropagation { .. } => Some("MINE_RISK_PROPAGATION".to_string()),
        #[cfg(feature = "mining")]
        Method::MineOntologyGap { .. } => Some("MINE_ONTOLOGY_GAP".to_string()),
        #[cfg(feature = "mining")]
        Method::MineRetrievalQuality { .. } => Some("MINE_RETRIEVAL_QUALITY".to_string()),
        _ => None,
    }
}

pub(super) fn mining_tail_audit_line(method: &Method) -> Option<String> {
    match method {
        #[cfg(feature = "mining")]
        Method::MineCommunity { .. } => Some("MINE_COMMUNITY".to_string()),
        _ => None,
    }
}

pub(super) fn graph_learning_audit_line(method: &Method) -> Option<String> {
    match method {
        #[cfg(feature = "graphlearn")]
        Method::GraphLearnFit { .. } => Some("GRAPH_LEARN_FIT".to_string()),
        #[cfg(feature = "graphlearn")]
        Method::GraphLearnPredict { .. } => Some("GRAPH_LEARN_PREDICT".to_string()),
        _ => None,
    }
}

pub(super) fn ml_pipeline_audit_line(method: &Method) -> Option<String> {
    match method {
        // ML pipeline (CONCEPT:MEDULLA-KG.mining.ml-pipeline): same durable-writeback shape as
        // the Mine*/GraphLearn* family above (`access.rs::requires_write` only reaches the
        // durable-commit path when it actually mutates), so it gets the same audit
        // coverage every sibling in this family already has (GOC-40, medulla-capabilities'
        // `audited_matches_audit_rs_exactly` cross-check caught the omission).
        #[cfg(feature = "ml-pipeline")]
        Method::MiningPipelineTrain { .. } => Some("MINING_PIPELINE_TRAIN".to_string()),
        #[cfg(feature = "ml-pipeline")]
        Method::MiningPipelineServe { .. } => Some("MINING_PIPELINE_SERVE".to_string()),
        #[cfg(feature = "ml-pipeline")]
        Method::MiningPipelinePredict { .. } => Some("MINING_PIPELINE_PREDICT".to_string()),
        _ => None,
    }
}

pub(super) fn broker_setup_audit_line(method: &Method) -> Option<String> {
    match method {
        // ── Message-broker / stream mutations, Outbox domain (CONCEPT:MEDULLA-KG.compute.message-broker-exchanges /
        // replayable-append-log / publisher-confirms-consumer-qos) ──────────────────────
        // NOT NODES/EDGES rows (`redb_store::apply_method_rows` is a no-op for
        // them — the control-graph state lives on the in-memory `GraphCore`,
        // replayed via `wal.rs::apply` on restart) but they DO flow through the
        // SAME `record`/`record_durable` → `commit_ops`/`commit_crossmodal` →
        // `append_audit_entry` call as every other durable mutation, so they
        // chain into the SAME per-graph tamper-evident audit log.
        #[cfg(feature = "broker")]
        Method::DeclareExchange { exchange, .. } => Some(format!("DECLARE_EXCHANGE|{exchange}")),
        #[cfg(feature = "broker")]
        Method::DeleteExchange { exchange } => Some(format!("DELETE_EXCHANGE|{exchange}")),
        #[cfg(feature = "broker")]
        Method::BindQueue {
            exchange, queue, ..
        } => Some(format!("BIND_QUEUE|{exchange}|{queue}")),
        #[cfg(feature = "broker")]
        Method::UnbindQueue {
            exchange, queue, ..
        } => Some(format!("UNBIND_QUEUE|{exchange}|{queue}")),
        #[cfg(feature = "broker")]
        Method::Publish {
            exchange,
            routing_key,
            ..
        } => Some(format!("PUBLISH|{exchange}|{routing_key}")),
        #[cfg(feature = "broker")]
        Method::DeclareQueue { queue, .. } => Some(format!("DECLARE_QUEUE|{queue}")),
        #[cfg(feature = "broker")]
        Method::PublishEx {
            exchange,
            routing_key,
            ..
        } => Some(format!("PUBLISH_EX|{exchange}|{routing_key}")),
        _ => None,
    }
}

pub(super) fn broker_consume_audit_line(method: &Method) -> Option<String> {
    match method {
        #[cfg(feature = "broker")]
        Method::BrokerConsume { queue, .. } => Some(format!("BROKER_CONSUME|{queue}")),
        #[cfg(feature = "broker")]
        Method::BrokerAck { queue, node_id, .. } => Some(format!("BROKER_ACK|{queue}|{node_id}")),
        #[cfg(feature = "broker")]
        Method::BrokerReject { queue, node_id, .. } => {
            Some(format!("BROKER_REJECT|{queue}|{node_id}"))
        }
        #[cfg(feature = "broker")]
        Method::SweepExpired { .. } => Some("SWEEP_EXPIRED".to_string()),
        #[cfg(feature = "broker")]
        Method::StreamDeclare { stream, .. } => Some(format!("STREAM_DECLARE|{stream}")),
        #[cfg(feature = "broker")]
        Method::StreamPublish { stream, .. } => Some(format!("STREAM_PUBLISH|{stream}")),
        #[cfg(feature = "broker")]
        Method::StreamTrim { stream, .. } => Some(format!("STREAM_TRIM|{stream}")),
        _ => None,
    }
}

pub(super) fn broker_misc_audit_line(method: &Method) -> Option<String> {
    match method {
        #[cfg(feature = "broker")]
        Method::StreamCommitOffset { stream, group, .. } => {
            Some(format!("STREAM_COMMIT_OFFSET|{stream}|{group}"))
        }
        #[cfg(feature = "broker")]
        Method::PublishConfirmed {
            exchange,
            routing_key,
            ..
        } => Some(format!("PUBLISH_CONFIRMED|{exchange}|{routing_key}")),
        #[cfg(feature = "broker")]
        Method::PublishIdempotent {
            exchange,
            routing_key,
            ..
        } => Some(format!("PUBLISH_IDEMPOTENT|{exchange}|{routing_key}")),
        #[cfg(feature = "broker")]
        Method::BrokerAckTag { delivery_tag, .. } => Some(format!("BROKER_ACK_TAG|{delivery_tag}")),
        #[cfg(feature = "broker")]
        Method::BrokerNackTag { delivery_tag, .. } => {
            Some(format!("BROKER_NACK_TAG|{delivery_tag}"))
        }
        #[cfg(feature = "broker")]
        Method::BrokerRenewTag { delivery_tag, .. } => {
            Some(format!("BROKER_RENEW_TAG|{delivery_tag}"))
        }
        _ => None,
    }
}
