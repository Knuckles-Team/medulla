//! Writes the catalog of a connector from its pack (MEDULLA-TYPED-PACKS-R106.8).
//!
//! The catalog is a pure function of the current head and of what the host stated for it. This
//! module reads both, compares the result with what the graph holds of this connector, and
//! commits only the difference: new nodes arrive and outdated ones leave together. The write is
//! a served change envelope of the agent that made the statement, so its rights, the guard and
//! the audit judge it like any other. Connectors that are ready while another commit runs share
//! the next one; when one of them is refused, the others are written without it.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use serde_json::Value;
use tokio::sync::{oneshot, RwLock};

use medulla_agent_types::agent_component::AgentComponentEntry;
use medulla_catalog::connector::{
    connector_catalog, connector_node, owns_node, prompt_targets, AssetKind, ConnectorSurface,
    Member, MemberKind, Template, ToolAction, CP,
};
use medulla_catalog::emit::{Object, CAT};
use medulla_catalog_types::connector_pack::describe::StatedEffect;
use medulla_catalog_types::connector_pack::namespace::{is_of_the_engine, ClassClaims};
use medulla_catalog_types::connector_pack::overview::{PackCatalogProgress, RedactedTexts};
use medulla_catalog_types::connector_pack::PackEntryKind;
use medulla_kernel::commit_clock::{self, CommitClock};
use medulla_kernel::kernel::dispatch_support::{with_marked_row_work, MarkedRowWork};
use medulla_kernel::lock_recovery::LockRecovery;
use medulla_mutation_types::mutation_scope::{DurabilityDomain, MutationSurface};
use medulla_persistence_catalog_ledgers::connector_pack::describe::{
    effect_of_pack, ConnectorPackDescribeExt,
};
use medulla_persistence_catalog_ledgers::connector_pack::importer::require_importer;
use medulla_persistence_catalog_ledgers::connector_pack::projection::ConnectorPackProjectionExt;
use medulla_persistence_catalog_ledgers::connector_pack::withdrawn::{entry_name, member_name};
use medulla_persistence_catalog_ledgers::connector_pack::ConnectorPackCatalogExt;
use medulla_persistence_records::agent_library::AgentLibraryStore;
use medulla_persistence_records::connector_pack_rows::catalog_state::{
    CatalogWork, StatedCatalog, WrittenCatalog,
};
use medulla_persistence_records::connector_pack_rows::{
    ConnectorPackHeadRow, ConnectorPackMemberRow,
};
use medulla_protocol_types::change_envelope::{
    admits_identifier, redacted_attested_text, ChangeEnvelopeDraft, ChangeMutationDraft,
    MaterialClass,
};
use medulla_protocol_types::mutation_batch::MutationOperation;
use medulla_protocol_types::protocol::{Method, Request};
use medulla_protocol_types_result_contract::change_envelope::{
    ContentVersion, ContentVersionPosition, MaterialOperation, PolicyRecord, PrivacyAttestation,
};
use medulla_protocol_types_result_contract::result_contract::transactions::{
    ChangeEnvelopeBatch, ChangeEnvelopeOutcome,
};
use medulla_protocol_types_result_contract::support_04::ResultPayload;
use medulla_rdf::oxrdf::Triple;
use medulla_server_api::state::ServerState;
use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;
use medulla_server_api_knob_config::routed_write_coalescer::{
    before_the_lane, before_the_lane_until, with_graph_lane, BeforeTheLane,
};
use medulla_server_blob::blob::BlobStateExt;
use medulla_types_contract::contract::{Digest256, ResourceId};

use super::window::Seat;
use super::RetryAt;
use crate::admin::connector_pack::reproject::projection_error_code;
use crate::connector_pack_projection::failure_words::{
    names_places, PackTerms, NOT_DESCRIBED_BY_THE_HOST,
};

mod parts;
mod spent;

use spent::{Carried, SPENT};

/// Report where the seconds of the shared commits went since the last report.
pub(super) fn report_commits() {
    SPENT.report();
}

/// How often one connector is written again after another writer changed the graph first.
const ATTEMPTS: usize = 5;

/// How often a change may lose its race against the other writers of the graph. The next time it
/// keeps the lane of the graph while it is evaluated, so that it is written for certain.
const RACES: usize = 2;

/// The difference between what a graph holds of one connector and what it should hold.
#[derive(Clone)]
struct Change {
    connector: String,
    tenant: String,
    graph: String,
    stated_by: String,
    added: Vec<Triple>,
    removed: Vec<Triple>,
    /// Classes this connector no longer vouches for; see [`given_up`].
    classes: Vec<String>,
    /// How often another writer came first.
    overtaken: usize,
}

impl Change {
    fn size(&self) -> usize {
        self.added.len() + self.removed.len()
    }
}

