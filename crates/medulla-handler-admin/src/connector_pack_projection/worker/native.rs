//! The native-component projection: the second Agent Library outbox consumer
//! (MEDULLA-TYPED-PACKS-R002.12).
//!
//! Every commit of component revisions publishes events that name them on the
//! component revision topic. This consumer claims those events and, for each
//! published blueprint prompt, writes one `PromptRevision` node per component and entry
//! revision into the tenant's `component__<digest>` graph, with a typed
//! `requires` edge to one `ComponentRef` node per pinned dependency. The write
//! goes through the same graph gateway commit the pack projection uses
//! ([`crate::graph_schema::commit_internal_graph_write`]), as the principal
//! that published the revision (MEDULLA-PLACEMENT-R790.3), never as a service
//! actor.
//!
//! * A node is keyed by its component and revision, so a re-delivered or stale
//!   event finds the node already there and writes nothing new: an old event
//!   never overwrites or hides a newer revision.
//! * An event that is not a published blueprint prompt projects nothing and is
//!   acknowledged.
//! * A failed write that may succeed later leaves the lease unresolved, so the
//!   row is redelivered; a refused one is rejected as a failed projection and
//!   can be rewound through the Agent Library outbox operator.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::RwLock;

use medulla_agent_types::agent_component::{
    AgentComponentEntry, AgentComponentKind, AgentComponentMutationKind, PromptBlueprintIdentity,
};
use medulla_agent_types::agent_library::AgentLibraryLifecycle;
use medulla_catalog_schema_types::graph_schema::{
    GraphSchemaCommitted, GRAPH_SCHEMA_RESULT_SCHEMA_VERSION,
};
use medulla_catalog_types::connector_pack::ids::{
    escape_pack_name, native_component_projection_graph_name,
};
use medulla_mutation_types::mutation_scope::MutationOutboxLease;
use medulla_persistence_records::agent_component::events::{Applied, EventFault};
use medulla_persistence_records::agent_component::AGENT_COMPONENT_OUTBOX_TOPIC;
use medulla_persistence_records::agent_library::arrivals::Arrivals;
use medulla_persistence_records::agent_library::AgentLibraryStore;
use medulla_transaction::OutboxRejectReason;

use medulla_server_api::state::ServerState;
use medulla_server_request_identity::authority_context::VerifiedRequestContext;

/// The native projection's one durable consumer name on every tenant's outbox.
pub const NATIVE_CONSUMER: &str = "native-component-projection";

const READER: super::Reader = (NATIVE_CONSUMER, AGENT_COMPONENT_OUTBOX_TOPIC);

/// Rows a sweep claims. An event names up to 256 revisions, and most of them project nothing.
const CLAIM_LIMIT: u32 = 16;

/// The projection source the gateway commit is attributed to.
const NATIVE_SOURCE: &str = "native-component-projection";

/// The label a failed blocking store task names.
const BLOCKING_TASK: &str = "native component projection";

/// How long an idle worker waits at most; a commit with outbox rows ends the wait.
const IDLE: Duration = Duration::from_millis(500);

/// The ontology namespace the projected nodes and predicates live in.
const CORE: &str = "https://knuckles-team.github.io/ontology/core#";
const RDF_TYPE: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#type";
const XSD_INTEGER: &str = "http://www.w3.org/2001/XMLSchema#integer";

/// How one claimed row ends.
enum Settle {
    /// Retry later: the lease is left unresolved so the row is redelivered.
    Retry(String),
    /// Resolve the row as not projectable.
    Reject(OutboxRejectReason, String),
}

impl Settle {
    /// Whether the fault may be gone at the next delivery.
    fn passes(&self) -> bool {
        matches!(self, Self::Retry(_))
    }
}

