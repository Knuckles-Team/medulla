//! Writes the catalog of a connector from its pack (MEDULLA-TYPED-PACKS-R106.8).
//!
//! The catalog is a pure function of the current head and of what the host stated for it. This
//! module reads both, compares the result with what the graph holds of this connector, and
//! commits only the difference: new nodes arrive and outdated ones leave together. The write is
//! a served change envelope of the agent that made the statement, so its rights, the guard and
//! the audit judge it like any other. Connectors that are ready while another commit runs share
//! the next one; when a shared commit is refused, each is written by itself.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, OnceLock};

use serde_json::Value;
use tokio::sync::{oneshot, RwLock};

use medulla_agent_types::agent_component::AgentComponentEntry;
use medulla_catalog::connector::{
    connector_catalog, connector_node, owns_node, prompt_targets, ConnectorSurface, Member,
    MemberKind, ToolAction, CP,
};
use medulla_catalog::emit::CAT;
use medulla_catalog_types::connector_pack::describe::StatedEffect;
use medulla_catalog_types::connector_pack::overview::PackCatalogProgress;
use medulla_catalog_types::connector_pack::PackEntryKind;
use medulla_kernel::lock_recovery::LockRecovery;
use medulla_mutation_types::mutation_scope::{DurabilityDomain, MutationSurface};
use medulla_persistence_catalog_ledgers::connector_pack::describe::{
    effect_of_pack, ConnectorPackDescribeExt,
};
use medulla_persistence_catalog_ledgers::connector_pack::importer::require_importer;
use medulla_persistence_catalog_ledgers::connector_pack::projection::ConnectorPackProjectionExt;
use medulla_persistence_catalog_ledgers::connector_pack::withdrawn::member_name;
use medulla_persistence_records::agent_library::AgentLibraryStore;
use medulla_persistence_records::connector_pack_rows::catalog_state::{
    CatalogWork, StatedCatalog, WrittenCatalog,
};
use medulla_persistence_records::connector_pack_rows::projection_retry::FailedAttempt;
use medulla_persistence_records::connector_pack_rows::{
    ConnectorPackHeadRow, ConnectorPackMemberRow,
};
use medulla_protocol_types::change_envelope::{
    ChangeEnvelopeDraft, ChangeMutationDraft, MaterialClass,
};
use medulla_protocol_types::mutation_batch::MutationOperation;
use medulla_protocol_types::protocol::{Method, Request};
use medulla_protocol_types_result_contract::change_envelope::{
    ContentVersion, ContentVersionPosition, MaterialOperation, PolicyRecord, PrivacyAttestation,
};
use medulla_rdf::oxrdf::Triple;
use medulla_server_api::state::ServerState;
use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;
use medulla_server_blob::blob::BlobStateExt;
use medulla_types_contract::contract::{Digest256, ResourceId};

/// How often one connector is written again after another writer changed the graph first.
const ATTEMPTS: usize = 5;

/// The difference between what a graph holds of one connector and what it should hold.
#[derive(Clone)]
struct Change {
    graph: String,
    stated_by: String,
    added: Vec<Triple>,
    removed: Vec<Triple>,
}

