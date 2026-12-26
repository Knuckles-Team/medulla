//! Compile client change-envelope drafts into governed envelopes.
//!
//! `ApplyChangeEnvelope(s)` carry a `MutationBatch` whose scope identity,
//! version expectation and admission envelope only the engine can mint. A
//! client submits `ApplyChangeEnvelopeDraft(s)` instead; after the request is
//! authorized (`ingest:write` on the request graph) this boundary compiles each
//! draft under the verified context -- tenant, caller, request id, attempt
//! nonce and idempotency key -- into the full envelope, and the request then
//! continues as the corresponding `ApplyChangeEnvelope(s)`. Every later stage
//! (material preflight, consensus, the commit kernel, CDC) sees only the
//! governed form, so a draft can never bypass what an envelope must satisfy.

use crate::dispatch::*;
use medulla_protocol_types::{
    change_envelope::ChangeEnvelope, change_envelope::ChangeEnvelopeDraft,
};
use medulla_server_graph_request_boundary::dispatch::policy_door::Judged;
use medulla_server_graph_request_boundary::dispatch::shared::timed_read;

/// The verified facts every draft of one request is compiled under.
struct DraftAuthority<'a> {
    req_id: u64,
    /// Whether the drafts are the envelopes of one batch.
    batch: bool,
    /// The authoritative graph version, for drafts that name none.
    current_version: u64,
    graph: &'a str,
    principal: String,
    /// The graph the draft's rows are stamped against; `None` when it does not exist yet.
    core: Option<Arc<medulla_graph_core::graph::GraphCore>>,
    /// Whether the caller is the engine itself, which owns no row.
    system: bool,
    verified: &'a VerifiedRequestContext,
    created_at_ms: u64,
}

impl DraftAuthority<'_> {
    /// `position` is the draft's place in its request: a coalesced batch
    /// advances the graph version once per envelope, so an unpinned draft
    /// expects the version its predecessors leave behind.
    fn compile(
        &self,
        draft: ChangeEnvelopeDraft,
        key: &str,
        position: u64,
    ) -> Result<ChangeEnvelope, String> {
        if draft
            .mutation
            .outbox
            .iter()
            .any(|event| medulla_protocol_types::mutation_batch::is_engine_topic(&event.topic))
        {
            return Err("INVALID_ARGUMENT: a draft carries no event of the engine".to_string());
        }
        let methods = draft
            .mutation
            .ordered_operations()
            .map_err(|error| {
                medulla_protocol_contracts::error_registry::classify_refusal(
                    "INVALID_ARGUMENT",
                    "",
                    &error,
                )
            })?
            .iter()
            .map(|operation| self.owned_by_caller(operation.method.clone()))
            .collect();
        let batch =
            medulla_server_batch_compile::batch_compile::compile::compile_methods_with_outbox(
                medulla_server_batch_compile::batch_compile::compile::CompileBatch {
                    status_writer: medulla_types::edit_machine::StatusWriter::Caller,
                    batch_id: &draft.mutation.batch_id,
                    request_id: self.req_id,
                    // One request carries one attempt nonce; the envelopes of a
                    // batch are separate attempts, so they take server-minted ones.
                    attempt_nonce: if position == 0 && !self.batch {
                        self.verified.attempt_nonce()
                    } else {
                        None
                    },
                    principal: Some(&self.principal),
                    tenant: self.verified.tenant(),
                    graph: self.graph,
                    placement_epoch: draft.mutation.placement_epoch,
                    idempotency_key: key,
                    expected_graph_version: Some(
                        draft
                            .mutation
                            .expected_graph_version
                            .unwrap_or(self.current_version.saturating_add(position)),
                    ),
                    fencing_token: draft.mutation.fencing_token,
                    created_at_ms: self.created_at_ms,
                    default_surface: medulla_mutation_types::mutation_scope::MutationSurface::Graph,
                    authoritative_state: None,
                },
                methods,
                draft.mutation.outbox.clone(),
            )?;
        Ok(draft.into_envelope(batch))
    }

    /// `method` with its new nodes owned by the calling agent, by the rule of a gateway write
    /// (MEDULLA-IDENTITY-R760.6): the row rules compare the owner with the agent id, never with
    /// the hashed principal the batch is attributed to.
    fn owned_by_caller(&self, method: Method) -> Method {
        use medulla_server_request_context::mutation_batch::node_stamp;
        let agent = self.verified.agent_id();
        node_stamp::stamp_one_create_aware(
            method,
            &node_stamp::NodeWriter {
                principal: Some(agent),
                tenant: &medulla_types::tenant_identity::tenant_scope_of(self.verified.tenant()),
                owner: if self.system {
                    node_stamp::OwnerStamp::Never
                } else {
                    node_stamp::OwnerStamp::Always
                },
            },
            &|node_id: &str| {
                self.core
                    .as_ref()
                    .and_then(|core| core.get_node_properties(node_id))
                    .is_some_and(|stored| !node_stamp::row_owned_by(&stored, agent))
            },
        )
    }
}