pub(crate) async fn run(state: Arc<RwLock<ServerState>>) {
    let subscribed = AtomicBool::new(false);
    let mut turns = 0_u64;
    loop {
        turns += 1;
        medulla_observe::spawn::progress(
            medulla_observe::registry::tasks::ProgressCursor::Counter(turns),
            turns,
        );
        let arrivals = Arrivals::from_now(&state).await;
        match sweep(&state, &subscribed).await {
            Ok(true) => {}
            Ok(false) => arrivals.wait(IDLE).await,
            Err(error) => {
                tracing::warn!(
                    code = "NATIVE_COMPONENT_PROJECTION_SWEEP_FAILED",
                    %error,
                    "native component projection sweep failed"
                );
                tokio::time::sleep(IDLE).await;
            }
        }
    }
}

/// One sweep over the deployment tenant's component revision stream. Returns
/// whether it did any work, so an idle worker backs off.
pub async fn sweep(
    state: &Arc<RwLock<ServerState>>,
    subscribed: &AtomicBool,
) -> Result<bool, String> {
    let tenant = super::deployment_tenant(state).await?;
    let store = super::open_agent_library(state).await?;
    if !subscribed.load(Ordering::Acquire) {
        let (store, tenant) = (Arc::clone(&store), tenant.clone());
        medulla_server_api::api::dispatch_support::blocking_task(BLOCKING_TASK, move || {
            store.outbox_subscribe(&tenant, NATIVE_CONSUMER, AGENT_COMPONENT_OUTBOX_TOPIC)
        })
        .await?;
        subscribed.store(true, Ordering::Release);
    }
    let outcome = super::claim(&store, &tenant, NATIVE_CONSUMER, CLAIM_LIMIT).await?;
    super::report(&outcome, NATIVE_CONSUMER, AGENT_COMPONENT_OUTBOX_TOPIC);
    let progressed = !outcome.claims.is_empty();
    // The stream is strictly ordered: rows settle in claim order, runs of projected ones in one
    // transaction, and a row left unresolved holds the rows after it until its lease runs out.
    // A crash before the acknowledgement redelivers rows whose node is there already.
    let mut projected = Vec::new();
    for lease in outcome.claims {
        match project_row(state, &store, &tenant, &lease).await {
            Ok(()) => projected.push((lease, false)),
            Err(Settle::Reject(reason, error)) => {
                tracing::warn!(
                    code = "NATIVE_COMPONENT_PROJECTION_REJECTED",
                    %error,
                    "native component projection refused one event"
                );
                let run = std::mem::take(&mut projected);
                super::acknowledge(&store, &tenant, run, READER).await;
                super::settle(&store, &tenant, lease, Some(reason), READER).await;
            }
            Err(Settle::Retry(error)) => {
                tracing::warn!(
                    code = "NATIVE_COMPONENT_PROJECTION_RETRY",
                    %error,
                    "native component projection will redeliver one event"
                );
                break;
            }
        }
    }
    super::acknowledge(&store, &tenant, projected, READER).await;
    Ok(progressed)
}

/// Project the revisions one claimed event names. A node that is there already is found there, so
/// an event that is delivered again writes the rest.
async fn project_row(
    state: &Arc<RwLock<ServerState>>,
    store: &Arc<AgentLibraryStore>,
    tenant: &str,
    lease: &MutationOutboxLease,
) -> Result<(), Settle> {
    let invalid = |error: String| Settle::Reject(OutboxRejectReason::InvalidEvent, error);
    let (rows, scope) = (Arc::clone(store), tenant.to_string());
    let payload = lease.record.intent.payload.clone();
    let (event, components) = medulla_kernel::kernel::dispatch_support::spawn_blocking(move || {
        rows.components_of_event(&scope, &payload, |kind| {
            kind == AgentComponentKind::SystemPrompt
        })
    })
    .await
    .map_err(|error| Settle::Retry(format!("native component read failed: {error}")))?
    .map_err(|fault| match fault {
        EventFault::Invalid(error) => invalid(error),
        EventFault::Unreadable(error) => Settle::Retry(error),
    })?;
    let graph = native_component_projection_graph_name(tenant).map_err(invalid)?;
    let mut applied = Applied::default();
    for (change, component) in &components {
        let component = match component {
            Ok(component) => component,
            Err(error) => {
                applied.note(Err(invalid(error.clone())), Settle::passes);
                continue;
            }
        };
        // Only a published revision of a pinned blueprint prompt has a node.
        let published = component.lifecycle == AgentLibraryLifecycle::Published
            && matches!(
                change,
                AgentComponentMutationKind::Publish | AgentComponentMutationKind::Republish
            );
        let identity = PromptBlueprintIdentity::of_entry(component);
        let Some(identity) = identity.filter(|_| published) else {
            continue;
        };
        let document = prompt_revision_document(component, &identity);
        let actor = &event.performing_actor;
        let written = write_revision(state, &graph, &identity, actor, document).await;
        applied.note(written, Settle::passes);
    }
    applied.end()
}