/// Bring the catalog of `connector` in line with its current head. Answers whether it wrote.
///
/// A head nobody described has no catalog. One that was replaced since its statement keeps the
/// catalog it has: the host describes the new pack, and one commit exchanges the two. So does
/// one whose own graph is not projected (`ready`); a withdrawn pack leaves in every case.
pub(super) async fn follow(
    state: &Arc<RwLock<ServerState>>,
    store: &Arc<AgentLibraryStore>,
    tenant: &str,
    connector: &ResourceId,
    ready: bool,
) -> Result<bool, String> {
    let (library, scope, name) = (Arc::clone(store), tenant.to_string(), connector.clone());
    let head = blocking(move || library.described_connector_pack(&scope, &name)).await?;
    let Some((head, described)) = head.and_then(|mut head| {
        let described = head.catalog.take()?;
        Some((head, described))
    }) else {
        return Ok(false);
    };
    // Without an importer nobody vouches for the pack any more.
    let bootstrap = state.read().await.connector_pack_importers.clone();
    let importer = bootstrap.as_deref();
    let approved = require_importer(store, tenant, connector, importer).is_ok();
    let retried = described.retry().is_some();
    let stated = &described.stated;
    let by = stated.stated_by.as_str();
    // The end the catalog has to come to. One that is there has nothing left to do.
    let end = if approved {
        PackCatalogProgress::Written
    } else {
        PackCatalogProgress::Withdrawn
    };
    let stays = if approved {
        !ready || stated.statement.pack_digest != head.head.pack_digest
    } else {
        described.state() == end
    };
    if stays {
        // A retry of a catalog that stays as it is has nothing left to do.
        if retried {
            record(state, store, tenant, connector, by, CatalogWork::Kept).await?;
        }
        return Ok(false);
    }
    let desired = if approved {
        desired(state, store, tenant, &head, stated).await?
    } else {
        Vec::new()
    };
    let wanted = WrittenCatalog {
        graph: stated.graph.clone(),
        pack_digest: head.head.pack_digest,
        content_digest: content_digest(&desired)?,
    };
    let holds = described.written() == Some(&wanted);
    if holds && described.state() == end {
        if retried {
            record(state, store, tenant, connector, by, CatalogWork::Kept).await?;
        }
        return Ok(false);
    }
    let mut attempt = 0;
    while !holds {
        attempt += 1;
        let change = difference(state, connector.as_str(), stated, &desired).await?;
        if change.added.is_empty() && change.removed.is_empty() {
            break;
        }
        match write_together(state, change).await {
            Ok(()) => break,
            Err(error) if attempt < ATTEMPTS && overtaken(&error) => {}
            Err(error) if overtaken(&error) => {
                return Err(format!("PACK_PROJECTION_STORE_BUSY: {error}"))
            }
            Err(error) => return Err(error),
        }
    }
    let work = if approved {
        CatalogWork::Written(wanted, stated.digest()?)
    } else {
        CatalogWork::Withdrawn(wanted)
    };
    record(state, store, tenant, connector, by, work).await?;
    Ok(true)
}

/// Record a failed attempt at the catalog of `connector`, with the time of the next one.
pub(super) async fn fail(
    state: &Arc<RwLock<ServerState>>,
    store: &Arc<AgentLibraryStore>,
    tenant: &str,
    connector: &ResourceId,
    failed: FailedAttempt,
) -> Result<(), String> {
    let (library, scope, name) = (Arc::clone(store), tenant.to_string(), connector.clone());
    let head = blocking(move || library.described_connector_pack(&scope, &name)).await?;
    let Some(described) = head.and_then(|head| head.catalog) else {
        return Ok(());
    };
    let by = described.stated.stated_by.as_str();
    let work = CatalogWork::Failed(failed);
    record(state, store, tenant, connector, by, work).await
}

/// Another writer committed to the graph between the look at it and the write.
fn overtaken(error: &str) -> bool {
    ["VERSION_CONFLICT", "STALE_VERSION", "BUSY"]
        .iter()
        .any(|code| error.contains(code))
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    medulla_server_api::api::dispatch_support::blocking_task("connector catalog", work).await
}

fn content_digest(triples: &[Triple]) -> Result<Option<Digest256>, String> {
    if triples.is_empty() {
        return Ok(None);
    }
    let document = medulla_rdf::mapping::to_ntriples(triples)?;
    Ok(Some(Digest256::sha256(document.as_bytes())))
}