fn is_draft(method: &Method) -> bool {
    matches!(
        method,
        Method::ApplyChangeEnvelopeDraft { .. } | Method::ApplyChangeEnvelopeDrafts { .. }
    )
}

/// The request graph and its authoritative version, read from durable authority.
async fn current_graph(
    state: &Arc<RwLock<ServerState>>,
    graph: &str,
) -> Result<(Arc<medulla_graph_core::graph::GraphCore>, u64), String> {
    // A graph that left memory is opened first: a draft answers of it what it answers of a graph
    // in memory (MEDULLA-DURABLE-KERNEL-R086.2).
    medulla_server_api::api::reentry::ensure_graph_resident(state, graph).await;
    let (core, persistence) = {
        let s = timed_read(state).await;
        let core = s
            .registry
            .loaded(graph)?
            .map(|entry| entry.core.clone())
            .ok_or_else(|| format!("unknown graph '{graph}'"))?;
        let persistence = s
            .persistence
            .clone()
            .ok_or_else(|| "change envelopes require durable persistence".to_string())?;
        (core, persistence)
    };
    if medulla_server_request_context::routed_write_coalescer::is_before_the_lane() {
        // The envelopes take their version under the graph lock, when they are committed
        // (MEDULLA-TYPED-PACKS-R106.30).
        let version = core.version();
        return Ok((core, version));
    }
    // Accounting a durable commit the projection missed writes the projection, so it runs
    // under the graph lock, never between a writer's durable commit and its publication.
    // The guard is released before the draft is dispatched.
    let _held = medulla_server_request_context::routed_write_coalescer::lock_graph(graph).await;
    let version =
        medulla_server_batch_compile::batch_compile::compile::authoritative_graph_version(
            &persistence,
            &medulla_kernel::persist::sanitize(graph),
            &core,
        )
        .await?;
    Ok((core, version))
}

/// Hold the finished envelopes of a request to the events the engine gives their operations
/// (MEDULLA-INCREMENTAL-VIEWS-R018.3).
fn require_own_events(method: &Method) -> Result<(), String> {
    use medulla_server_batch_compile::batch_compile::compile::engine_events::require_engine_events;
    match method {
        Method::ApplyChangeEnvelope { envelope } => require_engine_events(&envelope.mutation),
        Method::ApplyChangeEnvelopes { envelopes } => envelopes
            .iter()
            .try_for_each(|envelope| require_engine_events(&envelope.mutation)),
        _ => Ok(()),
    }
}

/// Replace a draft method with the governed method its drafts compile to;
/// every other method passes through unchanged. An envelope that comes finished is held to the
/// events the engine would have given it.
pub async fn compile_change_envelope_drafts<'a>(
    state: &Arc<RwLock<ServerState>>,
    judged: Judged<'a>,
    replicated: bool,
) -> Result<Judged<'a>, Box<Response>> {
    let verified = judged.caller();
    let req = judged.request();
    if !is_draft(&req.method) {
        // The replica that proposed a committed command has held it to this rule.
        if !replicated {
            require_own_events(&req.method)
                .map_err(|error| Box::new(Response::err(req.id, error)))?;
        }
        return Ok(judged);
    }
    let (core, current_version) = current_graph(state, &req.graph)
        .await
        .map_err(|error| Box::new(Response::err(req.id, error)))?;
    let system = {
        let state = timed_read(state).await;
        medulla_server_mutation::mutation::writer_is_system(
            &state.isolation,
            Some(verified.agent_id()),
        )
    };
    let authority = DraftAuthority {
        req_id: req.id,
        batch: matches!(req.method, Method::ApplyChangeEnvelopeDrafts { .. }),
        current_version,
        graph: &req.graph,
        principal: verified.principal_persistence_id(),
        core: Some(core),
        system,
        verified,
        created_at_ms: medulla_kernel::kernel::dispatch_support::authoritative_now_ms(),
    };
    let key = verified.idempotency_key();
    let compiled = match req.method.clone() {
        Method::ApplyChangeEnvelopeDraft { draft } => {
            authority
                .compile(*draft, key, 0)
                .map(|envelope| Method::ApplyChangeEnvelope {
                    envelope: Box::new(envelope),
                })
        }
        Method::ApplyChangeEnvelopeDrafts { drafts } => {
            compile_draft_batch(&authority, drafts, key)
        }
        other => Ok(other),
    };
    match compiled {
        Ok(envelope) => judged.with_compiled_draft(envelope),
        Err(error) => Err(Box::new(Response::err(req.id, error))),
    }
}