/// Write one revision's document into the tenant's native-component graph.
async fn write_revision(
    state: &Arc<RwLock<ServerState>>,
    graph: &str,
    identity: &PromptBlueprintIdentity,
    performing_actor: &str,
    document: String,
) -> Result<(), Settle> {
    let key = format!("{}:{}", identity.component_id, identity.entry_revision);
    let (anonymous, server, registered) = {
        let state = state.read().await;
        (
            state.local_anonymous,
            state.context.clone(),
            state.isolation.registered_agent_ids(),
        )
    };
    let verified = if anonymous {
        VerifiedRequestContext::anonymous_local(Some(format!("{NATIVE_CONSUMER}:{key}")))
    } else {
        // The event names its actor by persistence id; the projection acts as the registered
        // agent that persistence id belongs to (MEDULLA-PLACEMENT-R790.3), never as a service
        // actor. An actor no registered agent maps to is refused, not retried: the row cannot
        // become projectable by waiting.
        let originator = VerifiedRequestContext::agent_id_for_persistence_id(
            performing_actor,
            registered.iter().map(String::as_str),
        )
        .ok_or_else(|| {
            Settle::Reject(
                OutboxRejectReason::InvalidEvent,
                "NATIVE_COMPONENT_NO_ORIGINATOR: the event's performing actor is no registered agent; its projection is refused".to_string(),
            )
        })?;
        originator_context(&server, &originator).map_err(Settle::Retry)?
    };
    let source = medulla_method_contract::contract::ResourceId::new(NATIVE_SOURCE)
        .map_err(|error| Settle::Reject(OutboxRejectReason::InvalidEvent, error.to_string()))?;
    medulla_handler_admin_schema::graph_schema::resident_internal_graph(
        state,
        0,
        &verified,
        graph,
        verified.idempotency_key(),
    )
    .await
    .map_err(classify)?;
    let graph_name = graph.to_string();
    medulla_handler_admin_schema::graph_schema::commit_internal_graph_write(
        state,
        0,
        &verified,
        graph,
        verified.idempotency_key(),
        &source,
        move |core| {
            let triples = medulla_rdf::mapping::parse_ntriples(&document)?;
            medulla_rdf_update::update::triples::insert_triples(core, &triples)?;
            Ok(GraphSchemaCommitted {
                schema_version: GRAPH_SCHEMA_RESULT_SCHEMA_VERSION,
                graph: graph_name,
                composed_digest: core.schema_sources().composed_digest().to_hex(),
                graph_version: core.version().saturating_add(1),
                changed: true,
                edit_head: None,
                ontology_diff: None,
                revision: None,
            })
        },
    )
    .await
    .map(drop)
    .map_err(classify)
}

/// The context one native projection write commits under (MEDULLA-PLACEMENT-R790.3): the
/// principal that published the revision, holding exactly the projection's scope set, minted the
/// way the job runner mints a job's context. Each dispatch gets a fresh nonce and idempotency
/// key; the node is keyed by component and revision, so a re-delivered event converges.
#[cfg(feature = "jobs")]
fn originator_context(
    server: &medulla_server_request_identity::server_context::ServerContext,
    originator: &str,
) -> Result<VerifiedRequestContext, String> {
    let tenant = server.request_policy()?.expected_tenant.clone();
    let authority = medulla_jobs::actor_authority::actor_authority(
        originator,
        &tenant,
        medulla_jobs::actor_authority::NATIVE_COMPONENT_PROJECTION_SCOPES,
    )
    .map_err(|error| {
        format!("the native component projection authority was not captured: {error:?}")
    })?;
    Ok(VerifiedRequestContext::acting_for_job(
        &authority,
        &format!("service:{NATIVE_SOURCE}"),
    ))
}