/// The catalog the head of the pack and the statement of its host amount to.
async fn desired(
    state: &Arc<RwLock<ServerState>>,
    store: &Arc<AgentLibraryStore>,
    tenant: &str,
    head: &ConnectorPackHeadRow,
    described: &StatedCatalog,
) -> Result<Vec<Triple>, String> {
    let blobs = state.read().await.blob_cursors().cloned();
    let blobs = blobs.ok_or_else(|| "BODY_MISSING: Blob substrate disabled".to_string())?;
    let (store, tenant) = (Arc::clone(store), tenant.to_string());
    let (statement, digest) = (described.statement.clone(), head.head.pack_digest.to_hex());
    blocking(move || {
        let connector = &statement.connector;
        let read = |manifest: &str, body: Digest256, length: u64| {
            medulla_server_blob::blob::engine_bodies::read_engine_body(
                blobs.store.as_ref(),
                &tenant,
                manifest,
                body,
                length,
            )
        };
        let stricter: BTreeMap<&str, ToolAction> = statement
            .differences
            .iter()
            .filter_map(|tool| Some((tool.tool.as_str(), action(tool.effect?))))
            .collect();
        let mut members = Vec::new();
        for (member, entry) in store.published_pack_assets(&tenant, connector)? {
            let targets = if member.kind == PackEntryKind::Prompt {
                let manifest = &member.engine_manifest_digest;
                let body = read(manifest, member.body_sha256, member.body_length)?;
                let body: Value = serde_json::from_slice(&body).unwrap_or_default();
                body.get("definition")
                    .map(prompt_targets)
                    .unwrap_or_default()
            } else {
                Vec::new()
            };
            members.push(asset(&member, &entry, targets, &stricter)?);
        }
        let plan = store.prepare_connector_pack_projection(&tenant, connector)?;
        let (mut declaration, mut classes) = (Value::Null, BTreeMap::new());
        for body in &plan.bodies {
            let ontology = body.kind == PackEntryKind::Ontology;
            if !ontology && body.kind != PackEntryKind::Resource {
                continue;
            }
            let bytes = read(&body.engine_manifest_digest, body.body_sha256, body.length)?;
            if ontology {
                let text = std::str::from_utf8(&bytes).map_err(|error| error.to_string())?;
                declared_classes(text, &mut classes)?;
            } else {
                declaration = serde_json::from_slice(&bytes).unwrap_or_default();
            }
        }
        let others = store.connector_names(&tenant)?;
        let triples = connector_catalog(&ConnectorSurface {
            connector: connector.as_str(),
            pack_digest: &digest,
            members: &members,
            declaration: &declaration,
            classes: &classes,
            owner: statement.owner.as_deref(),
            others: &others
                .into_iter()
                .filter(|name| name != connector.as_str())
                .collect(),
        });
        medulla_rdf::mapping::parse_ntriples(&medulla_catalog::emit::to_ntriples(&triples))
    })
    .await
}

fn action(effect: StatedEffect) -> ToolAction {
    match effect {
        StatedEffect::Read => ToolAction::Read,
        StatedEffect::Write => ToolAction::Write,
        StatedEffect::Destroy => ToolAction::Destroy,
    }
}

fn asset(
    member: &ConnectorPackMemberRow,
    entry: &AgentComponentEntry,
    targets: Vec<String>,
    stricter: &BTreeMap<&str, ToolAction>,
) -> Result<Member, String> {
    let name = member_name(member.kind, &member.uri)?;
    let kind = match member.kind {
        PackEntryKind::Prompt => MemberKind::Prompt(targets),
        PackEntryKind::Skill => MemberKind::Skill,
        _ => {
            let stated = stricter.get(name.as_str()).copied();
            MemberKind::Tool(action(effect_of_pack(entry)).stricter(stated))
        }
    };
    Ok(Member {
        kind,
        digest: member.body_sha256.to_hex(),
        // A member without a description carries its own name as its summary.
        description: Some(entry.summary.clone()).filter(|text| *text != name),
        name,
    })
}