/// Bring the catalog of `connector` in line with its current head. Answers whether it wrote.
///
/// A head nobody described has no catalog. One that was replaced since its statement keeps the
/// catalog it has: the host describes the new pack, and one commit exchanges the two. So does
/// one whose own graph is not projected (`graph`); a withdrawn pack leaves in every case.
///
/// The catalog is made ready while the graph is written, and nothing of it is committed before
/// the graph is visible.
pub(super) async fn follow(
    state: &Arc<RwLock<ServerState>>,
    store: &Arc<AgentLibraryStore>,
    tenant: &str,
    connector: &ResourceId,
    graph: OwnGraph,
    seat: &Arc<Seat>,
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
        stated.statement.pack_digest != head.head.pack_digest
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
    let gate = approved.then(|| Gate {
        state: Arc::clone(state),
        store: Arc::clone(store),
        tenant: tenant.to_string(),
        connector: connector.clone(),
        record: head.head.record_id.clone(),
        graph,
    });
    let kept = async {
        if retried {
            record(state, store, tenant, connector, by, CatalogWork::Kept).await?;
        }
        Ok(false)
    };
    let (desired, redacted, claims) = if approved {
        let desired = desired(state, store, tenant, &head, stated).await;
        match (&gate, desired) {
            (_, Ok(desired)) => desired,
            // Without its graph the catalog stays as it is, whatever is wrong with the new one.
            (Some(gate), Err(_)) if !gate.visible().await? => return kept.await,
            (_, Err(error)) => return Err(error),
        }
    } else {
        Default::default()
    };
    let wanted = WrittenCatalog {
        graph: stated.graph.clone(),
        pack_digest: head.head.pack_digest,
        content_digest: content_digest(&desired)?,
        redacted,
        refused_classes: claims.refused_classes(),
        open_namespaces: claims.open.clone(),
    };
    let holds = described.written() == Some(&wanted);
    if holds {
        if let Some(gate) = &gate {
            if !gate.visible().await? {
                return kept.await;
            }
        }
    }
    if holds && described.state() == end {
        return kept.await;
    }
    if !holds {
        if let Err(error) = only_the_host(state, by).await {
            return match &gate {
                Some(gate) if !gate.visible().await? => kept.await,
                _ => Err(error),
            };
        }
    }
    if !holds {
        let mut attempt = 0;
        loop {
            attempt += 1;
            let refused = claims.refused.keys().cloned().collect();
            let mut change =
                difference(state, tenant, connector.as_str(), stated, &desired, refused).await?;
            change.overtaken = attempt - 1;
            if attempt == 1 && parts::is_large(change.size()) && change.classes.is_empty() {
                // It has a commit of its own, so it is evaluated while its graph is written. What
                // refuses it here may be gone when it is its turn, so it comes again as any other.
                if let Some(gate) = &gate {
                    match write_ahead(state, change, gate, seat).await? {
                        Some(again) => change = again,
                        None => break,
                    }
                    seat.resume();
                }
            }
            if let Some(gate) = &gate {
                if !gate.visible().await? {
                    return kept.await;
                }
            }
            if change.size() == 0 && change.classes.is_empty() {
                break;
            }
            let written = {
                let _held = at_rest(change.size()).await?;
                seat.rest();
                write_together(state, change).await
            };
            match written {
                Ok(()) => break,
                Err(error) if attempt < ATTEMPTS && overtaken(&error) => seat.resume(),
                Err(error) if overtaken(&error) => {
                    return Err(format!("PACK_PROJECTION_STORE_BUSY: {error}"))
                }
                Err(error) => return Err(error),
            }
        }
    }
    if !wanted.redacted.is_empty() {
        tracing::warn!(
            code = "CONNECTOR_CATALOG_TEXT_REDACTED",
            connector = connector.as_str(),
            count = wanted.redacted.count,
            texts = ?wanted.redacted.names,
            "texts of a connector stand in the catalog without the host identity they name"
        );
    }
    if !wanted.refused_classes.is_empty() {
        tracing::warn!(
            code = "CONNECTOR_CLASS_OF_ANOTHER_CONNECTOR",
            connector = connector.as_str(),
            count = wanted.refused_classes.count,
            classes = ?wanted.refused_classes.classes,
            "a connector declares classes in the namespace of another one; its catalog does not \
             say that they are classes"
        );
    }
    let work = if approved {
        CatalogWork::Written(wanted, stated.digest()?)
    } else {
        CatalogWork::Withdrawn(wanted)
    };
    record(state, store, tenant, connector, by, work).await?;
    Ok(true)
}

/// Refuse the catalog that an agent described who is no System identity: the nodes of a connector
/// confer authority, and the engine takes them from nobody else. Said here in words that help;
/// the guard of the graph judges the write itself.
async fn only_the_host(state: &Arc<RwLock<ServerState>>, stated_by: &str) -> Result<(), String> {
    if state.read().await.isolation.is_system(stated_by) {
        return Ok(());
    }
    Err(format!(
        "{NOT_DESCRIBED_BY_THE_HOST}: '{stated_by}' described the pack and is no System identity"
    ))
}

/// Record a failed attempt at the catalog of `connector`, with the time of the next one.
pub(super) async fn fail(
    state: &Arc<RwLock<ServerState>>,
    store: &Arc<AgentLibraryStore>,
    tenant: &str,
    connector: &ResourceId,
    at: RetryAt,
    error: &str,
) -> Result<(), String> {
    let (library, scope, name) = (Arc::clone(store), tenant.to_string(), connector.clone());
    let head = blocking(move || library.described_connector_pack(&scope, &name)).await?;
    let Some((head, described)) = head.and_then(|mut head| {
        let described = head.catalog.take()?;
        Some((head, described))
    }) else {
        return Ok(());
    };
    let mut terms = PackTerms::default();
    if names_places(&projection_error_code(error)) {
        if let Ok((said, ..)) = desired(state, store, tenant, &head, &described.stated).await {
            terms.add_triples(&said);
        }
    }
    let failed = at.failed(connector, error, &terms);
    let by = described.stated.stated_by.as_str();
    let work = CatalogWork::Failed(failed);
    record(state, store, tenant, connector, by, work).await
}

/// Another writer committed to the graph between the look at it and the write.
fn overtaken(error: &str) -> bool {
    [
        "VERSION_CONFLICT",
        "STALE_VERSION",
        "WRITE_CONFLICT",
        "BUSY",
    ]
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
) -> Result<(Vec<Triple>, RedactedTexts, ClassClaims), String> {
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
        // The tools and skills of the pack by the component a template pins.
        let mut names: BTreeMap<String, (AssetKind, String)> = BTreeMap::new();
        for (member, entry) in store.published_pack_assets(&tenant, connector)? {
            let targets = if member.kind == PackEntryKind::Prompt {
                let manifest = &member.engine_manifest_digest;
                let body = read(manifest, member.body_sha256, member.body_length)?;
                let body: Value = serde_json::from_slice(&body).unwrap_or_default();
                prompt_targets(body.get("definition").unwrap_or(&body))
            } else {
                Vec::new()
            };
            let asset = asset(&member, &entry, targets, &stricter)?;
            let kind = match asset.kind {
                MemberKind::Tool(_) => Some(AssetKind::Tool),
                MemberKind::Skill => Some(AssetKind::Skill),
                MemberKind::Prompt(_) | MemberKind::Resource => None,
            };
            if let Some(kind) = kind {
                names.insert(member.component_id, (kind, asset.name.clone()));
            }
            members.push(asset);
        }
        let templates = templates(&store, &tenant, connector, &members, &names)?;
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
        let own = classes.values().map(String::as_str);
        let own = own.filter(|class| !is_of_the_engine(connector.as_str(), class));
        let names = store.connector_names(&tenant)?;
        let claims = ClassClaims::judge(connector.as_str(), own, &names);
        let mut triples = connector_catalog(&ConnectorSurface {
            connector: connector.as_str(),
            pack_digest: &digest,
            members: &members,
            templates: &templates,
            declaration: &declaration,
            classes: &classes,
            owner: statement.owner.as_deref(),
            refused: &claims.refused.keys().cloned().collect(),
        });
        let redacted = redact(&mut triples);
        let document = medulla_catalog::emit::to_ntriples(&triples);
        let triples = medulla_rdf::mapping::parse_ntriples(&document)?;
        Ok((triples, redacted, claims))
    })
    .await
}