/// The fail-closed answer of a build that carries no job authority: there is no captured
/// originator record to mint from, and a projection never falls back to a service actor.
#[cfg(not(feature = "jobs"))]
fn originator_context(
    _server: &medulla_server_request_identity::server_context::ServerContext,
    _originator: &str,
) -> Result<VerifiedRequestContext, String> {
    Err(
        "NATIVE_COMPONENT_NO_JOB_AUTHORITY: this build carries no job authority (the \"jobs\" feature is off); the projection is refused"
            .to_string(),
    )
}

/// A failure that may succeed later is redelivered; any other is a refusal.
fn classify(error: String) -> Settle {
    let error = if crate::admin::connector_pack::reproject::projection_error_code(&error) == "BUSY"
    {
        format!("PACK_PROJECTION_STORE_BUSY: {error}")
    } else {
        error
    };
    if crate::admin::connector_pack::reproject::is_retryable_projection_error(&error) {
        Settle::Retry(error)
    } else {
        Settle::Reject(OutboxRejectReason::ProjectionFailed, error)
    }
}

/// The node of one prompt revision.
fn revision_iri(identity: &PromptBlueprintIdentity) -> String {
    format!(
        "urn:medulla:prompt-revision:{}:{}",
        escape_pack_name(&identity.component_id),
        identity.entry_revision
    )
}

/// The node of one pinned dependency: keyed by the component and the exact
/// definition digest the revision requires.
fn reference_iri(component_id: &str, definition_digest: &str) -> String {
    format!(
        "urn:medulla:component-ref:{}:{}",
        escape_pack_name(component_id),
        escape_pack_name(definition_digest)
    )
}

/// An N-Triples string literal.
fn literal(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for character in value.chars() {
        match character {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

fn integer(value: u64) -> String {
    format!("\"{value}\"^^<{XSD_INTEGER}>")
}

/// The N-Triples document one prompt revision projects: the `PromptRevision`
/// node naming its committed identity, schema pin and body pin, and a typed
/// `requires` edge to a `ComponentRef` node for every pinned dependency.
fn prompt_revision_document(
    component: &AgentComponentEntry,
    identity: &PromptBlueprintIdentity,
) -> String {
    let node = revision_iri(identity);
    let mut lines = vec![
        format!("<{node}> <{RDF_TYPE}> <{CORE}PromptRevision> ."),
        format!(
            "<{node}> <{CORE}componentId> {} .",
            literal(&identity.component_id)
        ),
        format!(
            "<{node}> <{CORE}entryRevision> {} .",
            integer(identity.entry_revision)
        ),
        format!(
            "<{node}> <{CORE}schemaRevision> {} .",
            integer(u64::from(identity.schema_revision))
        ),
        format!(
            "<{node}> <{CORE}bodySha256> {} .",
            literal(&identity.body_sha256)
        ),
        format!(
            "<{node}> <{CORE}definitionDigest> {} .",
            literal(&component.definition_digest)
        ),
    ];
    for dependency in &component.requires {
        let reference = reference_iri(&dependency.component_id, &dependency.definition_digest);
        lines.push(format!("<{reference}> <{RDF_TYPE}> <{CORE}ComponentRef> ."));
        lines.push(format!(
            "<{reference}> <{CORE}componentId> {} .",
            literal(&dependency.component_id)
        ));
        lines.push(format!(
            "<{reference}> <{CORE}definitionDigest> {} .",
            literal(&dependency.definition_digest)
        ));
        lines.push(format!("<{node}> <{CORE}requires> <{reference}> ."));
    }
    lines.join("\n") + "\n"
}