/// The named classes an ontology of the pack declares, by local name.
fn declared_classes(ontology: &str, classes: &mut BTreeMap<String, String>) -> Result<(), String> {
    use medulla_rdf::oxrdf::{NamedOrBlankNode, Term};
    let admitted =
        medulla_h_admin_schema::admin::connector_pack::admitted::admitted_text(ontology)?;
    for triple in medulla_rdf::mapping::parse_turtle(&admitted)? {
        let class = matches!(&triple.object, Term::NamedNode(object)
            if object.as_str() == "http://www.w3.org/2002/07/owl#Class")
            && triple.predicate.as_str() == medulla_rdf::oxrdf::vocab::rdf::TYPE.as_str();
        if let (true, NamedOrBlankNode::NamedNode(node)) = (class, &triple.subject) {
            let local = node.as_str().rsplit(['#', '/']).next().unwrap_or_default();
            classes.insert(local.to_string(), node.as_str().to_string());
        }
    }
    Ok(())
}

/// What the graph holds of this connector against what it should hold. The look costs what the
/// connector holds, never the graph: its assets are the nodes that name it.
async fn difference(
    state: &Arc<RwLock<ServerState>>,
    connector: &str,
    described: &StatedCatalog,
    desired: &[Triple],
) -> Result<Change, String> {
    use medulla_rdf::mapping::{expand_focus, export_focus_triples, Focus};
    let core = medulla_server_auth::access::open_named_graph(
        state,
        Some(&described.stated_by),
        &described.graph,
        medulla_isolation::isolation::AccessLevel::Write,
    )
    .await?;
    let (connector, desired) = (connector.to_string(), desired.to_vec());
    let (graph, stated_by) = (described.graph.clone(), described.stated_by.clone());
    blocking(move || {
        let node = format!("<{}>", connector_node(&connector));
        let near = expand_focus(core.as_ref(), std::slice::from_ref(&node), 1).into_ids();
        let assets: Vec<String> = near
            .into_iter()
            .filter(|id| owned(&connector, id))
            .collect();
        // Owners and lineage hops name an asset, so they are one step further.
        let mut nodes: BTreeSet<String> = expand_focus(core.as_ref(), &assets, 1)
            .into_ids()
            .into_iter()
            .filter(|id| owned(&connector, id))
            .collect();
        nodes.insert(node.clone());
        let nodes: Vec<String> = nodes.into_iter().collect();
        let held = export_focus_triples(core.as_ref(), &Focus::of_nodes(&nodes))?;
        let wanted: BTreeSet<String> = desired.iter().map(ToString::to_string).collect();
        let held_keys: BTreeSet<String> = held.iter().map(ToString::to_string).collect();
        let ours = |triple: &Triple| {
            let subject = triple.subject.to_string();
            owned(&connector, &subject) || (subject == node && connector_part(triple))
        };
        Ok(Change {
            graph,
            stated_by,
            added: desired
                .into_iter()
                .filter(|triple| !held_keys.contains(&triple.to_string()))
                .collect(),
            removed: held
                .into_iter()
                .filter(|triple| ours(triple) && !wanted.contains(&triple.to_string()))
                .collect(),
        })
    })
    .await
}

fn owned(connector: &str, id: &str) -> bool {
    owns_node(connector, id.trim_start_matches('<').trim_end_matches('>'))
}

/// What the catalog itself writes on the node of a connector: its label, its type and the
/// lineage to its tools. Other records may say more about a connector.
fn connector_part(triple: &Triple) -> bool {
    let predicate = triple.predicate.as_str();
    predicate == medulla_rdf::oxrdf::vocab::rdfs::LABEL.as_str()
        || (predicate == medulla_rdf::oxrdf::vocab::rdf::TYPE.as_str()
            && triple.object.to_string() == format!("<{CP}Connector>"))
        || predicate == format!("{CAT}lineageTo")
}

type Waiting = (Change, oneshot::Sender<Result<(), String>>);