/// Replace what the store refuses in a text, so that one description that quotes an address does
/// not cost a connector its catalog. An IRI cannot be changed without naming something else, so a
/// statement with a refused one is left out. Names the places, never what stood in them.
fn redact(triples: &mut Vec<medulla_catalog::emit::Triple>) -> RedactedTexts {
    let mut redacted = RedactedTexts::default();
    triples.retain_mut(|triple| {
        let stays = admits_identifier(&triple.subject)
            && match &mut triple.object {
                Object::Iri(iri) => admits_identifier(iri),
                Object::Integer(_) => true,
                Object::Literal(text) => match redacted_attested_text(text) {
                    Some(stored) => {
                        *text = stored;
                        redacted.note(place_of(&triple.subject, &triple.predicate));
                        true
                    }
                    None => true,
                },
            };
        if !stays {
            redacted.note(place_of(&triple.subject, &triple.predicate));
        }
        stays
    });
    redacted
}

/// `tool:<name>.description` for the description of a tool. The node of an asset whose name holds
/// what the store refuses names its digest.
fn place_of(subject: &str, predicate: &str) -> String {
    let asset = subject
        .strip_prefix("urn:arbora:asset:")
        .and_then(|rest| rest.split_once(':'))
        .map_or(subject, |(_, asset)| asset);
    let field = predicate.rsplit(['#', '/']).next().unwrap_or(predicate);
    let field = if field == "comment" {
        "description"
    } else {
        field
    };
    format!("{asset}.{field}")
}

/// The published templates of the pack whose prompt the head holds.
fn templates(
    store: &AgentLibraryStore,
    tenant: &str,
    connector: &ResourceId,
    members: &[Member],
    names: &BTreeMap<String, (AssetKind, String)>,
) -> Result<Vec<Template>, String> {
    use medulla_agent_types::agent_library::AgentLibraryLifecycle::Published;
    use medulla_agent_types::agent_template::{TemplateBlock, TemplateOrigin};
    let prompts: BTreeSet<&str> = members
        .iter()
        .filter(|member| matches!(member.kind, MemberKind::Prompt(_)))
        .map(|member| member.name.as_str())
        .collect();
    let mut found = Vec::new();
    for template in store
        .templates_of_connector(tenant, connector.as_str())?
        .into_values()
    {
        let TemplateOrigin::PackPrompt { prompt, .. } = template.origin else {
            continue;
        };
        if template.lifecycle != Published || !prompts.contains(prompt.as_str()) {
            continue;
        }
        let pins = template.base.tools.iter().chain(&template.base.skills);
        found.push(Template {
            digest: template
                .definition_digest
                .trim_start_matches("sha256:")
                .to_string(),
            describes: medulla_h_admin_content::agent_library_projection::map::template_iri(
                tenant,
                &template.template_id,
            ),
            goal: template.goal,
            blocked: template.blocked.map(TemplateBlock::as_str),
            uses: pins
                .filter_map(|pin| names.get(&pin.component_id).cloned())
                .collect(),
            prompt,
        });
    }
    Ok(found)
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
    let title = entry_name(&member.component_id);
    let kind = match member.kind {
        PackEntryKind::Prompt => MemberKind::Prompt(targets),
        PackEntryKind::Skill => MemberKind::Skill,
        PackEntryKind::Resource => MemberKind::Resource,
        _ => {
            let stated = stricter.get(name.as_str()).copied();
            MemberKind::Tool(action(effect_of_pack(entry)).stricter(stated))
        }
    };
    Ok(Member {
        kind,
        digest: member.body_sha256.to_hex(),
        // A member without a description carries its own name as its summary.
        description: Some(entry.summary.clone())
            .filter(|text| *text != name && Some(text) != title.as_ref()),
        title,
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
    tenant: &str,
    connector: &str,
    described: &StatedCatalog,
    desired: &[Triple],
    refused: Vec<String>,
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
    let tenant = tenant.to_string();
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
        let removed: Vec<Triple> = held
            .into_iter()
            .filter(|triple| ours(triple) && !wanted.contains(&triple.to_string()))
            .collect();
        let refused = refused.into_iter().map(|class| format!("<{class}>"));
        let no_more_served = removed
            .iter()
            .filter(|triple| serves(triple.predicate.as_str()));
        let classes: BTreeSet<String> = refused
            .chain(no_more_served.map(|triple| triple.object.to_string()))
            .collect();
        Ok(Change {
            connector: connector.clone(),
            tenant,
            graph,
            stated_by,
            added: desired
                .into_iter()
                .filter(|triple| !held_keys.contains(&triple.to_string()))
                .collect(),
            removed,
            classes: classes.into_iter().collect(),
            overtaken: 0,
        })
    })
    .await
}

fn serves(predicate: &str) -> bool {
    predicate == format!("{CP}servesClass")
}

/// The line that says of `class` that it is one, as a triple is shown.
fn typed(class: &str) -> String {
    let says = medulla_rdf::oxrdf::vocab::rdf::TYPE.as_str();
    format!("{class} <{says}> <http://www.w3.org/2002/07/owl#Class>")
}