/// Each draft of a batch replays under its own position-qualified key, as the
/// envelopes of `ApplyChangeEnvelopes` each carry their own.
fn compile_draft_batch(
    authority: &DraftAuthority<'_>,
    drafts: Vec<ChangeEnvelopeDraft>,
    key: &str,
) -> Result<Method, String> {
    if drafts.len() > medulla_protocol_types::change_envelope::MAX_ENVELOPES_PER_BATCH {
        return Err(format!(
            "CHANGE_BATCH_TOO_LARGE: {} drafts exceed the {} cap",
            drafts.len(),
            medulla_protocol_types::change_envelope::MAX_ENVELOPES_PER_BATCH
        ));
    }
    let envelopes = drafts
        .into_iter()
        .enumerate()
        .map(|(index, draft)| authority.compile(draft, &format!("{key}:{index}"), index as u64))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Method::ApplyChangeEnvelopes { envelopes })
}

/// Test fixtures for change-envelope drafts, shared with the served admission tests.
#[cfg(any(test, feature = "test-support"))]
pub mod tests {
    use super::*;
    use medulla_mutation_types::mutation_scope::DurabilityDomain;
    use medulla_mutation_types::mutation_scope::MutationSurface;
    use medulla_protocol_contracts::change_envelope::ContentVersion;
    use medulla_protocol_contracts::change_envelope::ContentVersionPosition;
    use medulla_protocol_contracts::change_envelope::PrivacyAttestation;
    use medulla_protocol_types::change_envelope::ChangeMutationDraft;
    use medulla_protocol_types::mutation_batch::MutationOperation;

    #[cfg(test)]
    fn draft() -> ChangeEnvelopeDraft {
        draft_for("tenant-a", serde_json::json!({"type": "Document"}))
    }

    /// A one-node document draft for `tenant` whose node carries `properties`.
    /// Shared with the served admission tests in `server::tests`.
    pub fn draft_for(tenant: &str, properties: serde_json::Value) -> ChangeEnvelopeDraft {
        ChangeEnvelopeDraft {
            schema_version: medulla_protocol_types::change_envelope::CHANGE_ENVELOPE_VERSION,
            envelope_id: "envelope:doc:1".into(),
            mutation: ChangeMutationDraft {
                batch_id: "batch:doc:1".into(),
                placement_epoch: 0,
                expected_graph_version: None,
                fencing_token: None,
                operations: vec![MutationOperation {
                    ordinal: 0,
                    surface: MutationSurface::Graph,
                    domain: DurabilityDomain::GraphRows,
                    method: Method::AddNode {
                        node_id: "doc:1".into(),
                        properties_msgpack: rmp_serde::to_vec_named(&properties).unwrap(),
                    },
                }],
                outbox: Vec::new(),
            },
            privacy: PrivacyAttestation {
                policy_version: "privacy-v1".into(),
                sanitizer_version: "sanitizer-v1".into(),
                sanitized_payload_digest: "c".repeat(64),
            },
            material_class: Default::default(),
            content_version: ContentVersion {
                object_id: "doc:1".into(),
                digest_algorithm: "sha256".into(),
                digest: "a".repeat(64),
                previous_digest: None,
                source_version: ContentVersionPosition::Sequence(1),
            },
            cursor: None,
            lineage: Vec::new(),
            policies: vec![medulla_protocol_contracts::change_envelope::PolicyRecord {
                policy_id: "policy:doc:1".into(),
                operation: medulla_protocol_contracts::change_envelope::MaterialOperation::Upsert,
                object_id: "doc:1".into(),
                tenant: tenant.into(),
                classification: "internal".into(),
                policy_version: "policy-v1".into(),
                subject_set_digest: "b".repeat(64),
                retention_policy: String::new(),
                legal_hold: false,
            }],
            evidence: Vec::new(),
            features: Vec::new(),
            blobs: Vec::new(),
        }
    }