/// Changes that wait for the running commit.
fn waiting() -> &'static std::sync::Mutex<Vec<Waiting>> {
    static WAITING: OnceLock<std::sync::Mutex<Vec<Waiting>>> = OnceLock::new();
    WAITING.get_or_init(Default::default)
}

/// Write a change in one commit with those that wait beside it.
async fn write_together(state: &Arc<RwLock<ServerState>>, change: Change) -> Result<(), String> {
    static TURN: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
    let (answer, mut answered) = oneshot::channel();
    waiting()
        .lock_or_panic("waiting connector catalogs")
        .push((change, answer));
    let _turn = TURN.get_or_init(Default::default).lock().await;
    if let Ok(answer) = answered.try_recv() {
        return answer;
    }
    let mine = std::mem::take(&mut *waiting().lock_or_panic("waiting connector catalogs"));
    for group in groups(mine) {
        let joined: Vec<&Change> = group.iter().map(|(change, _)| change).collect();
        let result = commit(state, &joined).await;
        let alone = result.is_err() && group.len() > 1;
        for (change, answer) in group {
            let result = if alone {
                commit(state, &[&change]).await
            } else {
                result.clone()
            };
            // A caller that is gone reads the graph again when its event is delivered again.
            let _ = answer.send(result);
        }
    }
    answered
        .await
        .map_err(|_| "PACK_PROJECTION_STORE_BUSY: the shared catalog commit was given up".into())
        .and_then(|answer| answer)
}

/// Changes that can share a commit: one graph, one writer, and no more triples than one batch
/// may carry.
fn groups(waiting: Vec<Waiting>) -> Vec<Vec<Waiting>> {
    let knobs = medulla_server_api_knob_config::knob_config::knobs();
    let bound = usize::try_from(knobs.catalog_onboard_batch_max_triples).unwrap_or(usize::MAX);
    let mut groups: Vec<(usize, Vec<Waiting>)> = Vec::new();
    for (change, answer) in waiting {
        let size = change.added.len() + change.removed.len();
        let fits = |(held, group): &&mut (usize, Vec<Waiting>)| {
            let first = &group[0].0;
            held.saturating_add(size) <= bound
                && (&first.graph, &first.stated_by) == (&change.graph, &change.stated_by)
        };
        match groups.iter_mut().find(fits) {
            Some((held, group)) => {
                *held += size;
                group.push((change, answer));
            }
            None => groups.push((size, vec![(change, answer)])),
        }
    }
    groups.into_iter().map(|(_, group)| group).collect()
}

/// One served change envelope: the outdated triples leave and the new ones arrive.
async fn commit(state: &Arc<RwLock<ServerState>>, changes: &[&Change]) -> Result<(), String> {
    let Some(first) = changes.first() else {
        return Ok(());
    };
    let document = |part: fn(&Change) -> &Vec<Triple>| {
        let triples: Vec<Triple> = changes.iter().flat_map(|c| part(c).clone()).collect();
        medulla_rdf::mapping::to_ntriples(&triples)
    };
    let (removed, added) = (document(|c| &c.removed)?, document(|c| &c.added)?);
    let mut methods = Vec::new();
    if !removed.is_empty() {
        methods.push(Method::RemoveTriples {
            turtle: String::new(),
            ntriples: removed.clone(),
        });
    }
    if !added.is_empty() {
        methods.push(Method::AddTriples {
            turtle: String::new(),
            ntriples: added.clone(),
            nquads: String::new(),
            trig: String::new(),
            replace_named: false,
        });
    }
    let digest = Digest256::framed(
        b"eg/connector-catalog-write/v1",
        &[first.graph.as_bytes(), removed.as_bytes(), added.as_bytes()],
    )?
    .to_hex();
    let context = writer(state, &first.stated_by).await?;
    // Each attempt is an envelope of its own: a refused one must not answer for the next.
    let attempt = context
        .attempt_nonce()
        .ok_or("the writer of a catalog has no attempt identity")?;
    let request = Request {
        id: 0,
        graph: first.graph.clone(),
        auth_token: String::new(),
        agent_id: Some(context.agent_id().to_string()),
        method: Method::ApplyChangeEnvelopeDraft {
            draft: Box::new(envelope(
                &context,
                &first.graph,
                &digest,
                &attempt.to_hex(),
                methods,
            )),
        },
        trace_id: None,
    };
    let response =
        medulla_server_api::api::reentry::dispatch_verified_request(state, request, context).await;
    response
        .refusal_text()
        .map_or(Ok(()), |refusal| Err(refusal.to_string()))
}