/// The statements that something is a class which the changes of one commit leave without a
/// connector behind them, by the place of the change that takes them out. A class node belongs
/// to no connector, so its statement goes when no asset serves the class any more, or when only
/// the connector that may not declare it does. Asked in the turn that commits: the connectors
/// beside it wrote before or come after. `near` holds what the graph says around those classes.
fn given_up(near: &[Triple], changes: &[Arc<Change>]) -> Vec<Vec<Triple>> {
    let all = |of: fn(&Change) -> &Vec<Triple>| -> BTreeSet<String> {
        let triples = changes.iter().flat_map(|change| of(change).iter());
        triples.map(ToString::to_string).collect()
    };
    let (added, removed) = (all(|change| &change.added), all(|change| &change.removed));
    let mut open: BTreeMap<String, &Triple> = near.iter().map(|t| (t.to_string(), t)).collect();
    let mut left = Vec::new();
    for change in changes {
        let another_serves = |class: &str| {
            near.iter().any(|triple| {
                let asset = triple.subject.to_string();
                serves(triple.predicate.as_str())
                    && triple.object.to_string() == class
                    && asset.starts_with("<urn:arbora:asset:")
                    && !owned(&change.connector, &asset)
                    && !removed.contains(&triple.to_string())
            })
        };
        let classes = change
            .classes
            .iter()
            .filter(|class| !added.contains(&typed(class)) && !another_serves(class));
        let statements = classes.filter_map(|class| open.remove(&typed(class)));
        left.push(statements.cloned().collect());
    }
    left
}

fn owned(connector: &str, id: &str) -> bool {
    owns_node(connector, id.trim_start_matches('<').trim_end_matches('>'))
}

/// What the catalog itself writes on the node of a connector: its label, its type, the digest of
/// its pack and the lineage to its tools. Other records may say more about a connector.
fn connector_part(triple: &Triple) -> bool {
    let predicate = triple.predicate.as_str();
    predicate == medulla_rdf::oxrdf::vocab::rdfs::LABEL.as_str()
        || (predicate == medulla_rdf::oxrdf::vocab::rdf::TYPE.as_str()
            && triple.object.to_string() == format!("<{CP}Connector>"))
        || predicate == format!("{CP}packVersion")
        || predicate == format!("{CAT}lineageTo")
}

/// What the projection of the graph of a pack came to, once it ended.
pub(super) type OwnGraph = tokio::sync::watch::Receiver<Option<bool>>;

/// What the catalog of a head waits for before it is committed.
#[derive(Clone)]
struct Gate {
    state: Arc<RwLock<ServerState>>,
    store: Arc<AgentLibraryStore>,
    tenant: String,
    connector: ResourceId,
    /// The head the catalog is made from.
    record: String,
    graph: OwnGraph,
}

impl Gate {
    /// Wait for the projection of the graph, and tell whether it is the graph of this head that
    /// readers see. A head that was replaced meanwhile has an event of its own.
    async fn visible(&self) -> Result<bool, String> {
        let mut graph = self.graph.clone();
        let projected = match graph.wait_for(Option::is_some).await {
            Ok(done) => *done == Some(true),
            Err(_) => false,
        };
        if !projected {
            return Ok(false);
        }
        let (store, tenant) = (Arc::clone(&self.store), self.tenant.clone());
        let connector = self.connector.clone();
        let status = blocking(move || store.connector_pack_status(&tenant, &connector)).await?;
        Ok(status.head.is_some_and(|head| {
            head.record_id == self.record
                && head.visible_record_id.as_deref() == Some(self.record.as_str())
        }))
    }
}

/// Write a large change in a commit of its own, evaluated while the graph of its pack is written.
/// Answers the change when it is not written.
///
/// Its place among the changes that wait is taken first, so what is evaluated ahead stays within
/// the bound of [`TRIPLES_AT_REST`].
///
/// The commit waits until that graph is visible and it is the turn of the change. A policy that
/// changed since the writer was admitted ends the attempt, so the writer is admitted anew.
async fn write_ahead(
    state: &Arc<RwLock<ServerState>>,
    change: Change,
    gate: &Gate,
    seat: &Arc<Seat>,
) -> Result<Option<Change>, String> {
    type Held = (Instant, tokio::sync::SemaphorePermit<'static>);

    let _rest = at_rest(change.size()).await?;
    let policy = state.read().await.isolation.policy_revision();
    // Held until the commit has answered.
    let held: Arc<std::sync::Mutex<Option<Held>>> = Arc::default();
    let ready = {
        let (gate, seat, held) = (gate.clone(), Arc::clone(seat), Arc::clone(&held));
        async move {
            if !gate.visible().await? {
                return Err("UNAVAILABLE: the graph of the pack is not visible".to_string());
            }
            seat.rest();
            let closed = |_| "UNAVAILABLE: the turns of the catalogs are closed".to_string();
            let turn = turns().acquire().await.map_err(closed)?;
            if gate.state.read().await.isolation.policy_revision() != policy {
                return Err("WRITE_CONFLICT: the policy changed before the commit".to_string());
            }
            *held.lock_or_panic("the turn of a catalog") = Some((Instant::now(), turn));
            Ok(())
        }
    };
    let changes = [Arc::new(change)];
    let written = Box::pin(commit(state, &changes, Some(Box::pin(ready)))).await;
    let held = held.lock_or_panic("the turn of a catalog").take();
    let [change] = changes;
    let Err(refused) = written else {
        if let Some((began, _)) = held {
            PACE.note(change.size(), began);
        }
        return Ok(None);
    };
    tracing::debug!(
        connector = %change.connector,
        error = %refused.error,
        "a catalog that was evaluated ahead is written in its turn"
    );
    Ok(Some(Arc::unwrap_or_clone(change)))
}

/// How many triples the changes that wait for a commit may hold together, so that packs which
/// gave their place away do not fill the memory. A larger change waits until it is alone.
const TRIPLES_AT_REST: u32 = 1_000_000;

/// Until a change of `triples` may rest. The pack keeps its place meanwhile, so no further one
/// starts.
async fn at_rest(triples: usize) -> Result<tokio::sync::SemaphorePermit<'static>, String> {
    static ROOM: tokio::sync::Semaphore =
        tokio::sync::Semaphore::const_new(TRIPLES_AT_REST as usize);
    let wanted = u32::try_from(triples).map_or(TRIPLES_AT_REST, |size| size.min(TRIPLES_AT_REST));
    let closed = |_| "UNAVAILABLE: the room for waiting catalogs is closed".to_string();
    ROOM.acquire_many(wanted).await.map_err(closed)
}

type Waiting = (Arc<Change>, oneshot::Sender<Result<(), String>>);

/// Changes that wait for the running commit.
fn waiting() -> &'static std::sync::Mutex<Vec<Waiting>> {
    static WAITING: OnceLock<std::sync::Mutex<Vec<Waiting>>> = OnceLock::new();
    WAITING.get_or_init(Default::default)
}