    /// A draft brings no event on which the engine acts for the person the event names.
    // spec: MEDULLA-INCREMENTAL-VIEWS-R018.8
    #[test]
    fn a_draft_with_a_topic_of_the_engine_is_refused() {
        let verified = VerifiedRequestContext::verified_for_test_with_scopes(
            "ingestor",
            "tenant-a",
            &["ingest:write"],
        );
        let authority = DraftAuthority {
            req_id: 7,
            batch: false,
            current_version: 3,
            graph: "graph-a",
            principal: verified.principal_persistence_id(),
            core: None,
            system: false,
            verified: &verified,
            created_at_ms: 10,
        };
        let with = |topic: &str| {
            let mut draft = draft();
            let event = medulla_mutation_types::mutation_scope::MutationOutboxIntent {
                topic: topic.into(),
                key: "k".into(),
                payload: vec![1],
                headers: Default::default(),
            };
            draft.mutation.outbox.push(event);
            authority.compile(draft, "key-a", 0)
        };
        for topic in [
            "repository.enrich.code",
            "finance.events.v1",
            "catalog.trust_flag",
            "memory_snapshot_synced",
            "medulla.connector-pack.import.v1",
        ] {
            let refused = with(topic).expect_err(topic);
            assert!(refused.contains("no event of the engine"), "{refused}");
        }
        with("a-topic-of-the-caller").expect("the caller's own topic");
    }

    /// A draft compiles under the verified context into an envelope that
    /// passes envelope validation and the request material preflight, and
    /// whose authority binds exactly the verified request.
    #[test]
    fn a_draft_compiles_into_a_valid_envelope_bound_to_the_request() {
        let verified = VerifiedRequestContext::verified_for_test_with_scopes(
            "ingestor",
            "tenant-a",
            &["ingest:write"],
        );
        let authority = DraftAuthority {
            req_id: 7,
            batch: false,
            current_version: 3,
            graph: "graph-a",
            principal: verified.principal_persistence_id(),
            core: None,
            system: false,
            verified: &verified,
            created_at_ms: 10,
        };
        let envelope = authority
            .compile(draft(), "key-a", 0)
            .expect("draft compiles");
        envelope.validate().expect("envelope validates");
        let method = Method::ApplyChangeEnvelope {
            envelope: Box::new(envelope.clone()),
        };
        medulla_server_graph_request_boundary::dispatch::request_boundary::preflight::preflight_request_msgpack(&method)
            .expect("material preflight");
        assert_eq!(
            medulla_protocol_types::mutation_batch::batch_request_number(&envelope.mutation),
            Some(7)
        );
        assert_eq!(
            medulla_server_batch_compile::batch_compile::digest::batch_actor(&envelope.mutation),
            Some(verified.principal_persistence_id().as_str())
        );
        assert_eq!(envelope.mutation.identity.tenant().as_str(), "tenant-a");
        assert_eq!(
            envelope
                .mutation
                .identity
                .scope()
                .graph_name()
                .map(medulla_mutation_types::mutation_scope::LogicalName::as_str),
            Some("graph-a")
        );
    }

    #[test]
    fn the_engine_classifies_operations_and_refuses_a_reordered_draft() {
        let verified =
            VerifiedRequestContext::verified_for_test_with_scopes("ingestor", "tenant-a", &["*"]);
        let authority = DraftAuthority {
            req_id: 7,
            batch: false,
            current_version: 3,
            graph: "graph-a",
            principal: verified.principal_persistence_id(),
            core: None,
            system: false,
            verified: &verified,
            created_at_ms: 10,
        };
        let honest = authority
            .compile(draft(), "key-a", 0)
            .expect("draft compiles");
        let mut misclassified = draft();
        misclassified.mutation.operations[0].domain = DurabilityDomain::KvStore;
        let compiled = authority
            .compile(misclassified, "key-a", 0)
            .expect("the declared classification is not authority");
        assert_eq!(
            compiled.mutation.operations[0].domain,
            honest.mutation.operations[0].domain
        );
        let mut reordered = draft();
        reordered.mutation.operations[0].ordinal = 1;
        assert!(authority.compile(reordered, "key-a", 0).is_err());
    }
}