fn envelope(
    context: &VerifiedRequestContext,
    graph: &str,
    digest: &str,
    attempt: &str,
    methods: Vec<Method>,
) -> ChangeEnvelopeDraft {
    let name = format!("connector-catalog:{digest}:{attempt}");
    let operations = methods
        .into_iter()
        .zip(0..)
        .map(|(method, ordinal)| MutationOperation {
            ordinal,
            surface: MutationSurface::Graph,
            domain: DurabilityDomain::GraphRows,
            method,
        })
        .collect();
    ChangeEnvelopeDraft {
        schema_version: 1,
        envelope_id: name.clone(),
        mutation: ChangeMutationDraft {
            batch_id: name.clone(),
            placement_epoch: 0,
            expected_graph_version: None,
            fencing_token: None,
            operations,
            outbox: Vec::new(),
        },
        privacy: PrivacyAttestation {
            policy_version: "none".into(),
            sanitizer_version: "none".into(),
            sanitized_payload_digest: digest.to_string(),
        },
        material_class: MaterialClass::Attested,
        content_version: ContentVersion {
            object_id: name.clone(),
            digest_algorithm: "sha256".into(),
            digest: digest.to_string(),
            previous_digest: None,
            source_version: ContentVersionPosition::Sequence(1),
        },
        cursor: None,
        lineage: Vec::new(),
        policies: vec![PolicyRecord {
            policy_id: format!("policy:{name}"),
            operation: MaterialOperation::Upsert,
            object_id: name,
            tenant: context.tenant().to_string(),
            classification: "internal".into(),
            policy_version: "graph-readers-1".into(),
            subject_set_digest: Digest256::sha256(graph.as_bytes()).to_hex(),
            retention_policy: "default".into(),
            legal_hold: false,
        }],
        evidence: Vec::new(),
        features: Vec::new(),
        blobs: Vec::new(),
    }
}

/// The agent that described the pack, with the one scope the write needs.
async fn writer(
    state: &Arc<RwLock<ServerState>>,
    stated_by: &str,
) -> Result<VerifiedRequestContext, String> {
    let (anonymous, server) = {
        let state = state.read().await;
        (state.local_anonymous, state.context.clone())
    };
    if anonymous {
        // Each write has a key of its own, as with a job authority: what is left to write is
        // read from the head and the graph, never from an earlier answer.
        return Ok(VerifiedRequestContext::anonymous_local(None));
    }
    super::originator_with(&server, stated_by, super::CATALOG_SCOPES)
}

/// Record on the head how the work on its catalog ended.
async fn record(
    state: &Arc<RwLock<ServerState>>,
    store: &Arc<AgentLibraryStore>,
    tenant: &str,
    connector: &ResourceId,
    stated_by: &str,
    work: CatalogWork,
) -> Result<(), String> {
    let verified = writer(state, stated_by).await?;
    let context = medulla_persistence_records::agent_library::context::bind_agent_library_context(
        store,
        0,
        &verified,
        super::unbound_context(tenant),
        "connector-pack:reproject",
        true,
    )?;
    let (store, connector) = (Arc::clone(store), connector.clone());
    blocking(move || store.end_catalog_work(context, &connector, work)).await
}