/// How many groups of catalogs are on their way at once: while one is written, the ones after it
/// are evaluated (MEDULLA-TYPED-PACKS-R106.30).
const TURNS: u32 = 3;

/// The turns of the groups. One that takes a statement about a class out has all of them: it asks
/// the graph which connector still serves the class, and nobody may be about to change that.
fn turns() -> &'static tokio::sync::Semaphore {
    static ALL: OnceLock<tokio::sync::Semaphore> = OnceLock::new();
    ALL.get_or_init(|| tokio::sync::Semaphore::new(TURNS as usize))
}

/// Write a change in one commit with those that wait beside it.
async fn write_together(state: &Arc<RwLock<ServerState>>, change: Change) -> Result<(), String> {
    let closed = |_| "UNAVAILABLE: the turns of the catalogs are closed".to_string();
    let (answer, mut answered) = oneshot::channel();
    let began = Instant::now();
    waiting()
        .lock_or_panic("waiting connector catalogs")
        .push((Arc::new(change), answer));
    let mut turn = turns().acquire().await.map_err(closed)?;
    SPENT.waited(began);
    if let Ok(answer) = answered.try_recv() {
        return answer;
    }
    let mine = std::mem::take(&mut *waiting().lock_or_panic("waiting connector catalogs"));
    if mine.iter().any(|(change, _)| !change.classes.is_empty()) {
        // Given back first: two that wait for all while each holds one would wait for ever.
        drop(turn);
        turn = turns().acquire_many(TURNS).await.map_err(closed)?;
    }
    // On the heap, like the request in it: every caller up to the worker would hold it on its
    // stack otherwise.
    let commit =
        |changes: Vec<Arc<Change>>| Box::pin(async move { commit(state, &changes, None).await });
    write_all(mine, triples_of_a_turn(), commit).await;
    drop(turn);
    answered
        .await
        .map_err(|_| "PACK_PROJECTION_STORE_BUSY: the shared catalog commit was given up".into())
        .and_then(|answer| answer)
}

/// Write the changes in groups and answer each. A refused one may name what a change behind it
/// brings, such as a term of another connector, so it is tried again after each commit that wrote
/// something. It is answered with its refusal when no commit follows any more.
async fn write_all<F>(changes: Vec<Waiting>, bound: usize, commit: impl Fn(Vec<Arc<Change>>) -> F)
where
    F: std::future::Future<Output = Result<(), Refused>>,
{
    let mut open: VecDeque<_> = groups(changes, bound).into();
    let mut refused = Vec::new();
    while let Some(group) = open.pop_front() {
        let (wrote, more) = write_group(group, &commit).await;
        refused.extend(more);
        if wrote && !refused.is_empty() {
            let again = refused.drain(..).map(|(change, _)| change).collect();
            for group in groups(again, bound).into_iter().rev() {
                open.push_front(group);
            }
        }
    }
    for ((_, answer), error) in refused {
        let _ = answer.send(Err(error));
    }
}

/// Write the changes of one group in one commit and answer each that is written. A refused change
/// is given back with its refusal, and the others are written without it. The first value tells
/// whether anything was written.
async fn write_group<F>(
    mut group: Vec<Waiting>,
    commit: &impl Fn(Vec<Arc<Change>>) -> F,
) -> (bool, Vec<(Waiting, String)>)
where
    F: std::future::Future<Output = Result<(), Refused>>,
{
    let (mut wrote, mut refused) = (false, Vec::new());
    let mut refuse = |(change, answer): Waiting, error: String| {
        if overtaken(&error) {
            // Its caller has to look at the graph again first.
            let _ = answer.send(Err(error));
        } else {
            refused.push(((change, answer), error));
        }
    };
    while !group.is_empty() {
        let joined: Vec<Arc<Change>> = group.iter().map(|(change, _)| Arc::clone(change)).collect();
        let began = Instant::now();
        // A caller that is gone reads the graph again when its event is delivered again, so an
        // answer nobody waits for is dropped.
        match commit(joined).await {
            Ok(()) => {
                let written = group.iter().map(|(change, _)| change.size()).sum();
                PACE.note(written, began);
                wrote = true;
                for (_, answer) in group.drain(..) {
                    let _ = answer.send(Ok(()));
                }
            }
            Err(Refused {
                place: Some(place),
                error,
            }) if place < group.len() => refuse(group.remove(place), error),
            Err(stopped) if group.len() == 1 => {
                for one in group.drain(..) {
                    refuse(one, stopped.error.clone());
                }
            }
            // Nobody says which change it was: each is written by itself.
            Err(_) => {
                for (change, answer) in group.drain(..) {
                    match commit(vec![Arc::clone(&change)]).await {
                        Ok(()) => {
                            wrote = true;
                            let _ = answer.send(Ok(()));
                        }
                        Err(stopped) => refuse((change, answer), stopped.error),
                    }
                }
            }
        }
    }
    (wrote, refused)
}

/// A refused commit, with the place of the change it is about when the refusal names one.
struct Refused {
    place: Option<usize>,
    error: String,
}

impl From<String> for Refused {
    fn from(error: String) -> Self {
        Self { place: None, error }
    }
}

/// How long the commits of catalogs took lately, in nanoseconds for each triple.
struct Pace {
    per_triple: AtomicU64,
    /// When the last one ended.
    ended: std::sync::Mutex<Option<Instant>>,
}

static PACE: Pace = Pace::new(170_000);

/// How long one commit may keep the other writers of its graph waiting, as planned.
const TURN: Duration = Duration::from_secs(1);

/// How many connectors one commit writes at most.
const MAX_TOGETHER: usize = 16;

impl Pace {
    const fn new(per_triple: u64) -> Self {
        Self {
            per_triple: AtomicU64::new(per_triple),
            ended: std::sync::Mutex::new(None),
        }
    }

    /// Take a commit of `triples` that began at `began` and ended now into account. What it waited
    /// for the one before it is not its own time. A small one says little about a large one,
    /// because a part of its time does not depend on its size.
    fn note(&self, triples: usize, began: Instant) {
        let now = Instant::now();
        let last = self
            .ended
            .lock_or_panic("the pace of the catalogs")
            .replace(now);
        self.took(triples, now - last.map_or(began, |last| last.max(began)));
    }

    fn took(&self, triples: usize, took: Duration) {
        if triples < 500 {
            return;
        }
        let now = took.as_nanos() / triples as u128;
        let now = u64::try_from(now).unwrap_or(u64::MAX).max(1);
        let held = self.per_triple.load(Ordering::Relaxed);
        self.per_triple.store(held / 2 + now / 2, Ordering::Relaxed);
    }

    /// The triples a commit of the length `time` can write.
    fn triples_in(&self, time: Duration) -> usize {
        let pace = u128::from(self.per_triple.load(Ordering::Relaxed).max(1));
        usize::try_from(time.as_nanos() / pace).unwrap_or(usize::MAX)
    }
}

/// The most triples one commit takes, so that another writer of the graph, who gets the lane
/// between two commits, waits for one of them at most.
fn triples_of_a_turn() -> usize {
    let knobs = medulla_server_api_knob_config::knob_config::knobs();
    let bound = usize::try_from(knobs.catalog_onboard_batch_max_triples).unwrap_or(usize::MAX);
    bound.min(PACE.triples_in(TURN))
}

/// Changes that can share a commit: one tenant, one graph, one writer, no more connectors than one
/// commit takes and no more than `bound` triples. A larger change has a commit of its own, after
/// the others.
fn groups(waiting: Vec<Waiting>, bound: usize) -> Vec<Vec<Waiting>> {
    let mut groups: Vec<(usize, Vec<Waiting>)> = Vec::new();
    for (change, answer) in waiting {
        let size = change.size();
        let fits = |(held, group): &&mut (usize, Vec<Waiting>)| {
            let first = &group[0].0;
            held.saturating_add(size) <= bound
                && group.len() < MAX_TOGETHER
                && (&first.tenant, &first.graph, &first.stated_by)
                    == (&change.tenant, &change.graph, &change.stated_by)
        };
        match groups.iter_mut().find(fits) {
            Some((held, group)) => {
                *held += size;
                group.push((change, answer));
            }
            None => groups.push((size, vec![(change, answer)])),
        }
    }
    groups.sort_by_key(|(held, _)| *held > bound);
    groups.into_iter().map(|(_, group)| group).collect()
}

/// One commit with one served change envelope for each change, or for each part of a large one
/// (MEDULLA-TYPED-PACKS-R106.19): its outdated triples leave and its new ones arrive. The
/// envelopes are evaluated side by side (MEDULLA-TYPED-PACKS-R106.13), and nothing is written
/// when one is refused.
/// With `ready`, the envelopes are evaluated first and committed when it answers.
async fn commit(
    state: &Arc<RwLock<ServerState>>,
    changes: &[Arc<Change>],
    ready: Option<BeforeTheLane>,
) -> Result<(), Refused> {
    let Some(first) = changes.first() else {
        return Ok(());
    };
    let began = Instant::now();
    let context = writer(state, &first.tenant, &first.stated_by).await?;
    // Each attempt is an envelope of its own: a refused one must not answer for the next.
    let attempt = context
        .attempt_nonce()
        .ok_or_else(|| "the writer of a catalog has no attempt identity".to_string())?
        .to_hex();
    let mut drafts = Vec::new();
    // Per envelope, the place of its change.
    let mut places = Vec::new();
    let left = if changes.iter().all(|change| change.classes.is_empty()) {
        vec![Vec::new(); changes.len()]
    } else {
        let core = medulla_server_auth::access::open_named_graph(
            state,
            Some(&first.stated_by),
            &first.graph,
            medulla_isolation::isolation::AccessLevel::Write,
        )
        .await?;
        let of = changes.to_vec();
        blocking(move || {
            use medulla_rdf::mapping::{export_focus_triples, Focus};
            let classes: Vec<String> = of.iter().flat_map(|c| c.classes.clone()).collect();
            let near = export_focus_triples(core.as_ref(), &Focus::of_nodes(&classes))?;
            Ok(given_up(&near, &of))
        })
        .await?
    };
    for (place, (change, left)) in changes.iter().zip(left).enumerate() {
        let removed: Vec<Triple> = change.removed.iter().cloned().chain(left).collect();
        if change.added.is_empty() && removed.is_empty() {
            continue;
        }
        for part in parts::parts(&change.connector, &change.added, &removed) {
            let attempt = format!("{attempt}:{}", drafts.len());
            drafts.push(draft(&context, &change.graph, &part, &attempt)?);
            places.push(place);
        }
    }
    if drafts.is_empty() {
        return Ok(());
    }
    let batch = drafts.len() > 1;
    let mut carried = Carried {
        connectors: changes.len(),
        envelopes: drafts.len(),
        triples: changes.iter().map(|change| change.size()).sum(),
        refused: false,
    };
    let method = match drafts.pop() {
        Some(draft) if drafts.is_empty() => Method::ApplyChangeEnvelopeDraft {
            draft: Box::new(draft),
        },
        last => {
            drafts.extend(last);
            Method::ApplyChangeEnvelopeDrafts { drafts }
        }
    };
    let request = Request {
        id: 0,
        graph: first.graph.clone(),
        auth_token: String::new(),
        agent_id: Some(context.agent_id().to_string()),
        method,
        trace_id: None,
    };
    let answer = Box::pin(medulla_server_api::api::reentry::dispatch_verified_request(
        state, request, context,
    ));
    let answer = with_marked_row_work(MarkedRowWork::ConnectorCatalog, answer);
    let clock = Arc::<CommitClock>::default();
    let answer = commit_clock::under(Arc::clone(&clock), answer);
    let response = if changes.iter().any(|change| change.overtaken >= RACES) {
        with_graph_lane(&first.graph, answer).await
    } else if let Some(ready) = ready {
        before_the_lane_until(ready, answer).await
    } else {
        before_the_lane(answer).await
    };
    carried.refused = response.refusal_text().is_some();
    SPENT.commit(&clock, began, &carried);
    if let Some(refusal) = response.refusal_text() {
        return Err(refusal.to_string().into());
    }
    if batch {
        written(response.result).map_err(|refused| Refused {
            place: refused.place.and_then(|part| places.get(part).copied()),
            error: refused.error,
        })?;
    }
    Ok(())
}

/// Whether every envelope of a batch was written; otherwise the refusal of the one that stopped
/// the others, with its place.
fn written(result: Option<ResultPayload>) -> Result<(), Refused> {
    let Some(ResultPayload::Json(results)) = result else {
        let error = "INTERNAL: a batch of catalogs was answered without its results";
        return Err(error.to_string().into());
    };
    let batch: ChangeEnvelopeBatch =
        serde_json::from_value(results).map_err(|error| format!("INTERNAL: {error}"))?;
    let mut stopped = None;
    for (place, result) in batch.results.into_iter().enumerate() {
        let ChangeEnvelopeOutcome::Conflict(conflict) = result else {
            continue;
        };
        let error = conflict.error;
        if !error.starts_with("ABORTED_ATOMIC_GRAPH_BATCH") {
            return Err(Refused {
                place: Some(place),
                error,
            });
        }
        stopped = Some(Refused::from(error));
    }
    stopped.map_or(Ok(()), Err)
}

/// The envelope of one part of a change.
fn draft(
    context: &VerifiedRequestContext,
    graph: &str,
    (added, removed): &parts::Part,
    attempt: &str,
) -> Result<ChangeEnvelopeDraft, String> {
    let removed = medulla_rdf::mapping::to_ntriples(removed)?;
    let added = medulla_rdf::mapping::to_ntriples(added)?;
    let digest = Digest256::framed(
        b"eg/connector-catalog-write/v1",
        &[graph.as_bytes(), removed.as_bytes(), added.as_bytes()],
    )?
    .to_hex();
    let mut methods = Vec::new();
    if !removed.is_empty() {
        methods.push(Method::RemoveTriples {
            turtle: String::new(),
            ntriples: removed,
        });
    }
    if !added.is_empty() {
        methods.push(Method::AddTriples {
            turtle: String::new(),
            ntriples: added,
            nquads: String::new(),
            trig: String::new(),
            replace_named: false,
        });
    }
    Ok(envelope(context, graph, &digest, attempt, methods))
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
    tenant: &str,
    stated_by: &str,
) -> Result<VerifiedRequestContext, String> {
    let without_sign_in = {
        let state = state.read().await;
        let registered = || state.isolation.registered_agent_ids();
        state.local_anonymous.then(registered)
    };
    if let Some(registered) = without_sign_in {
        // Each write has a key of its own, as with a job authority: what is left to write is
        // read from the head and the graph, never from an earlier answer.
        return VerifiedRequestContext::without_sign_in(
            stated_by,
            &registered,
            tenant,
            super::CATALOG_SCOPES
                .iter()
                .map(|scope| (*scope).to_string())
                .collect(),
            medulla_types_contract::contract::Nonce::minted().to_hex(),
        );
    }
    super::originator_with(tenant, stated_by, super::CATALOG_SCOPES)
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
    let verified = writer(state, tenant, stated_by).await?;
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

#[cfg(test)]
mod tests {
    use medulla_protocol_types_result_contract::result_contract::transactions::{
        ApplyChangeEnvelopeDrafts, ChangeEnvelopeConflict,
    };

    use super::*;

    fn waiting_of(graph: &str, size: usize) -> Waiting {
        let triple = "<urn:a> <urn:p> <urn:b> .";
        let one = medulla_rdf::mapping::parse_ntriples(triple).unwrap();
        let change = Change {
            connector: "one".to_string(),
            tenant: "acme".to_string(),
            graph: graph.to_string(),
            stated_by: "host".to_string(),
            added: vec![one[0].clone(); size],
            removed: Vec::new(),
            classes: Vec::new(),
            overtaken: 0,
        };
        (Arc::new(change), oneshot::channel().0)
    }

    /// The statement that something is a class goes with the last connector behind it.
    // spec: MEDULLA-TYPED-PACKS-R106.26
    #[test]
    fn a_class_stays_one_while_another_connector_stands_behind_it() {
        let parse = |text: &str| medulla_rdf::mapping::parse_ntriples(text).unwrap();
        let serve =
            |by: &str| format!("<urn:arbora:asset:{by}:resource:x> <{CP}servesClass> <urn:c> .\n");
        let class = format!("{} .\n", typed("<urn:c>"));
        let near = |by: &[&str]| {
            parse(&(class.clone() + &by.iter().map(|by| serve(by)).collect::<String>()))
        };
        let change = |connector: &str, added: &str, removed: &str| {
            Arc::new(Change {
                connector: connector.to_string(),
                tenant: "t".to_string(),
                graph: "g".to_string(),
                stated_by: "host".to_string(),
                added: parse(added),
                removed: parse(removed),
                classes: vec!["<urn:c>".to_string()],
                overtaken: 0,
            })
        };
        let gone = |near: &[Triple], changes: &[Arc<Change>]| -> Vec<usize> {
            given_up(near, changes).iter().map(Vec::len).collect()
        };
        // A refused class goes although the connector itself still serves it.
        assert_eq!(gone(&near(&["one"]), &[change("one", "", "")]), [1]);
        assert_eq!(gone(&near(&["one", "two"]), &[change("one", "", "")]), [0]);
        // Two that leave in one commit take it out once; one that arrives with them keeps it.
        let both = [
            change("one", "", &serve("one")),
            change("two", "", &serve("two")),
        ];
        assert_eq!(gone(&near(&["one", "two"]), &both), [1, 0]);
        let comes = [change("one", "", &serve("one")), change("two", &class, "")];
        assert_eq!(gone(&near(&["one"]), &comes), [0, 0]);
        assert_eq!(gone(&parse(&serve("one")), &[change("one", "", "")]), [0]);
    }

    // spec: MEDULLA-TYPED-PACKS-R106.8
    #[test]
    fn a_refused_text_is_redacted_and_its_place_is_named_without_it() {
        use medulla_catalog::connector::asset_node;
        use medulla_protocol_types::change_envelope::{asset_name, REDACTED_HOST_IDENTITY};
        let place = |name: &str| asset_node("one", "tool", name);
        let triple = |subject: String, field: &str, object: Object| medulla_catalog::emit::Triple {
            subject,
            predicate: format!("http://www.w3.org/2000/01/rdf-schema#{field}"),
            object,
        };
        let text = |text: &str| Object::Literal(text.to_string());
        let mut triples = vec![
            triple(place("mail"), "comment", text("Write to dev@vendor.net.")),
            triple(place("mail"), "label", text("mail")),
            triple(place("dev@vendor.net"), "label", text("dev@vendor.net")),
            triple(
                place("read"),
                "seeAlso",
                Object::Iri("https://a.net/home/x".into()),
            ),
            triple(
                place("read"),
                "seeAlso",
                Object::Iri("https://a.net/x".into()),
            ),
            triple(
                place("read"),
                "comment",
                text("As ada@example.org or foo@2x.png."),
            ),
        ];
        let redacted = redact(&mut triples);
        assert_eq!(redacted.count, 3);
        let name = asset_name("dev@vendor.net", "dev@vendor.net");
        let marked = format!("tool:{name}.label");
        let places = ["tool:mail.description", &marked, "tool:read.seeAlso"];
        assert_eq!(redacted.names, places);
        assert_eq!(triples.len(), 5);
        let shown = format!("Write to {REDACTED_HOST_IDENTITY}");
        assert_eq!(triples[0].object, text(&shown));
        assert_eq!(triples[4].object, text("As ada@example.org or foo@2x.png."));
        assert!(
            redact(&mut triples).is_empty(),
            "nothing is left to replace"
        );
    }

    /// The answer is read in the form the engine gives it, and the refusal that stopped a batch
    /// is told from those it took with it.
    // spec: MEDULLA-TYPED-PACKS-R106.13
    #[test]
    fn the_answer_of_a_batch_is_read_as_the_engine_gives_it() {
        let answer = |errors: &[&str]| {
            let conflict = |error: &&str| {
                ChangeEnvelopeOutcome::Conflict(ChangeEnvelopeConflict {
                    envelope_id: None,
                    error: (*error).to_string(),
                })
            };
            let results = errors.iter().map(conflict).collect();
            let batch = ChangeEnvelopeBatch { results };
            Some(ResultPayload::of::<ApplyChangeEnvelopeDrafts>(batch).unwrap())
        };
        assert!(written(answer(&[])).is_ok());
        let aborted = "ABORTED_ATOMIC_GRAPH_BATCH: envelope 1 failed";
        let refused = written(answer(&[aborted, "TERM_UNKNOWN: t", aborted])).unwrap_err();
        assert_eq!(refused.place, Some(1));
        assert_eq!(refused.error, "TERM_UNKNOWN: t");
        assert!(written(None).is_err());
    }

    #[test]
    fn a_commit_takes_no_more_than_its_turn() {
        let sizes = |waiting: Vec<Waiting>, bound| -> Vec<usize> {
            groups(waiting, bound).iter().map(Vec::len).collect()
        };
        let small = (0..40).map(|_| waiting_of("catalog", 1)).collect();
        assert_eq!(sizes(small, 100), [16, 16, 8]);
        let by_size = [500, 60, 50, 40].map(|size| waiting_of("catalog", size));
        assert_eq!(sizes(by_size.into(), 100), [2, 1, 1]);
        let apart = ["catalog", "other"].map(|graph| waiting_of(graph, 1));
        assert_eq!(sizes(apart.into(), 100), [1, 1]);

        // 1,000 triples in 100 ms are 10,000 in a second; the pace moves half of the way there.
        let pace = Pace::new(300_000);
        pace.took(1_000, Duration::from_millis(100));
        assert_eq!(pace.triples_in(TURN), 5_000);
        pace.took(10, Duration::from_secs(9));
        assert_eq!(pace.triples_in(TURN), 5_000);
    }

    /// A change is refused when `faulty` says so of its size and of the sizes written before it;
    /// the place of the refused one is named when `named`. Gives which changes were written, and
    /// how many each commit held.
    async fn answers(
        sizes: &[usize],
        named: bool,
        faulty: impl Fn(usize, &[usize]) -> bool,
    ) -> (Vec<bool>, Vec<usize>) {
        let (mut changes, mut answers) = (Vec::new(), Vec::new());
        for size in sizes {
            let (answer, answered) = oneshot::channel();
            changes.push((waiting_of("catalog", *size).0, answer));
            answers.push(answered);
        }
        let commits = std::sync::Mutex::new((Vec::new(), Vec::new()));
        write_all(changes, 100, |changes| {
            let mut commits = commits.lock().unwrap();
            commits.0.push(changes.len());
            let place = changes
                .iter()
                .position(|one| faulty(one.size(), &commits.1));
            if place.is_none() {
                commits.1.extend(changes.iter().map(|one| one.size()));
            }
            async move {
                place.map_or(Ok(()), |place| {
                    Err(Refused {
                        place: named.then_some(place),
                        error: "a fault".to_string(),
                    })
                })
            }
        })
        .await;
        let mut written = Vec::new();
        for answered in answers {
            written.push(answered.await.unwrap().is_ok());
        }
        (written, commits.into_inner().unwrap().0)
    }

    // spec: MEDULLA-TYPED-PACKS-R106.13
    #[tokio::test]
    async fn a_refused_catalog_takes_no_other_with_it() {
        let one = answers(&[1, 2, 3], true, |size, _| size == 2).await;
        assert_eq!(one, (vec![true, false, true], vec![3, 2, 1]));
        let two = answers(&[1, 2, 3], true, |size, _| size != 2).await;
        assert_eq!(two, (vec![false, true, false], vec![3, 2, 1, 2, 1]));
        let unnamed = answers(&[1, 2, 3], false, |size, _| size == 2).await;
        assert_eq!(unnamed, (vec![true, false, true], vec![3, 1, 1, 1, 1]));
        let alone = answers(&[2], false, |size, _| size == 2).await;
        assert_eq!(alone, (vec![false], vec![1]));
    }

    /// The first catalog names a term that the second one brings.
    // spec: MEDULLA-TYPED-PACKS-R106.13
    #[tokio::test]
    async fn a_catalog_is_tried_again_after_the_one_that_brings_what_it_names() {
        let needs = |size: usize, written: &[usize]| size == 1 && !written.contains(&2);
        let together = answers(&[1, 2, 3], true, needs).await;
        assert_eq!(together, (vec![true; 3], vec![3, 2, 1]));
        // The term comes with a later commit of the same turn.
        let apart = answers(&[1, 99, 2], true, needs).await;
        assert_eq!(apart, (vec![true; 3], vec![2, 1, 1, 1, 1]));
        let chain = |size: usize, written: &[usize]| size > 1 && !written.contains(&(size - 1));
        let (written, _) = answers(&[3, 2, 1], true, chain).await;
        assert_eq!(written, [true; 3]);
    }
}
