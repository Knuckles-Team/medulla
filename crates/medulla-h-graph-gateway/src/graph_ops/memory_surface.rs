//! The served memory surface (MEDULLA-DECISION-ENGINE-R651.3).
//!
//! `MemoryRemember` is gateway-routed (`Route::MemorySurface`): the record is
//! admitted against the stored node, then commits as the one `AddNode` upsert
//! through the staged gateway, so it is durable and replicated like every other
//! graph write. `MemoryRecall` and `MemoryExport` are reads over the caller's
//! projected graph view. Every record is stored and read under the verified
//! request tenant; another tenant's record reads as absent.
//!
//! A record is one node of its tier's node type (`WorkingMemory`,
//! `EpisodicMemory`, `ProceduralMemory`, `SemanticMemory`). Its properties are
//! `MemoryRecord::to_props` plus the tenant scope, so the `Reinforce` and
//! `DecayMemories` routes keep maintaining the same `importance`,
//! `access_count`, `last_access_ms`, `last_decay_ms` and `forgotten`
//! properties. Its links and its embedding are operations of the same batch as the
//! node, so all of them land in one commit (MEDULLA-DECISION-ENGINE-R651.13). Recall finds
//! candidates by cosine on that index, restricted to the tenant's memory
//! nodes, and blends the cosine with keyword overlap over the text, the topics
//! and the derivation text of each attachment. The consolidation plan takes
//! each record's neighbours from the same index. Ranking, budget and plan are
//! deterministic.

use std::collections::{BTreeMap, BTreeSet};

use super::*;
use medulla_agent_types::agent_library::iri::agent_node_id;
use medulla_decision_memory::memory::episodes::{
    episodes_visible_at, first_session_overlap, valid_episode, RecordStamp,
};
use medulla_decision_stats_records::decision::memory as kernel;
use medulla_graph_core::rls::{KeptFor, KEPT_FOR_KEY};
use medulla_graph_core::rls::{
    AUTHOR_AGENT_KEY, AUTHOR_KIND_KEY, AUTHOR_RUN_KEY, AUTHOR_STATED_KEY, MARKINGS_KEY,
};
use medulla_h_graph_ops::graph_ops::ops_context::GraphOpsContext;
use medulla_kernel::kernel::dispatch_support::authoritative_now_ms;
use medulla_modality::media_memory::match_derivation;
use medulla_protocol_types_result_contract::result_contract::graph::{
    MemoryExport as MemoryExportResultKind, MemoryRecall as MemoryRecallResultKind,
    MemoryRemember as MemoryRememberResultKind,
};
use medulla_server_api_knob_config::caller_rows::person_answers_for;
use medulla_server_api_knob_config::carrier::{CarrierAuthority, GraphReadAuthority};
use medulla_types_contract::contract::ResourceId;
use medulla_work_types::memory::{
    Episode, EpisodeScope, EpisodeSpec, MemoryAuthor, MemoryAuthorKind, MemoryDriftReport,
    MemoryExportManifest, MemoryExportRequest, MemoryExportResult, MemoryHit, MemoryLink,
    MemoryRecallRequest, MemoryRecallResult, MemoryRecord, MemoryRelation, MemoryRememberRequest,
    MemoryRememberResult, MemoryTier, EPISODE_BOUNDARY_MISSING, EPISODE_IMMUTABLE,
    EPISODE_ORDER_UNKNOWN, EPISODE_OVERLAP, MAX_MEMORY_LINKS, MEMORY_ENTRY_TOO_LARGE,
    MEMORY_LINK_NOT_ALLOWED, MEMORY_LINK_TARGET_UNKNOWN, MEMORY_RECORD_SCHEMA_VERSION,
    MEMORY_SUPPORT_BELOW_THRESHOLD, MEMORY_TENANT_QUOTA_EXCEEDED, NOTE_RELEVANCE_OUT_OF_RANGE,
    NOTE_UNAUTHORIZED,
};
use medulla_work_types::memory::{MemoryKind, NoteView, SessionNoteBody};
use sha2::{Digest, Sha256};
use {
    medulla_decision_policy_types::decision::knob_families::memory::ENTRY_MAX_BYTES,
    medulla_decision_policy_types::decision::knob_families::memory::PROMOTE_MIN_SUPPORT,
    medulla_decision_policy_types::decision::knob_families::memory::SEARCH_STATE_MAX_BYTES,
    medulla_decision_policy_types::decision::knob_families::memory::TENANT_MAX_BYTES,
};
use {
    medulla_decision_statistical_types::decision::knobs::KnobSpec,
    medulla_decision_statistical_types::decision::knobs::KnobValue,
};
use {
    medulla_decision_stats_records::decision::session_note::annotate_notes_with,
    medulla_decision_stats_records::decision::session_note::NoteKnobs,
    medulla_decision_stats_records::decision::session_note::StoredNote,
};

const TENANT_KEY: &str = "tenant_scope";

/// Who remembers. What it stores is its own and private (MEDULLA-DECISION-ENGINE-R651.3).
pub struct Rememberer<'a> {
    /// The verified tenant scope.
    pub tenant: &'a str,
    /// The agent that owns the stored rows; `None` for the engine, whose rows name no owner.
    pub owner: Option<&'a str>,
    /// Whether it may read the stored row of this id; an absent row hides nothing.
    pub reads: &'a (dyn Fn(&str) -> bool + Sync),
    /// Who writes, from the verified request; `None` for the engine itself
    /// (MEDULLA-DECISION-ENGINE-R651.14).
    pub author: Option<Author>,
    /// Whether it holds this marking.
    pub holds: &'a (dyn Fn(&str) -> bool + Sync),
}

/// The verified author of a memory and the node its agent may have in the graph.
#[derive(Debug, Clone)]
pub struct Author {
    pub author: MemoryAuthor,
    /// The id the node of the agent has, when the graph holds one.
    pub agent_node: Option<String>,
}

impl Author {
    /// The author the request of `carrier` was verified for. A run whose delegation names no
    /// agent writes no memory.
    pub fn of(carrier: &CarrierAuthority) -> Result<Self, String> {
        let (kind, agent, run_id) = match carrier.acting_run() {
            Some(run) => {
                let agent = run.agent.clone().ok_or_else(|| {
                    refuse(
                        "ACCESS_DENIED",
                        "the delegation of the run names no agent, so the run writes no memory",
                    )
                })?;
                (
                    MemoryAuthorKind::Agent,
                    Some(agent),
                    Some(run.run_id.clone()),
                )
            }
            None if carrier.is_loop_principal() => (
                MemoryAuthorKind::Agent,
                Some(carrier.agent_id().to_string()),
                None,
            ),
            None => (MemoryAuthorKind::Person, None, None),
        };
        let stated = carrier.acting_run().is_some_and(|run| run.stated);
        let tenant = carrier.log_owner().0;
        Ok(Self {
            agent_node: agent.as_ref().map(|agent| agent_node_id(tenant, agent)),
            author: MemoryAuthor {
                kind,
                agent,
                run_id,
                stated,
            },
        })
    }

    /// Whether a run of an agent writes.
    fn in_a_run(&self) -> bool {
        self.author.run_id.is_some()
    }
}

impl<'a> Rememberer<'a> {
    /// The engine itself, which reads every row of `tenant`.
    pub fn engine(tenant: &'a str) -> Self {
        Self {
            tenant,
            owner: None,
            reads: &|_| true,
            author: None,
            holds: &|_| true,
        }
    }

    /// Name the owner on a new row and keep the row private.
    fn stamp(&self, props: &mut serde_json::Map<String, serde_json::Value>) {
        if let Some(owner) = self.owner {
            props.insert("_owner_id".into(), owner.into());
            props.insert("_visibility".into(), "private".into());
        }
    }
}

/// The digest of the links and the markings a memory was written with.
const LINKS_DIGEST_KEY: &str = "_links_digest";

/// The author and the links of `request` as keys of the row beside its record.
fn stamp_origin(
    who: &Rememberer<'_>,
    request: &MemoryRememberRequest,
    props: &mut serde_json::Map<String, serde_json::Value>,
) {
    if let Some(Author { author, .. }) = &who.author {
        props.insert(AUTHOR_KIND_KEY.into(), author.kind.stored().into());
        if let Some(agent) = &author.agent {
            props.insert(AUTHOR_AGENT_KEY.into(), agent.as_str().into());
        }
        if let Some(run) = &author.run_id {
            props.insert(AUTHOR_RUN_KEY.into(), run.as_str().into());
        }
        if author.stated {
            props.insert(AUTHOR_STATED_KEY.into(), true.into());
        }
    }
    if let Some(digest) = links_digest(request) {
        props.insert(LINKS_DIGEST_KEY.into(), digest.into());
    }
    let markings: BTreeSet<&String> = request.markings.iter().collect();
    if !markings.is_empty() {
        props.insert(MARKINGS_KEY.into(), serde_json::json!(markings));
    }
}

/// One digest over the links and markings of `request`, whatever their order; `None` without any.
fn links_digest(request: &MemoryRememberRequest) -> Option<String> {
    if request.links.is_empty() && request.markings.is_empty() && request.for_agent.is_none() {
        return None;
    }
    let links: BTreeSet<_> = request
        .links
        .iter()
        .map(|link| (link.relation.relationship(), link.target.as_str()))
        .collect();
    let markings: BTreeSet<&String> = request.markings.iter().collect();
    Some(hex_digest(
        "medulla/memory-links/v1",
        serde_json::json!([links, markings, request.for_agent])
            .to_string()
            .as_bytes(),
    ))
}

/// The author a stored row names.
fn stored_author(props: &serde_json::Map<String, serde_json::Value>) -> Option<MemoryAuthor> {
    let text = |key: &str| props.get(key).and_then(serde_json::Value::as_str);
    Some(MemoryAuthor {
        kind: MemoryAuthorKind::from_stored(text(AUTHOR_KIND_KEY)?)?,
        agent: text(AUTHOR_AGENT_KEY).map(str::to_owned),
        run_id: text(AUTHOR_RUN_KEY).map(str::to_owned),
        stated: props.get(AUTHOR_STATED_KEY) == Some(&serde_json::Value::Bool(true)),
    })
}

/// The operations of the links of the new record `id` (MEDULLA-DECISION-ENGINE-R651.13). What the
/// request itself says is judged before any row is read; an absent target and one the writer can
/// not read answer alike.
fn link_operations(
    core: &GraphCore,
    who: &Rememberer<'_>,
    id: &str,
    (request, kept): (&MemoryRememberRequest, Option<&KeptFor>),
) -> Result<Vec<serde_json::Value>, String> {
    if request.links.len() > MAX_MEMORY_LINKS {
        return Err(invalid(format!(
            "a memory has at most {MAX_MEMORY_LINKS} links"
        )));
    }
    let by_agent = who
        .author
        .as_ref()
        .is_some_and(|by| by.author.kind == MemoryAuthorKind::Agent);
    let links: BTreeSet<&MemoryLink> = request.links.iter().collect();
    let mut once = BTreeSet::new();
    for link in &links {
        if link.target == id {
            return Err(invalid("a memory is not linked to itself"));
        }
        if link.relation.stands_once() && !once.insert(link.relation) {
            return Err(invalid(format!(
                "a memory has at most one '{}'",
                link.relation.relationship()
            )));
        }
        if link.relation == MemoryRelation::AskedBy && !by_agent {
            return Err(invalid("only the memory of an agent says who asked for it"));
        }
    }
    let mut operations = Vec::new();
    for link in links {
        if !core.has_node(&link.target) || !(who.reads)(&link.target) {
            return Err(refuse(
                MEMORY_LINK_TARGET_UNKNOWN.as_str(),
                format!("the link target {} does not exist", link.target),
            ));
        }
        if link.relation.between_memories() {
            admit_memory_target(core, who, link)?;
        }
        if link.relation == MemoryRelation::Replaces {
            operations.push(serde_json::json!({
                "op": "upsert_node", "id": link.target, "properties": {"forgotten": true},
            }));
            if let Some(kept) = kept {
                operations.extend(narrowed(core, who, &link.target, kept)?);
            }
        }
        operations.push(edge_operation(
            id,
            &link.target,
            link.relation.relationship(),
        ));
    }
    // The node of the agent stands in the graph only when the Agent Library projects it there.
    if let Some(node) = who
        .author
        .as_ref()
        .and_then(|by| by.agent_node.as_ref())
        .filter(|node| core.has_node(node) && (who.reads)(node))
    {
        operations.push(edge_operation(id, node, MEMORY_AUTHOR));
    }
    Ok(operations)
}

/// The edges from a row to the memories it is made of.
const MADE_OF: [&str; 4] = ["memoryDerivedFrom", CONTAINS, "SUMMARIZES", "CONSOLIDATES"];

/// The operations that keep the memory `replaced`, and every row of the owner that is made of it,
/// as narrowly as the memory that takes its place (MEDULLA-DECISION-ENGINE-R651.15). They land
/// with the new memory, so no agent reads in a summary what is not kept for it any more.
fn narrowed(
    core: &GraphCore,
    who: &Rememberer<'_>,
    replaced: &str,
    kept: &KeptFor,
) -> Result<Vec<serde_json::Value>, String> {
    let made_of = |maker: &str, source: &str| {
        core.get_edge_properties(maker, source).iter().any(|edge| {
            medulla_types::msgpack::decode_property_object(edge).is_ok_and(|edge| {
                let relation = edge.get("relationship").and_then(serde_json::Value::as_str);
                relation.is_some_and(|relation| MADE_OF.contains(&relation))
            })
        })
    };
    let (mut found, mut asked) = (BTreeSet::new(), vec![replaced.to_owned()]);
    let mut operations = Vec::new();
    while let Some(id) = asked.pop() {
        let Some(row) = core
            .get_node_properties(&id)
            .and_then(|blob| medulla_types::msgpack::decode_property_object(&blob).ok())
            .filter(|row| row.get("_owner_id").and_then(serde_json::Value::as_str) == who.owner)
        else {
            continue;
        };
        if !found.insert(id.clone()) {
            continue;
        }
        if found.len() > PLAN_RECORD_CAP {
            return Err(refuse(
                MEMORY_LINK_NOT_ALLOWED.as_str(),
                format!("more than {PLAN_RECORD_CAP} rows are made of the memory {replaced}"),
            ));
        }
        let held = KeptFor::of(&row);
        let narrow = KeptFor::of_all([held.clone(), Some(kept.clone())]);
        if narrow != held {
            operations.push(serde_json::json!({
                "op": "upsert_node", "id": id,
                "properties": {KEPT_FOR_KEY: narrow.as_ref().map(KeptFor::stored)},
            }));
        }
        let makers = core.get_predecessors(&id).unwrap_or_default();
        asked.extend(makers.into_iter().filter(|maker| made_of(maker, &id)));
    }
    Ok(operations)
}

/// The edge from a memory to the node of the agent that wrote it.
const MEMORY_AUTHOR: &str = "memoryAuthor";

fn edge_operation(source: &str, target: &str, relationship: &str) -> serde_json::Value {
    serde_json::json!({
        "op": "add_edge", "source": source, "target": target,
        "properties": {"relationship": relationship},
    })
}

/// Admit a link that speaks of another memory: one of the same owner, which a replacement must be
/// allowed to end.
fn admit_memory_target(
    core: &GraphCore,
    who: &Rememberer<'_>,
    link: &MemoryLink,
) -> Result<(), String> {
    let refused = |detail: &str| {
        Err(refuse(
            MEMORY_LINK_NOT_ALLOWED.as_str(),
            format!("the link target {} {detail}", link.target),
        ))
    };
    let row = core
        .get_node_properties(&link.target)
        .and_then(|blob| medulla_types::msgpack::decode_property_object(&blob).ok())
        .unwrap_or_default();
    let owner = row.get("_owner_id").and_then(serde_json::Value::as_str);
    let Some(target) = decode_row(row.clone(), who.tenant).filter(|_| owner == who.owner) else {
        return refused("is no memory of the same owner");
    };
    if link.relation != MemoryRelation::Replaces {
        return Ok(());
    }
    if target.record.legal_hold {
        return refused("is under a legal hold and is not replaced");
    }
    if who.author.as_ref().is_some_and(Author::in_a_run) && person_answers_for(core, &link.target) {
        return refused("is written or supported by the person, so a run does not replace it");
    }
    Ok(())
}

/// Leave out what the engine keeps on a row beside its record: who may read it and when it was
/// written. No field of a record starts with an underscore.
fn remove_row_keys(props: &mut serde_json::Map<String, serde_json::Value>) {
    props.retain(|key, _| {
        !key.starts_with('_') && key != medulla_protocol_types::mutation_batch::NODE_TX_FROM
    });
}
const DERIVATION_TEXT_KEY: &str = "derivationText";

/// The tiers in export and scan order.
const TIERS: [MemoryTier; 4] = [
    MemoryTier::Working,
    MemoryTier::Episodic,
    MemoryTier::Procedural,
    MemoryTier::Semantic,
];
/// The tiers `MemoryExport` returns.
const EXPORT_TIERS: [MemoryTier; 2] = [MemoryTier::Procedural, MemoryTier::Semantic];
/// Most records one consolidation plan covers.
const PLAN_RECORD_CAP: usize = 2_048;
/// Most neighbours kept per record for the plan.
const NEIGHBOURS_PER_RECORD: usize = 8;
/// Most candidates one embedding search returns from the vector index.
const SEARCH_FANOUT: usize = 256;
/// Blend weights when both an embedding and keywords are given.
const SEMANTIC_WEIGHT: f64 = 0.7;
const KEYWORD_WEIGHT: f64 = 0.3;
const Q16_ONE: f64 = 65_536.0;

fn refuse(code: &str, detail: impl std::fmt::Display) -> String {
    format!("{code}: {detail}")
}

fn knob_decimal(spec: &KnobSpec) -> f64 {
    match spec.default {
        KnobValue::DecimalMicros(micros) => micros as f64 / 1_000_000.0,
        KnobValue::Integer(value) => value as f64,
        KnobValue::DurationMs(value) => value as f64,
    }
}

fn knob_integer(spec: &KnobSpec) -> i64 {
    match (spec.default, spec.min, spec.max) {
        (KnobValue::Integer(value), _, _) => value,
        _ => 0,
    }
}

fn knob_bounds(spec: &KnobSpec) -> (i64, i64) {
    match (spec.min, spec.max) {
        (KnobValue::Integer(min), KnobValue::Integer(max)) => (min, max),
        _ => (0, 0),
    }
}

/// The refusal of a promotion group below `knob memory.promote_min_support`
/// (MEDULLA-DECISION-ENGINE-R651.7). A `Consolidate` request whose semantic
/// properties name a `pattern_key` is a promotion group, and its support is the
/// number of distinct episode ids it sends. A consolidation without a
/// `pattern_key` is a plain consolidation and is never counted.
pub fn promotion_support_refusal(
    episodic_ids: &[String],
    semantic_props: &serde_json::Map<String, serde_json::Value>,
) -> Option<String> {
    let names_pattern = semantic_props
        .get("pattern_key")
        .and_then(serde_json::Value::as_str)
        .is_some_and(|key| !key.is_empty());
    if !names_pattern {
        return None;
    }
    let support = episodic_ids.iter().collect::<BTreeSet<_>>().len();
    let required = usize::try_from(knob_integer(&PROMOTE_MIN_SUPPORT)).unwrap_or(usize::MAX);
    (support < required).then(|| {
        refuse(
            MEMORY_SUPPORT_BELOW_THRESHOLD.as_str(),
            format!(
                "a promotion group needs at least {required} episodes (knob memory.promote_min_support), got {support}"
            ),
        )
    })
}

/// The `Consolidate` write whose new memory is private unless it says who reads it: it is made of
/// private memories.
pub fn private_consolidation(method: &Method) -> Method {
    let mut method = method.clone();
    if let Method::Consolidate {
        semantic_props_msgpack,
        ..
    } = &mut method
    {
        let mut props = medulla_h_graph_ops::graph_ops::gateway_graph::decode_json_object(
            semantic_props_msgpack,
        );
        let says = |key: &&str| props.contains_key(*key);
        if !["_visibility", "_shared_scope", "_grants"].iter().any(says) {
            props.insert("_visibility".into(), "private".into());
            if let Ok(blob) = rmp_serde::to_vec_named(&props) {
                *semantic_props_msgpack = blob;
            }
        }
    }
    method
}

/// The node id of one record of one tenant.
pub fn node_id(tenant: &str, memory_id: &str) -> String {
    format!("memory:{tenant}:{memory_id}")
}

/// One stored record.
struct Stored {
    record: MemoryRecord,
    author: Option<MemoryAuthor>,
    links_digest: Option<String>,
    /// The agent the record is kept for, when it is kept for one.
    kept: Option<KeptFor>,
}

/// The session of the stored record `memory_id` of `tenant`, when the record is stored and names
/// one (MEDULLA-DECISION-ENGINE-R651.11).
pub fn session_of(core: &GraphCore, tenant: &str, memory_id: &str) -> Option<String> {
    let blob = core.get_node_properties(&node_id(tenant, memory_id))?;
    let record = decode(&blob, tenant)?.record;
    record
        .session_id
        .map(|session| session.as_str().to_string())
}

/// One stored turn of a session: who spoke it and when (MEDULLA-DECISION-ENGINE-R651.11).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct SessionTurn {
    /// When the turn was spoken.
    pub timestamp_ms: u64,
    /// The memory record that holds the turn.
    pub memory_id: String,
    /// Who spoke it.
    pub speaker: medulla_work_types::participant::ParticipantId,
    /// What was said.
    pub text: String,
}

/// The turns `tenant` holds for `session_id` that name a speaker, oldest first. A record kept for
/// one agent is no turn here, since what is derived from the turns is for everybody in the
/// session. A record of
/// another tenant never counts, even when it names the same session id.
pub fn session_turns(core: &GraphCore, tenant: &str, session_id: &str) -> Vec<SessionTurn> {
    let mut turns: Vec<SessionTurn> = each_memory(core, tenant, &TIERS)
        .filter(|stored| stored.kept.is_none())
        .map(|stored| stored.record)
        .filter(|record| !record.forgotten)
        .filter(|record| {
            record
                .session_id
                .as_ref()
                .is_some_and(|session| session.as_str() == session_id)
        })
        .filter_map(|record| {
            Some(SessionTurn {
                timestamp_ms: u64::try_from(record.timestamp_ms).unwrap_or(0),
                memory_id: record.memory_id.as_str().to_string(),
                speaker: record.speaker?,
                text: record.text,
            })
        })
        .collect();
    turns.sort();
    turns
}

/// The id prefix of every memory node of `tenant`.
fn tenant_prefix(tenant: &str) -> String {
    format!("memory:{tenant}:")
}

/// The node type of a tenant's memory usage counter (MEDULLA-DECISION-ENGINE-R154.1).
const USAGE_NODE_TYPE: &str = "MemoryTenantUsage";

/// The id of the durable counter node of `tenant`: the stored bytes of its memory nodes.
fn usage_node_id(tenant: &str) -> String {
    format!("memory-quota:{tenant}")
}

/// The tenant's counter, when its node is stored.
pub fn read_usage(core: &GraphCore, tenant: &str) -> Option<u64> {
    let blob = core.get_node_properties(&usage_node_id(tenant))?;
    let props = medulla_types::msgpack::decode_property_object(&blob).ok()?;
    if props.get(TENANT_KEY)?.as_str()? != tenant {
        return None;
    }
    props.get("bytes")?.as_u64()
}

/// The stored bytes of every memory node of `tenant`, measured by scanning the four tiers.
fn scan_usage(core: &GraphCore, tenant: &str) -> u64 {
    TIERS
        .iter()
        .flat_map(|tier| core.each_node_by_label(tier.node_type()))
        .filter(|(_, blob)| decode(blob, tenant).is_some())
        .map(|(_, blob)| blob.len() as u64)
        .sum()
}

/// The counter node properties holding `bytes`. They name the tenant as the stamp of a stored
/// node does, so the row in memory is the stored one.
fn usage_props(tenant: &str, bytes: u64) -> serde_json::Value {
    use medulla_types::tenant_identity::NODE_TENANT_PROPERTY;
    serde_json::json!({
        "type": USAGE_NODE_TYPE, TENANT_KEY: tenant, NODE_TENANT_PROPERTY: tenant, "bytes": bytes
    })
}

/// Decode one node of `tenant`; anything else reads as absent. The record's own
/// tenant is the caller's spelling of it, so it compares as one identity with
/// the verified scope (MEDULLA-FEDERATED-QUERY-R078.3): the raw and the opaque
/// `carrier-tenant:` form of one tenant name one tenant.
fn decode(blob: &[u8], tenant: &str) -> Option<Stored> {
    decode_row(
        medulla_types::msgpack::decode_property_object(blob).ok()?,
        tenant,
    )
}

fn decode_row(
    mut props: serde_json::Map<String, serde_json::Value>,
    tenant: &str,
) -> Option<Stored> {
    if props.remove(TENANT_KEY)?.as_str()? != tenant {
        return None;
    }
    let author = stored_author(&props);
    let kept = KeptFor::of(&props);
    let links_digest = props
        .get(LINKS_DIGEST_KEY)
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned);
    remove_row_keys(&mut props);
    let record = MemoryRecord::from_props(&props).ok()?;
    medulla_types::tenant_identity::same_tenant(record.tenant.as_str(), tenant).then_some(Stored {
        record,
        author,
        links_digest,
        kept,
    })
}

fn read_stored(core: &GraphCore, tenant: &str, memory_id: &str) -> Option<Stored> {
    let id = node_id(tenant, memory_id);
    medulla_graph_core::unreadable::own_row(
        &id,
        &core.get_node_properties(&id)?,
        (TENANT_KEY, tenant),
        |blob| decode(blob, tenant),
    )
}

/// The node type of a sealed episode (MEDULLA-DECISION-ENGINE-R155.1).
const EPISODE_TYPE: &str = "Episode";
/// The edge from an episode node to each record it holds.
const CONTAINS: &str = "CONTAINS";

/// The id of the episode a run of turns opens with `first`: `episode:` and the first record's id.
pub fn episode_id_for(first: &MemoryRecord) -> Result<ResourceId, String> {
    ResourceId::new(format!("episode:{}", first.memory_id.as_str())).map_err(invalid)
}

/// The node id of one episode of one tenant.
fn episode_node_id(tenant: &str, episode_id: &str) -> String {
    format!("episode:{tenant}:{episode_id}")
}

/// One stored episode of `tenant`; anything else reads as absent. The sealed body is
/// re-validated on read, so a node whose digest no longer matches its body is dropped.
fn decode_episode(blob: &[u8], tenant: &str) -> Option<Episode> {
    let mut props = medulla_types::msgpack::decode_property_object(blob).ok()?;
    if props.remove(TENANT_KEY)?.as_str()? != tenant {
        return None;
    }
    props.remove("type");
    remove_row_keys(&mut props);
    let episode: Episode = serde_json::from_value(serde_json::Value::Object(props)).ok()?;
    (episode.tenant.as_str() == tenant).then_some(episode)
}

fn read_episode(core: &GraphCore, tenant: &str, episode_id: &str) -> Option<Episode> {
    let id = episode_node_id(tenant, episode_id);
    medulla_graph_core::unreadable::own_row(
        &id,
        &core.get_node_properties(&id)?,
        (TENANT_KEY, tenant),
        |blob| decode_episode(blob, tenant),
    )
}

/// Every episode of `tenant` whose row `reads` admits.
fn load_episodes(core: &GraphCore, tenant: &str, reads: &dyn Fn(&str) -> bool) -> Vec<Episode> {
    core.each_node_by_label(EPISODE_TYPE)
        .filter(|(id, _)| reads(id))
        .filter_map(|(_, blob)| decode_episode(&blob, tenant))
        .collect()
}

/// What sealing one episode writes (MEDULLA-DECISION-ENGINE-R155.3): the sealed episode and the
/// batch operations that store it; no operations when the very same episode is already sealed.
struct EpisodePlan {
    episode: Episode,
    operations: Vec<serde_json::Value>,
}

/// Plan the episode a remember of `record` seals under `spec`, writing nothing. The episode holds
/// the record and the earlier records the spec names, in time order. Refusals come before any
/// write: `EPISODE_BOUNDARY_MISSING` (no session, or a record outside it), `EPISODE_ORDER_UNKNOWN`
/// (a record without a timestamp), `EPISODE_IMMUTABLE` (the id is sealed with another digest) and
/// `EPISODE_OVERLAP` (the window overlaps another episode of the session).
fn plan_episode(
    core: &GraphCore,
    who: &Rememberer<'_>,
    record: &MemoryRecord,
    spec: &EpisodeSpec,
    mut kept: Option<KeptFor>,
) -> Result<EpisodePlan, String> {
    let tenant = who.tenant;
    let Some(session) = spec.session_id.as_ref() else {
        return Err(refuse(
            EPISODE_BOUNDARY_MISSING.as_str(),
            "an episode spec needs a session_id",
        ));
    };
    let outside = |id: &ResourceId| {
        refuse(
            EPISODE_BOUNDARY_MISSING.as_str(),
            format!(
                "record {} is not an episodic record of session {}",
                id.as_str(),
                session.as_str()
            ),
        )
    };
    if record.session_id.as_ref() != Some(session) || record.tier != MemoryTier::Episodic {
        return Err(outside(&record.memory_id));
    }
    let mut stamps = vec![RecordStamp {
        record_id: record.memory_id.as_str().to_string(),
        timestamp_ms: record.timestamp_ms,
    }];
    for id in &spec.preceding {
        if stamps.iter().any(|stamp| stamp.record_id == id.as_str()) {
            continue;
        }
        let held = read_stored(core, tenant, id.as_str())
            .filter(|_| (who.reads)(&node_id(tenant, id.as_str())))
            .ok_or_else(|| absent_record(id.as_str()))?;
        if held.record.session_id.as_ref() != Some(session)
            || held.record.tier != MemoryTier::Episodic
        {
            return Err(outside(id));
        }
        kept = KeptFor::of_all([kept, held.kept.clone()]);
        stamps.push(RecordStamp {
            record_id: id.as_str().to_string(),
            timestamp_ms: held.record.timestamp_ms,
        });
    }
    if let Some(stamp) = stamps.iter().find(|stamp| stamp.timestamp_ms <= 0) {
        return Err(refuse(
            EPISODE_ORDER_UNKNOWN.as_str(),
            format!("record {} has no timestamp_ms", stamp.record_id),
        ));
    }
    stamps.sort_by(|a, b| {
        (a.timestamp_ms, a.record_id.as_str()).cmp(&(b.timestamp_ms, b.record_id.as_str()))
    });
    let episode = Episode::seal(
        spec.episode_id.as_str(),
        tenant,
        session.as_str(),
        stamps[0].timestamp_ms,
        stamps[stamps.len() - 1].timestamp_ms,
        stamps.iter().map(|stamp| stamp.record_id.clone()).collect(),
    )
    .map_err(invalid)?;
    valid_episode(&episode, &stamps)
        .map_err(|fault| invalid(format!("episode is not valid: {fault:?}")))?;
    // An episode of somebody else answers without a word of what it holds.
    if !(who.reads)(&episode_node_id(tenant, spec.episode_id.as_str())) {
        return Err(invalid(format!(
            "episode {} does not exist",
            spec.episode_id.as_str()
        )));
    }
    match read_episode(core, tenant, spec.episode_id.as_str()) {
        Some(sealed) if sealed.digest == episode.digest => {
            return Ok(EpisodePlan {
                episode,
                operations: Vec::new(),
            });
        }
        Some(sealed) => {
            return Err(refuse(
                EPISODE_IMMUTABLE.as_str(),
                format!(
                    "episode {} is sealed with digest {}; it cannot be written with digest {}",
                    spec.episode_id.as_str(),
                    sealed.digest,
                    episode.digest
                ),
            ));
        }
        None => {}
    }
    let mut all = load_episodes(core, tenant, who.reads);
    all.push(episode.clone());
    if first_session_overlap(&all).is_some_and(|(a, b)| {
        a.episode_id == episode.episode_id || b.episode_id == episode.episode_id
    }) {
        return Err(refuse(
            EPISODE_OVERLAP.as_str(),
            format!(
                "episode {} overlaps another episode of session {}",
                spec.episode_id.as_str(),
                session.as_str()
            ),
        ));
    }
    let id = episode_node_id(tenant, spec.episode_id.as_str());
    let serde_json::Value::Object(mut props) = serde_json::to_value(&episode).map_err(invalid)?
    else {
        return Err(invalid("an episode serializes as an object"));
    };
    props.insert("type".into(), EPISODE_TYPE.into());
    props.insert(TENANT_KEY.into(), tenant.into());
    who.stamp(&mut props);
    keep_for(&mut props, kept.as_ref());
    let mut operations = vec![serde_json::json!({"op": "add_node", "id": id, "properties": props})];
    for record_id in &episode.record_ids {
        operations.push(serde_json::json!({
            "op": "add_edge",
            "source": id,
            "target": node_id(tenant, record_id.as_str()),
            "properties": {"relationship": CONTAINS},
        }));
    }
    Ok(EpisodePlan {
        episode,
        operations,
    })
}

/// The one batch of operations, as the gateway commits it.
fn batch_of(operations: Vec<serde_json::Value>) -> Result<Method, String> {
    let operations_msgpack = rmp_serde::to_vec_named(&serde_json::Value::Array(operations))
        .map_err(|error| {
            refuse(
                "PARAMETER_INVALID",
                format!("record encoding failed: {error}"),
            )
        })?;
    Ok(Method::BatchUpdate { operations_msgpack })
}

/// Every record of `tenant` in the named tiers, tier by tier and in `memory_id` order in each.
/// The walk holds one page of rows, so a reader keeps only what it takes.
fn each_memory<'a>(
    core: &'a GraphCore,
    tenant: &'a str,
    tiers: &'a [MemoryTier],
) -> impl Iterator<Item = Stored> + 'a {
    TIERS
        .iter()
        .filter(|tier| tiers.contains(tier))
        .flat_map(|tier| core.each_node_by_label(tier.node_type()))
        .filter_map(|(_, blob)| decode(&blob, tenant))
}

/// The one answer for a memory record the caller cannot see, whether it is absent or another
/// tenant's: the same code and the same message, which never mentions a tenant.
pub fn absent_record(memory_id: &str) -> String {
    refuse(
        "PARAMETER_INVALID",
        format!("memory record {memory_id} does not exist"),
    )
}

/// Which agent the new record is kept for (MEDULLA-DECISION-ENGINE-R651.15): the one the request
/// names, and the one the rows it is made of are kept for. A run names no other agent than its own.
fn kept_for(
    core: &GraphCore,
    who: &Rememberer<'_>,
    request: &MemoryRememberRequest,
) -> Result<Option<KeptFor>, String> {
    let writer = who.author.as_ref().and_then(|by| by.author.agent.as_ref());
    let named = match (&request.for_agent, writer) {
        (Some(agent), _)
            if agent.trim().is_empty()
                || agent.len() > MAX_AGENT_BYTES
                || agent.chars().any(char::is_control) =>
        {
            return Err(invalid("for_agent names no agent"))
        }
        (Some(agent), Some(writer)) if agent != writer => {
            return Err(refuse(
                "ACCESS_DENIED",
                "an agent keeps a memory for itself only; the person keeps one for any agent",
            ))
        }
        (agent, _) => agent.clone().map(KeptFor::Agent),
    };
    let kept = |id: &str| KeptFor::of_blob(&core.get_node_properties(id)?);
    // What an agent says of a memory kept for it stays with it. The person may say of one what
    // all their agents read, unless the memory is made of it.
    let sources = request
        .links
        .iter()
        .filter(|link| writer.is_some() || link.relation == MemoryRelation::DerivedFrom)
        .map(|link| kept(&link.target));
    Ok(KeptFor::of_all(std::iter::once(named).chain(sources)))
}

/// Most bytes of the name of an agent a memory is kept for.
const MAX_AGENT_BYTES: usize = 256;

fn keep_for(props: &mut serde_json::Map<String, serde_json::Value>, kept: Option<&KeptFor>) {
    if let Some(kept) = kept {
        props.insert(KEPT_FOR_KEY.into(), kept.stored().into());
    }
}

fn node_props(
    who: &Rememberer<'_>,
    request: &MemoryRememberRequest,
    kept: Option<&KeptFor>,
) -> serde_json::Value {
    let mut props = request.record.to_props();
    props.insert(TENANT_KEY.into(), who.tenant.into());
    who.stamp(&mut props);
    stamp_origin(who, request, &mut props);
    keep_for(&mut props, kept);
    serde_json::Value::Object(props)
}

pub fn node_blob(
    who: &Rememberer<'_>,
    request: &MemoryRememberRequest,
    kept: Option<&KeptFor>,
) -> Result<Vec<u8>, String> {
    rmp_serde::to_vec_named(&node_props(who, request, kept)).map_err(|error| {
        refuse(
            "PARAMETER_INVALID",
            format!("record encoding failed: {error}"),
        )
    })
}

/// Two records that differ only in the fields the maintenance routes move are
/// the same record.
fn same_identity(a: &MemoryRecord, b: &MemoryRecord) -> bool {
    let strip = |record: &MemoryRecord| {
        let mut record = record.clone();
        record.importance = 0.0;
        record.access_count = 0;
        record.last_access_ms = 0;
        record.last_decay_ms = 0;
        record.forgotten = false;
        record
    };
    strip(a) == strip(b)
}

/// Whether the indexed vector is the one a repeat remember carries. The index
/// may store a normalized copy, so agreement is cosine, not equality.
fn vectors_agree(stored: &[f32], given: &[f32]) -> bool {
    if stored.len() != given.len() || stored.is_empty() {
        return false;
    }
    let dot: f64 = stored
        .iter()
        .zip(given)
        .map(|(a, b)| f64::from(*a) * f64::from(*b))
        .sum();
    let norm = |v: &[f32]| {
        v.iter()
            .map(|x| f64::from(*x) * f64::from(*x))
            .sum::<f64>()
            .sqrt()
    };
    let (a, b) = (norm(stored), norm(given));
    a > 0.0 && b > 0.0 && dot / (a * b) >= 0.999_999
}

fn check_embedding(embedding: &[f32], what: &str) -> Result<(), String> {
    if embedding.iter().any(|value| !value.is_finite()) {
        return Err(refuse(
            "PARAMETER_INVALID",
            format!("{what} holds a value that is not finite"),
        ));
    }
    Ok(())
}

/// Whether `digest` is 64 lowercase hex characters.
fn is_sha256_hex(digest: &str) -> bool {
    digest.len() == 64
        && digest
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// What an admitted remember does.
pub enum Admitted {
    /// The one batch to commit (the record node with its links, its vector and the usage counter
    /// node of the tenant), then the vector of a record that was stored without it, and the
    /// answer.
    Write(Box<Method>, Option<Box<Method>>, MemoryRememberResult),
    /// The node is already stored but its vector is not indexed: write the vector only.
    Embed(Box<Method>, MemoryRememberResult),
    /// The very same record and vector are already stored: nothing to commit.
    Same(MemoryRememberResult),
}

/// `knob memory.tenant_max_bytes` (MEDULLA-DECISION-ENGINE-R154.1).
pub fn tenant_max_bytes() -> u64 {
    u64::try_from(knob_integer(&TENANT_MAX_BYTES)).unwrap_or(u64::MAX)
}

/// `knob memory.search_state_max_bytes` (MEDULLA-DECISION-ENGINE-R149.4).
pub fn search_state_max_bytes() -> u64 {
    u64::try_from(knob_integer(&SEARCH_STATE_MAX_BYTES)).unwrap_or(u64::MAX)
}

/// Admit one remember against the stored node and the vector index, writing nothing.
///
/// `known_digests` holds the request's attachment digests the caller's owner scope holds in the
/// blob ledger (MEDULLA-MEDIA-VOCAB-R650.3); an attachment outside it refuses `MEDIA_BLOB_UNKNOWN`
/// before any write.
pub fn admit_remember(
    core: &GraphCore,
    who: &Rememberer<'_>,
    request: &MemoryRememberRequest,
    known_digests: &BTreeSet<String>,
    tenant_max_bytes: u64,
) -> Result<Admitted, String> {
    let tenant = who.tenant;
    let record = &request.record;
    // A record naming another tenant answers exactly like a record that does not exist for
    // the caller (MEDULLA-DECISION-ENGINE-R651.4): no distinct code, no existence oracle.
    // One tenant has one identity (MEDULLA-FEDERATED-QUERY-R078.3): the record's tenant is
    // the caller's spelling of the verified tenant, raw or opaque, and a foreign tenant is
    // one whose scope differs.
    if !medulla_types::tenant_identity::same_tenant(record.tenant.as_str(), tenant) {
        return Err(absent_record(record.memory_id.as_str()));
    }
    if record.schema_version != MEMORY_RECORD_SCHEMA_VERSION {
        return Err(refuse(
            "PARAMETER_INVALID",
            format!(
                "memory record schema version {} is not served",
                record.schema_version
            ),
        ));
    }
    if record.text.is_empty() || !record.importance.is_finite() {
        return Err(refuse(
            "PARAMETER_INVALID",
            "a memory record needs text and a finite importance",
        ));
    }
    // MEDULLA-DECISION-ENGINE-R651.4: the bytes the node would store, measured before any write.
    let kept = kept_for(core, who, request)?;
    let blob = node_blob(who, request, kept.as_ref())?;
    let max_entry_bytes = usize::try_from(knob_integer(&ENTRY_MAX_BYTES)).unwrap_or(usize::MAX);
    if blob.len() > max_entry_bytes {
        return Err(refuse(
            MEMORY_ENTRY_TOO_LARGE.as_str(),
            format!(
                "memory record stores {} bytes, above knob memory.entry_max_bytes ({max_entry_bytes})",
                blob.len()
            ),
        ));
    }
    check_embedding(&request.embedding, "the embedding")?;
    if let Some(attachment) = record
        .attachments
        .iter()
        .find(|attachment| !is_sha256_hex(&attachment.blob_digest))
    {
        return Err(refuse(
            "PARAMETER_INVALID",
            format!(
                "attachment digest '{}' is not 64 lowercase hex characters",
                attachment.blob_digest
            ),
        ));
    }
    if let Some(attachment) = record
        .attachments
        .iter()
        .find(|attachment| !known_digests.contains(&attachment.blob_digest))
    {
        return Err(refuse(
            "MEDIA_BLOB_UNKNOWN",
            format!(
                "attachment digest '{}' is not held by the caller's owner scope",
                attachment.blob_digest
            ),
        ));
    }
    let max_blob_bytes = medulla_work_types::memory::media_max_blob_bytes();
    if let Some(attachment) = record
        .attachments
        .iter()
        .find(|attachment| attachment.byte_len > max_blob_bytes)
    {
        return Err(refuse(
            "MEDIA_TOO_LARGE",
            format!(
                "attachment of {} bytes is above knob media.max_blob_bytes ({max_blob_bytes})",
                attachment.byte_len
            ),
        ));
    }
    let episode_plan = request
        .episode
        .as_ref()
        .map(|spec| plan_episode(core, who, record, spec, kept.clone()))
        .transpose()?;
    let episode_view = episode_plan.as_ref().map(|plan| plan.episode.view());
    let episode_ops = episode_plan.map(|plan| plan.operations).unwrap_or_default();
    let id = node_id(tenant, record.memory_id.as_str());
    let answer = |stored| MemoryRememberResult {
        memory_id: record.memory_id.clone(),
        stored,
        episode: episode_view.clone(),
    };
    let embed = |embedding: &[f32]| {
        (!embedding.is_empty()).then(|| {
            Box::new(Method::AddEmbedding {
                node_id: id.clone(),
                embedding: embedding.to_vec(),
            })
        })
    };
    // A record of somebody else is neither compared nor replaced.
    if !(who.reads)(&id) {
        return Err(absent_record(record.memory_id.as_str()));
    }
    let Some(existing) = read_stored(core, tenant, record.memory_id.as_str()) else {
        let write = admitted_batch(
            core,
            who,
            &id,
            (request, kept.as_ref()),
            (blob.len() as u64, tenant_max_bytes),
            episode_ops,
        )?;
        return Ok(Admitted::Write(Box::new(write), None, answer(true)));
    };
    let indexed = core.semantic_store.read().get_embedding(&id);
    let conflict = || {
        refuse(
            "PARAMETER_INVALID",
            format!(
                "memory record {} is already stored with a different body",
                record.memory_id.as_str()
            ),
        )
    };
    if !same_identity(&existing.record, record) || existing.links_digest != links_digest(request) {
        return Err(conflict());
    }
    // The record is already stored: only a still-unsealed episode and a still-missing vector
    // are written.
    let unchanged = |stored: bool| -> Result<Admitted, String> {
        if episode_ops.is_empty() {
            Ok(Admitted::Same(answer(stored)))
        } else {
            Ok(Admitted::Write(
                Box::new(batch_of(episode_ops.clone())?),
                None,
                answer(stored),
            ))
        }
    };
    match (indexed, request.embedding.is_empty()) {
        (_, true) => unchanged(false),
        (Some(stored), false) if vectors_agree(&stored, &request.embedding) => unchanged(false),
        (Some(_), false) => Err(conflict()),
        (None, false) => {
            let embed = embed(&request.embedding).expect("a non-empty embedding");
            if episode_ops.is_empty() {
                Ok(Admitted::Embed(embed, answer(true)))
            } else {
                Ok(Admitted::Write(
                    Box::new(batch_of(episode_ops.clone())?),
                    Some(embed),
                    answer(true),
                ))
            }
        }
    }
}

/// Admit the tenant total (MEDULLA-DECISION-ENGINE-R154.1) and build the one batch that writes the
/// record node and the tenant's counter node. The counter is a durable graph node; the batch is
/// the only writer of a new record, so the counter and the node land together. A projected total
/// above `knob memory.tenant_max_bytes` refuses `MEMORY_TENANT_QUOTA_EXCEEDED`. The counter is
/// exact: every write and removal of a memory node moves it in the same transaction
/// (`GraphTxn::add_node` / `remove_node`), so admission trusts it and never re-measures. A tenant
/// with no counter node yet is measured once by a scan, and the batch below writes its counter.
fn admitted_batch(
    core: &GraphCore,
    who: &Rememberer<'_>,
    id: &str,
    (request, kept): (&MemoryRememberRequest, Option<&KeptFor>),
    (blob_len, max_tenant): (u64, u64),
    episode_ops: Vec<serde_json::Value>,
) -> Result<Method, String> {
    let tenant = who.tenant;
    if let Some(marking) = request
        .markings
        .iter()
        .find(|marking| !(who.holds)(marking))
    {
        return Err(refuse(
            "ACCESS_DENIED",
            format!("the writer does not hold the marking '{marking}'"),
        ));
    }
    let links = link_operations(core, who, id, (request, kept))?;
    let replaced = core
        .get_node_properties(id)
        .map_or(0, |stored| stored.len() as u64);
    let project = |total: u64| total.saturating_sub(replaced).saturating_add(blob_len);
    let projected = project(read_usage(core, tenant).unwrap_or_else(|| scan_usage(core, tenant)));
    if projected > max_tenant {
        return Err(refuse(
            MEMORY_TENANT_QUOTA_EXCEEDED.as_str(),
            format!(
                "the tenant's memory would store {projected} bytes, above knob memory.tenant_max_bytes ({max_tenant})"
            ),
        ));
    }
    let mut operations = vec![
        serde_json::json!({"op": "add_node", "id": id, "properties": node_props(who, request, kept)}),
        serde_json::json!({"op": "add_node", "id": usage_node_id(tenant), "properties": usage_props(tenant, projected)}),
    ];
    operations.extend(links);
    if !request.embedding.is_empty() {
        operations.push(serde_json::json!({
            "op": "add_embedding", "id": id, "embedding": request.embedding,
        }));
    }
    operations.extend(episode_ops);
    batch_of(operations)
}

/// The attachment digests of a `MemoryRemember` that the caller's owner scope holds in the blob
/// ledger (MEDULLA-MEDIA-VOCAB-R650.3). Empty for any other method, for a build without the
/// `blob` feature and for a request with no verified carrier.
pub async fn known_attachment_digests(
    state: &Arc<RwLock<ServerState>>,
    owner_scope: &str,
    method: &Method,
) -> BTreeSet<String> {
    let Method::MemoryRemember { request } = method else {
        return BTreeSet::new();
    };
    if request.record.attachments.is_empty() {
        return BTreeSet::new();
    }
    #[cfg(feature = "blob")]
    {
        use medulla_server_blob::blob::BlobStateExt;
        let Ok(holder) = medulla_server_blob::blob::store::HolderId::for_owner(owner_scope) else {
            return BTreeSet::new();
        };
        let guard = state.read().await;
        let Some(cursors) = guard.blob_cursors() else {
            return BTreeSet::new();
        };
        request
            .record
            .attachments
            .iter()
            .filter(|attachment| {
                cursors
                    .store
                    .has_named_holder(&attachment.blob_digest, holder.as_str())
                    .unwrap_or(false)
            })
            .map(|attachment| attachment.blob_digest.clone())
            .collect()
    }
    #[cfg(not(feature = "blob"))]
    {
        let _ = (state, owner_scope);
        BTreeSet::new()
    }
}

/// Check each held attachment's declared MIME against the type its first bytes name
/// (MEDULLA-MEDIA-VOCAB-R650.4). An attachment the owner scope does not hold, or one above the
/// size limit, is left to `admit_remember`, which refuses it first. `Ok` for any other method.
pub async fn check_attachment_types(
    state: &Arc<RwLock<ServerState>>,
    method: &Method,
    known_digests: &BTreeSet<String>,
) -> Result<(), String> {
    let Method::MemoryRemember { request } = method else {
        return Ok(());
    };
    #[cfg(feature = "blob")]
    {
        use medulla_server_blob::blob::BlobStateExt;
        let max_blob_bytes = medulla_work_types::memory::media_max_blob_bytes();
        let store = {
            let guard = state.read().await;
            guard.blob_cursors().map(|cursors| cursors.store.clone())
        };
        let Some(store) = store else {
            return Ok(());
        };
        for attachment in &request.record.attachments {
            if !known_digests.contains(&attachment.blob_digest)
                || attachment.byte_len > max_blob_bytes
            {
                continue;
            }
            // The blob digest names the whole blob; its first bytes are the first chunk of the
            // manifest, whose digest is a different value.
            let Some(first_chunk) = store
                .get_manifest(&attachment.blob_digest)?
                .and_then(|manifest| manifest.chunks.into_iter().next())
            else {
                continue;
            };
            let Some(chunk) = store.get_chunk(&first_chunk)? else {
                continue;
            };
            match medulla_modality::media_memory::sniff_mime(&chunk) {
                None => {
                    return Err(refuse(
                        "MEDIA_TYPE_UNSUPPORTED",
                        format!(
                            "attachment '{}' has an unsupported type",
                            attachment.blob_digest
                        ),
                    ));
                }
                Some(sniffed) if sniffed != attachment.mime => {
                    return Err(refuse(
                        "MEDIA_TYPE_MISMATCH",
                        format!(
                            "attachment '{}' declares '{}' but is '{sniffed}'",
                            attachment.blob_digest, attachment.mime
                        ),
                    ));
                }
                Some(_) => {}
            }
        }
        Ok(())
    }
    #[cfg(not(feature = "blob"))]
    {
        let _ = (state, request, known_digests);
        Ok(())
    }
}

/// Where a vector is written, for the drift monitors.
fn embedding_scope(
    ctx: &MutationCtx<'_>,
) -> medulla_h_graph_ops::graph_ops::gateway_graph::EmbeddingWriteScope {
    medulla_h_graph_ops::graph_ops::gateway_graph::EmbeddingWriteScope {
        tenant: ctx.tenant_scope.to_string(),
        graph: ctx.graph_name.to_string(),
        shard: ctx.persistence.map_or(0, |p| {
            p.shard_of(&medulla_kernel::persist::sanitize(ctx.graph_name))
        }) as u32,
    }
}

/// Commit the vector write of a record stored without its vector through the existing
/// `AddEmbedding` gateway path.
///
/// The vector is its own durable commit, so it carries its own attempt identity: a nonce and an
/// idempotency key derived from the remember's, distinct from the node commit's (the replay
/// ledger refuses a second commit under the same nonce, `REPLAY_NONCE_CONSUMED`) and
/// deterministic, so a retried remember derives the same embedding key.
async fn commit_embedding(ctx: &MutationCtx<'_>, write: &Method) -> Option<Response> {
    let Method::AddEmbedding { node_id, embedding } = write else {
        return None;
    };
    let key = format!("{}#embedding", ctx.idempotency_key);
    let nonce = ctx.attempt_nonce.map(|attempt| {
        use sha2::{Digest, Sha256};
        let mut hasher = Sha256::new();
        hasher.update(attempt.as_bytes());
        hasher.update(b"memory-remember-embedding");
        medulla_types_contract::contract::Nonce::from_bytes(hasher.finalize().into())
    });
    let ctx = &MutationCtx {
        attempt_nonce: nonce,
        idempotency_key: &key,
        anonymous: ctx.anonymous,
        req_id: ctx.req_id,
        caller: ctx.caller,
        principal: ctx.principal,
        read_authority: ctx.read_authority,
        tenant_scope: ctx.tenant_scope,
        graph_name: ctx.graph_name,
        graph_type: ctx.graph_type,
        owner: ctx.owner,
        importing: ctx.importing,
        isolation: ctx.isolation,
        core: ctx.core,
        persistence: ctx.persistence,
        #[cfg(feature = "streaming")]
        cdc: ctx.cdc,
        materialization_manifest: ctx.materialization_manifest,
        write_coalescer: ctx.write_coalescer,
        status_writer: ctx.status_writer,
    };
    let (node_id, embedding) = (node_id.clone(), embedding.clone());
    let scope = embedding_scope(ctx);
    let plan = MutationPlan::for_method(write);
    Some(
        medulla_server_ops::api::ingest::graph::commit_gateway(ctx, &plan, write, move |core| {
            medulla_h_graph_ops::graph_ops::gateway_graph::apply_add_embedding(
                core, node_id, embedding, &scope,
            )
        })
        .await,
    )
}

/// The per-tenant gate serializing the remembers of one tenant.
fn tenant_gate(tenant: &str) -> std::sync::Arc<tokio::sync::Mutex<()>> {
    use medulla_kernel::lock_recovery::LockRecovery;
    static GATES: std::sync::OnceLock<
        std::sync::Mutex<BTreeMap<String, std::sync::Arc<tokio::sync::Mutex<()>>>>,
    > = std::sync::OnceLock::new();
    let mut gates = GATES
        .get_or_init(|| std::sync::Mutex::new(BTreeMap::new()))
        .lock_recovering("memory surface tenant gates");
    std::sync::Arc::clone(gates.entry(tenant.to_string()).or_default())
}

/// The `Route::MemorySurface` entry: admit the remember and commit the record, its links and its
/// vector as one batch through the coalescable gateway.
pub async fn handle_remember(
    ctx: &MutationCtx<'_>,
    _tenant_id: &str,
    method: &Method,
    known_digests: &BTreeSet<String>,
) -> Option<Response> {
    let Method::MemoryRemember { request } = method else {
        return None;
    };
    let ok = |answer| ResultPayload::of::<MemoryRememberResultKind>(answer);
    // One remember of a tenant at a time: the counter node is read at admission and written by
    // the batch, so two concurrent writes must not both start from the same total.
    let tenant_gate = tenant_gate(ctx.tenant_scope);
    let _held = tenant_gate.lock().await;
    let engine = mutation::writer_is_system(ctx.isolation, ctx.caller);
    let reads = |id: &str| mutation::reads_row(ctx, id);
    let carrier = ctx.read_authority.and_then(GraphReadAuthority::carrier);
    // The owner of an instance without sign-in is a System identity, and writes as the person.
    let names_author = !engine || ctx.anonymous;
    let author = match carrier.filter(|_| names_author).map(Author::of).transpose() {
        Ok(author) => author,
        Err(error) => return Some(Response::err(ctx.req_id, error)),
    };
    let held = carrier
        .map(|carrier| medulla_graph_core::rls::markings_of_scopes(carrier.scopes()))
        .unwrap_or_default();
    let who = Rememberer {
        tenant: ctx.tenant_scope,
        owner: ctx.caller.filter(|_| !engine),
        reads: &reads,
        author,
        holds: &|marking| held.contains(marking),
    };
    match admit_remember(ctx.core, &who, request, known_digests, tenant_max_bytes()) {
        Err(error) => Some(Response::err(ctx.req_id, error)),
        Ok(Admitted::Same(answer)) => Some(Response::ok(ctx.req_id, ok(answer))),
        Ok(Admitted::Embed(embed, answer)) => {
            let response = commit_embedding(ctx, &embed).await?;
            Some(if response.error.is_some() {
                response
            } else {
                Response::ok(ctx.req_id, ok(answer))
            })
        }
        Ok(Admitted::Write(write, embed, answer)) => {
            let plan = MutationPlan::for_method(&write);
            let Method::BatchUpdate { operations_msgpack } = write.as_ref().clone() else {
                return Some(Response::err(
                    ctx.req_id,
                    refuse("PARAMETER_INVALID", "an admitted write is one batch"),
                ));
            };
            let scope = embedding_scope(ctx);
            let embedded = (answer.stored && embed.is_none() && !request.embedding.is_empty())
                .then(|| {
                    let id = node_id(ctx.tenant_scope, request.record.memory_id.as_str());
                    (id, request.embedding.clone())
                });
            // The one write that sets the usage counter of the tenant and the author of a memory.
            let counting = MutationCtx {
                status_writer: medulla_types::edit_machine::StatusWriter::MemoryUsage,
                ..*ctx
            };
            let node = medulla_server_ops::api::ingest::graph::commit_gateway(
                &counting,
                &plan,
                &write,
                move |core| {
                    let written_at = core.version().saturating_add(1);
                    medulla_graph_algos::algorithms::batch_update(core, &operations_msgpack)?;
                    if let Some((node_id, vector)) = &embedded {
                        medulla_h_graph_ops::graph_ops::gateway_graph::report_embedding(
                            core, node_id, vector, &scope, written_at,
                        );
                    }
                    ResultPayload::of::<MemoryRememberResultKind>(answer)
                },
            )
            .await;
            let Some(embed) = embed else {
                return Some(node);
            };
            if node.error.is_some() {
                return Some(node);
            }
            let vector = commit_embedding(ctx, &embed).await?;
            Some(if vector.error.is_some() { vector } else { node })
        }
    }
}

/// The derivation text of every attachment of `record`, lower case.
fn derivation_text(core: &GraphCore, record: &MemoryRecord) -> String {
    record
        .attachments
        .iter()
        .flat_map(|attachment| attachment.derivation_ids.iter())
        .filter_map(|id| core.get_node_properties(id.as_str()))
        .filter_map(|blob| medulla_types::msgpack::decode_property_object(&blob).ok())
        .filter_map(|props| {
            props
                .get(DERIVATION_TEXT_KEY)
                .and_then(serde_json::Value::as_str)
                .map(str::to_lowercase)
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// The share of `keywords` found in the record's text, topics or derivation text.
fn keyword_overlap(core: &GraphCore, record: &MemoryRecord, keywords: &[String]) -> f64 {
    if keywords.is_empty() {
        return 0.0;
    }
    let haystack = format!(
        "{} {} {}",
        record.text.to_lowercase(),
        record.topics.join(" ").to_lowercase(),
        derivation_text(core, record)
    );
    let found = keywords
        .iter()
        .filter(|keyword| haystack.contains(keyword.as_str()))
        .count();
    found as f64 / keywords.len() as f64
}

fn to_q16(score: f64) -> u32 {
    (score.clamp(0.0, 1.0) * Q16_ONE).round() as u32
}

fn invalid(detail: impl std::fmt::Display) -> String {
    refuse("PARAMETER_INVALID", detail)
}

/// A record whose attachment derivation scores above the record's own cosine takes that score as
/// its candidate similarity; a record the vector index did not return joins at that score. The
/// record stays one candidate (MEDULLA-MEDIA-VOCAB-R650.3).
fn raise_by_derivations(
    core: &GraphCore,
    tenant: &str,
    request: &MemoryRecallRequest,
    searched_by_request: &impl Fn(&Stored) -> bool,
    candidates: &mut Vec<(f64, Stored)>,
) {
    let tiers: &[MemoryTier] = if request.tiers.is_empty() {
        &TIERS
    } else {
        &request.tiers
    };
    for stored in each_memory(core, tenant, tiers) {
        if !searched_by_request(&stored) {
            continue;
        }
        let owned: Vec<(String, Vec<f32>)> = {
            let store = core.semantic_store.read();
            stored
                .record
                .attachments
                .iter()
                .flat_map(|attachment| attachment.derivation_ids.iter())
                .filter_map(|id| {
                    store
                        .get_embedding(id.as_str())
                        .map(|embedding| (id.as_str().to_string(), embedding))
                })
                .collect()
        };
        let Some(best) = match_derivation(&request.query_embedding, &owned, SEARCH_FANOUT)
            .into_iter()
            .next()
        else {
            continue;
        };
        let score = f64::from(best.score).clamp(0.0, 1.0);
        let held = candidates
            .iter()
            .position(|(_, held)| held.record.memory_id == stored.record.memory_id);
        match held {
            Some(at) if score > candidates[at].0 => candidates[at].0 = score,
            Some(_) => {}
            None => candidates.push((score, stored)),
        }
    }
}

/// The graph writes one admitted remember makes, for a caller that commits them itself
/// (MEDULLA-DECISION-ENGINE-R150.3): the record batch, then its embedding. An identical
/// record already stored writes nothing.
pub fn stage_remember(
    core: &GraphCore,
    who: &Rememberer<'_>,
    request: &MemoryRememberRequest,
) -> Result<Vec<Method>, String> {
    Ok(
        match admit_remember(core, who, request, &BTreeSet::new(), tenant_max_bytes())? {
            Admitted::Write(write, embed, _) => {
                std::iter::once(*write).chain(embed.map(|m| *m)).collect()
            }
            Admitted::Embed(embed, _) => vec![*embed],
            Admitted::Same(_) => Vec::new(),
        },
    )
}

/// The node id of the row that carries a session note's own fields beside its memory record.
fn session_note_node_id(tenant: &str, note_id: &str) -> String {
    format!("sessionnote:{}", node_id(tenant, note_id))
}

const NOTE_TYPE: &str = "SessionNote";

/// Stage a session note (MEDULLA-DECISION-ENGINE-R150.3): its memory record, admitted exactly
/// like a remember (entry size, tenant quota, one counter batch), and the sidecar row holding the
/// note's fields. Both are private rows of `owner`, the verified agent id a read compares. The same note again stages nothing and answers `false`. A note whose id is
/// already held by another user refuses `NOTE_UNAUTHORIZED` with the answer of an absent note.
pub fn stage_session_note(
    core: &GraphCore,
    tenant: &str,
    owner: &str,
    note: &SessionNoteBody,
    embedding: Vec<f32>,
    now_ms: i64,
) -> Result<(Vec<Method>, bool, String), String> {
    let sidecar = session_note_node_id(tenant, &note.note_id);
    let digest = note.record_digest().to_hex();
    if let Some(blob) = core.get_node_properties(&sidecar) {
        let held = medulla_types::msgpack::decode_property_object(&blob).unwrap_or_default();
        let names = |key: &str| held.get(key).and_then(serde_json::Value::as_str);
        if names("user_id") != Some(note.user_id.as_str())
            || names("_owner_id").is_some_and(|held_by| held_by != owner)
        {
            return Err(refuse(
                NOTE_UNAUTHORIZED.as_str(),
                "the note is not visible to the caller",
            ));
        }
    }
    let record = note
        .to_record(tenant, now_ms)
        .map_err(|error| refuse("PARAMETER_INVALID", error))?;
    // The rows of the note belong to its writer. The note itself is kept by its user, above.
    let who = Rememberer {
        owner: Some(owner),
        ..Rememberer::engine(tenant)
    };
    let mut methods = stage_remember(core, &who, &MemoryRememberRequest::new(record, embedding))?;
    if core.get_node_properties(&sidecar).is_none() {
        let serde_json::Value::Object(mut props) =
            serde_json::to_value(note).map_err(|error| refuse("PARAMETER_INVALID", error))?
        else {
            return Err(refuse(
                "PARAMETER_INVALID",
                "a note serializes as an object",
            ));
        };
        props.insert("type".into(), NOTE_TYPE.into());
        props.insert(TENANT_KEY.into(), tenant.into());
        who.stamp(&mut props);
        props.insert("revision".into(), 1u64.into());
        props.insert("created_ms".into(), now_ms.max(0).into());
        props.insert("record_digest".into(), digest.clone().into());
        methods.push(Method::AddNode {
            node_id: sidecar,
            properties_msgpack: rmp_serde::to_vec_named(&props)
                .map_err(|error| refuse("PARAMETER_INVALID", error))?,
        });
    }
    let stored = !methods.is_empty();
    Ok((methods, stored, digest))
}

/// One stored note read back: its fields, the embedding it is recalled by and its digest.
fn read_session_note(
    core: &GraphCore,
    tenant: &str,
    note_id: &str,
) -> Option<(StoredNote, String)> {
    let mut props = medulla_types::msgpack::decode_property_object(
        &core.get_node_properties(&session_note_node_id(tenant, note_id))?,
    )
    .ok()?;
    if props.remove(TENANT_KEY)?.as_str()? != tenant {
        return None;
    }
    let revision = props.remove("revision")?.as_u64()?;
    let created_ms = props.remove("created_ms")?.as_u64()?;
    let digest = props.remove("record_digest")?.as_str()?.to_string();
    props.remove("type");
    remove_row_keys(&mut props);
    // The write chokepoint stamps the writer's tenant and owner on every node it creates
    // (MEDULLA-IDENTITY-R760.6); the body refuses unknown fields, so those stamps come off
    // before it decodes, or every stored note would read as absent.
    medulla_server_api_knob_config::mutation_batch::node_stamp::remove_writer_stamps(&mut props);
    let body: SessionNoteBody = serde_json::from_value(serde_json::Value::Object(props)).ok()?;
    let embedding = core
        .semantic_store
        .read()
        .get_embedding(&node_id(tenant, note_id))
        .unwrap_or_default();
    Some((
        StoredNote {
            body,
            revision,
            embedding,
            created_ms,
        },
        digest,
    ))
}

/// Flag the session notes among `hits` (MEDULLA-DECISION-ENGINE-R150.2, R150.3): stale, archived,
/// conflicting, applied. Every note stays visible and flagged; an archived one is dropped unless
/// the request asks for it. Returns the flags and the evidence premises of the applied notes.
fn annotate_recalled_notes(
    core: &GraphCore,
    tenant: &str,
    now_ms: i64,
    request: &MemoryRecallRequest,
    hits: &mut Vec<MemoryHit>,
    tokens_used: &mut u32,
) -> (Vec<NoteView>, Vec<String>) {
    let found: Vec<(StoredNote, String)> = hits
        .iter()
        .filter(|hit| hit.record.kind == MemoryKind::SessionNote)
        .filter_map(|hit| read_session_note(core, tenant, hit.record.memory_id.as_str()))
        .collect();
    if found.is_empty() {
        return (Vec::new(), Vec::new());
    }
    let mut knobs = NoteKnobs::default();
    if let Some(min) = request.min_relevance {
        knobs.min_relevance_q4 = (min * 10_000.0).round().clamp(0.0, 10_000.0) as u16;
    }
    let current = request.current_revision.unwrap_or_else(|| {
        found
            .iter()
            .map(|(note, _)| note.body.source_revision)
            .max()
            .unwrap_or(0)
    });
    let stored: Vec<StoredNote> = found.iter().map(|(note, _)| note.clone()).collect();
    let views = annotate_notes_with(
        &stored,
        &request.query_embedding,
        u64::try_from(now_ms).unwrap_or(0),
        current,
        &knobs,
    );
    let mut kept = Vec::new();
    let mut premises = Vec::new();
    for (view, (note, digest)) in views.into_iter().zip(&found) {
        if view.archived && !request.include_archived {
            if let Some(index) = hits
                .iter()
                .position(|hit| hit.record.memory_id.as_str() == view.note_id)
            {
                *tokens_used =
                    tokens_used.saturating_sub(kernel::record_tokens(&hits.remove(index).record));
            }
            continue;
        }
        if view.applied {
            premises.extend([
                format!("note:id={}", view.note_id),
                format!("note:revision={}", view.revision),
                format!("note:digest={digest}"),
                format!("note:run={}", note.body.run_id),
                format!("note:relevance_q4={}", view.relevance_q4),
                format!("note:stale={}", view.stale),
                format!("note:conflict={}", view.conflict),
            ]);
        }
        kept.push(view);
    }
    if !premises.is_empty() {
        premises.extend([
            format!(
                "knob:memory.note_stale_after={}",
                knobs.stale_after_ms / 86_400_000
            ),
            format!(
                "knob:memory.note_archive_after={}",
                knobs.archive_after_ms / 86_400_000
            ),
            format!(
                "knob:memory.note_min_relevance={}",
                KnobValue::DecimalMicros(i64::from(knobs.min_relevance_q4) * 100).render()
            ),
        ]);
    }
    (kept, premises)
}

/// Answer one recall for `tenant` as of `now_ms`.
/// What narrows one recall beyond the filters its request carries. A narrowing only removes
/// records; it never adds one.
#[derive(Debug, Default, Clone)]
pub struct Narrowing {
    /// The provenance keys of the resolved document sets (MEDULLA-DECISION-ENGINE-R656.3).
    pub documents: Option<BTreeSet<String>>,
    /// The sessions of the resolved memory scope (MEDULLA-DECISION-ENGINE-R651.9).
    pub sessions: Option<BTreeSet<String>>,
}

pub fn recall(
    core: &GraphCore,
    tenant: &str,
    now_ms: i64,
    request: &MemoryRecallRequest,
    narrowing: Option<&Narrowing>,
) -> Result<MemoryRecallResult, String> {
    let allowed = narrowing.and_then(|narrowing| narrowing.documents.as_ref());
    let scope_sessions = narrowing.and_then(|narrowing| narrowing.sessions.as_ref());
    check_embedding(&request.query_embedding, "the query embedding")?;
    if request
        .min_relevance
        .is_some_and(|min| !(0.0..=1.0).contains(&min))
    {
        return Err(refuse(
            NOTE_RELEVANCE_OUT_OF_RANGE.as_str(),
            "min_relevance is outside [0, 1]",
        ));
    }
    if request.budget == 0 {
        return Err(invalid("a recall needs a token budget above zero"));
    }
    let keywords: Vec<String> = request
        .keywords
        .iter()
        .map(|keyword| keyword.trim().to_lowercase())
        .filter(|keyword| !keyword.is_empty())
        .collect();
    let has_embedding = !request.query_embedding.is_empty();
    let has_keywords = !keywords.is_empty();
    if request.include_media && !has_embedding {
        return Err(invalid("include_media needs a non-empty query embedding"));
    }
    if !has_embedding && !has_keywords && request.prime_session.is_none() && !request.include_plan {
        return Err(invalid(
            "a recall needs a query embedding, keywords, a session to prime or a plan",
        ));
    }
    let as_of = request.as_of_ms.unwrap_or(now_ms);
    let tiers: &[MemoryTier] = if request.tiers.is_empty() {
        &TIERS
    } else {
        &request.tiers
    };
    let visible = |stored: &Stored| {
        let record = &stored.record;
        !record.forgotten
            && record.timestamp_ms <= as_of
            && record.expires_at_ms.is_none_or(|expires| expires > as_of)
    };
    // MEDULLA-DECISION-ENGINE-R656.3: a resolved document set only narrows;
    // a record counts when the document it was derived from is a member.
    let in_document_set = |stored: &Stored| {
        allowed.is_none_or(|set| {
            stored
                .record
                .provenance_key
                .as_ref()
                .is_some_and(|key| set.contains(key.as_str()))
        })
    };
    // MEDULLA-DECISION-ENGINE-R155.3: the episodes the recall sees are the ones sealed by `as_of`
    // (end at or below it), of the session the request names when it names one.
    let episodes: Vec<Episode> = match request.episode_scope {
        Some(EpisodeScope::Episodes | EpisodeScope::Both) => {
            let sealed = load_episodes(core, tenant, &|_| true);
            episodes_visible_at(&sealed, tenant, as_of)
                .into_iter()
                .filter(|episode| {
                    request
                        .scope
                        .as_ref()
                        .is_none_or(|session| *session == episode.session_id)
                })
                .filter(|episode| {
                    scope_sessions
                        .is_none_or(|sessions| sessions.contains(episode.session_id.as_str()))
                })
                .cloned()
                .collect()
        }
        _ => Vec::new(),
    };
    let episode_members: BTreeSet<&str> = episodes
        .iter()
        .flat_map(|episode| episode.record_ids.iter().map(ResourceId::as_str))
        .collect();
    // MEDULLA-DECISION-ENGINE-R651.9: a resolved memory scope names the sessions searched; a
    // record outside every named session, or in none, is not searched.
    let in_memory_scope = |stored: &Stored| {
        scope_sessions.is_none_or(|sessions| {
            stored
                .record
                .session_id
                .as_ref()
                .is_some_and(|session| sessions.contains(session.as_str()))
        })
    };
    let in_episode_scope = |stored: &Stored| match request.episode_scope {
        None => true,
        Some(EpisodeScope::Episodes) => episode_members.contains(stored.record.memory_id.as_str()),
        Some(EpisodeScope::Live) => stored.record.tier == MemoryTier::Working,
        Some(EpisodeScope::Both) => {
            episode_members.contains(stored.record.memory_id.as_str())
                || stored.record.tier == MemoryTier::Working
        }
    };
    let searched_by_request = |stored: &Stored| {
        visible(stored)
            && in_document_set(stored)
            && in_memory_scope(stored)
            && in_episode_scope(stored)
            && tiers.contains(&stored.record.tier)
            && request
                .scope
                .as_ref()
                .is_none_or(|scope| stored.record.session_id.as_ref() == Some(scope))
    };

    // Candidates: cosine on the vector index when the query carries an
    // embedding, otherwise a bounded scan of the tiers for the keywords.
    let mut candidates: Vec<(f64, Stored)> = Vec::new();
    if has_embedding {
        let prefix = tenant_prefix(tenant);
        let found = core.semantic_store.read().semantic_search_filtered(
            &request.query_embedding,
            SEARCH_FANOUT,
            |id| id.starts_with(&prefix),
        );
        for (id, similarity) in found {
            let Some(stored) = core
                .get_node_properties(&id)
                .and_then(|blob| decode(&blob, tenant))
            else {
                continue;
            };
            if searched_by_request(&stored) {
                candidates.push((f64::from(similarity).clamp(0.0, 1.0), stored));
            }
        }
        if request.include_media {
            raise_by_derivations(core, tenant, request, &searched_by_request, &mut candidates);
        }
    }
    let score_of = |semantic: f64, stored: &Stored| {
        let lexical = keyword_overlap(core, &stored.record, &keywords);
        match (has_embedding, has_keywords) {
            (true, true) => SEMANTIC_WEIGHT * semantic + KEYWORD_WEIGHT * lexical,
            (true, false) => semantic,
            _ => lexical,
        }
    };
    // A keyword may match every record, so the ranking holds the score, the id and the cost of a
    // match. The record itself is read when it is a hit.
    let rank_of = |semantic: f64, stored: &Stored| {
        let score = score_of(semantic, stored);
        let cost = kernel::record_tokens(&stored.record);
        let id = stored.record.memory_id.as_str().to_owned();
        (score > 0.0 && cost <= request.budget).then_some((score, id, cost))
    };
    let mut ranked: Vec<(f64, String, u32)> = if has_embedding {
        let found = candidates.iter();
        found
            .filter_map(|(semantic, stored)| rank_of(*semantic, stored))
            .collect()
    } else if has_keywords {
        each_memory(core, tenant, tiers)
            .filter(|stored| searched_by_request(stored))
            .filter_map(|stored| rank_of(0.0, &stored))
            .collect()
    } else {
        Vec::new()
    };
    drop(candidates);
    ranked.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    let mut hits = Vec::new();
    let mut tokens_used: u32 = 0;
    for (score, memory_id, cost) in ranked {
        if tokens_used == request.budget {
            break;
        }
        if tokens_used.saturating_add(cost) > request.budget {
            continue;
        }
        let Some(stored) = core
            .get_node_properties(&node_id(tenant, &memory_id))
            .and_then(|blob| decode(&blob, tenant))
        else {
            continue;
        };
        tokens_used += cost;
        hits.push(MemoryHit {
            record: stored.record,
            author: stored.author,
            score_q16: to_q16(score),
        });
    }

    let mementos = match &request.prime_session {
        None => Vec::new(),
        Some(session) => {
            let records: Vec<MemoryRecord> = each_memory(core, tenant, &TIERS)
                .filter(visible)
                .filter(|stored| stored.record.session_id.as_ref() == Some(session))
                .map(|stored| stored.record)
                .collect();
            let cap = u32::try_from(knob_integer(&kernel::MEMENTO_TOKEN_CAP)).unwrap_or(u32::MAX);
            kernel::compress_to_mementos(&records, cap)
        }
    };

    let plan = request.include_plan.then(|| {
        let searched: Vec<MemoryRecord> = each_memory(core, tenant, tiers)
            .filter(|stored| searched_by_request(stored))
            .map(|stored| stored.record)
            .take(PLAN_RECORD_CAP + 1)
            .collect();
        plan_over(core, tenant, &searched)
    });
    let plan_digest = recall_plan_digest(request, &keywords)?;
    let drift = request
        .previous_manifest_digest
        .as_deref()
        .map(|previous| manifest_drift(core, tenant, previous))
        .transpose()?;
    let (notes, note_premises) =
        annotate_recalled_notes(core, tenant, now_ms, request, &mut hits, &mut tokens_used);
    Ok(MemoryRecallResult {
        hits,
        tokens_used,
        mementos,
        plan,
        plan_digest,
        drift,
        notes,
        note_premises,
        episodes: episodes.iter().map(Episode::view).collect(),
        as_of_ms: as_of,
        episode_scope: request.episode_scope,
        memory_scope: request
            .memory_scope
            .as_ref()
            .map(|reference| reference.scope_id.clone()),
        scope_session_count: scope_sessions
            .map(|sessions| u32::try_from(sessions.len()).unwrap_or(u32::MAX)),
    })
}

/// The consolidation plan over the searched records. Each record's nearest
/// neighbours come from the vector index, restricted to the tenant's memory
/// nodes; the kernel only reads them.
fn plan_over(
    core: &GraphCore,
    tenant: &str,
    searched: &[MemoryRecord],
) -> medulla_work_types::memory::ConsolidationPlan {
    let covered = &searched[..searched.len().min(PLAN_RECORD_CAP)];
    let merge_cosine = knob_decimal(&kernel::MERGE_COSINE);
    let prefix = tenant_prefix(tenant);
    let by_id: BTreeMap<&str, &MemoryRecord> = covered
        .iter()
        .map(|record| (record.memory_id.as_str(), record))
        .collect();
    let mut neighbours: BTreeMap<ResourceId, Vec<(ResourceId, f64)>> = BTreeMap::new();
    for record in covered {
        let id = node_id(tenant, record.memory_id.as_str());
        let Some(embedding) = core.semantic_store.read().get_embedding(&id) else {
            continue;
        };
        let found = core.semantic_store.read().semantic_search_filtered(
            &embedding,
            NEIGHBOURS_PER_RECORD + 1,
            |candidate| candidate.starts_with(&prefix),
        );
        let near: Vec<(ResourceId, f64)> = found
            .into_iter()
            .filter_map(|(candidate, similarity)| {
                let memory_id = candidate.strip_prefix(&prefix)?;
                let other = by_id.get(memory_id)?;
                (other.memory_id != record.memory_id && other.tier == record.tier)
                    .then(|| (other.memory_id.clone(), f64::from(similarity)))
            })
            .filter(|(_, similarity)| *similarity >= merge_cosine)
            .collect();
        if !near.is_empty() {
            neighbours.insert(record.memory_id.clone(), near);
        }
    }
    let mut plan = kernel::plan_consolidation(
        covered,
        &neighbours,
        merge_cosine,
        knob_decimal(&kernel::IMPORTANCE_FLOOR),
    );
    plan.more = searched.len() > covered.len();
    plan
}

/// Domain of the manifest digest (MEDULLA-DECISION-ENGINE-R651.5).
const MANIFEST_DIGEST_DOMAIN: &str = "eg/memory-manifest/v1";
/// Domain of the recall plan digest (MEDULLA-DECISION-ENGINE-R651.5).
const RECALL_PLAN_DIGEST_DOMAIN: &str = "eg/memory-recall-plan/v1";

fn hex_digest(domain: &str, canonical: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(domain.as_bytes());
    hasher.update([0u8]);
    hasher.update(canonical);
    hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// SHA-256 over the canonical JSON of all exported records in order, 64 lowercase hex characters.
/// The records are taken one by one: the bytes are those of the whole JSON array.
struct ManifestDigest {
    hasher: Sha256,
    records: u32,
}

impl ManifestDigest {
    fn new() -> Self {
        let mut hasher = Sha256::new();
        hasher.update(MANIFEST_DIGEST_DOMAIN.as_bytes());
        hasher.update([0u8]);
        hasher.update(b"[");
        Self { hasher, records: 0 }
    }

    fn take(&mut self, record: &MemoryRecord) -> Result<(), String> {
        let canonical = serde_json::to_vec(record)
            .map_err(|error| refuse("INTERNAL", format!("manifest encoding: {error}")))?;
        if self.records > 0 {
            self.hasher.update(b",");
        }
        self.hasher.update(&canonical);
        self.records = self.records.saturating_add(1);
        Ok(())
    }

    fn finish(mut self) -> String {
        self.hasher.update(b"]");
        let digest = self.hasher.finalize();
        digest.iter().map(|byte| format!("{byte:02x}")).collect()
    }
}

/// SHA-256 over the canonical recall plan: the query, the filters, the scope
/// and the knob values the recall reads. `previous_manifest_digest` is a
/// comparison input, not part of the plan.
fn recall_plan_digest(
    request: &MemoryRecallRequest,
    keywords: &[String],
) -> Result<String, String> {
    let mut plan = serde_json::json!({
        "query_embedding": request.query_embedding,
        "keywords": keywords,
        "tiers": request.tiers,
        "scope": request.scope,
        "as_of_ms": request.as_of_ms,
        "budget": request.budget,
        "prime_session": request.prime_session,
        "include_plan": request.include_plan,
        "include_media": request.include_media,
        "document_set_ids": request.document_set_ids,
        "memory_scope": request.memory_scope.as_ref().map(|reference| reference.scope_id.as_str()),
        "knobs": {
            "memory.merge_cosine": knob_decimal(&kernel::MERGE_COSINE),
            "memory.memento_token_cap": knob_integer(&kernel::MEMENTO_TOKEN_CAP),
            "memory.importance_floor": knob_decimal(&kernel::IMPORTANCE_FLOOR),
            "memory.export_max_records": knob_integer(&kernel::EXPORT_MAX_RECORDS),
        },
    });
    if let Some(scope) = request.episode_scope {
        plan["episode_scope"] = serde_json::json!(scope);
    }
    let canonical = serde_json::to_vec(&plan)
        .map_err(|error| refuse("INTERNAL", format!("plan encoding: {error}")))?;
    Ok(hex_digest(RECALL_PLAN_DIGEST_DOMAIN, &canonical))
}

/// The drift of the caller's current manifest from the one the caller kept.
fn manifest_drift(
    core: &GraphCore,
    tenant: &str,
    previous: &str,
) -> Result<MemoryDriftReport, String> {
    let mut manifest = ManifestDigest::new();
    for record in each_exported(core, tenant) {
        manifest.take(&record)?;
    }
    let current = manifest.finish();
    Ok(MemoryDriftReport {
        cka_q16: None,
        psi_q16: None,
        drifted: current != previous,
        manifest_digest: current,
        previous_manifest_digest: previous.to_owned(),
    })
}

/// Every record an export holds, in export order.
fn each_exported<'a>(
    core: &'a GraphCore,
    tenant: &'a str,
) -> impl Iterator<Item = MemoryRecord> + 'a {
    each_memory(core, tenant, &EXPORT_TIERS)
        .map(|stored| stored.record)
        .filter(|record| !record.forgotten)
}

/// The place of `record` in the export, as a cursor: the number of its tier, then its id.
fn export_cursor(record: &MemoryRecord) -> String {
    let tier = EXPORT_TIERS.iter().position(|tier| *tier == record.tier);
    format!("{}:{}", tier.unwrap_or_default(), record.memory_id.as_str())
}

/// Answer one page of the export of `tenant`. The manifest speaks of the whole export, so it is
/// the same on every page as long as no record changed.
pub fn export(
    core: &GraphCore,
    tenant: &str,
    request: &MemoryExportRequest,
) -> Result<MemoryExportResult, String> {
    let (min, max) = knob_bounds(&kernel::EXPORT_MAX_RECORDS);
    let limit = request
        .limit
        .map_or(knob_integer(&kernel::EXPORT_MAX_RECORDS), i64::from)
        .clamp(min, max);
    let limit = usize::try_from(limit).unwrap_or(usize::MAX);
    let after = request.cursor.as_deref();
    if after.is_some_and(|cursor| !cursor.starts_with("0:") && !cursor.starts_with("1:")) {
        return Err(invalid("cursor is not the next_cursor of an export page"));
    }
    let mut manifest = ManifestDigest::new();
    let mut records: Vec<MemoryRecord> = Vec::new();
    let mut truncated = false;
    for record in each_exported(core, tenant) {
        manifest.take(&record)?;
        if after.is_some_and(|after| export_cursor(&record).as_str() <= after) {
            continue;
        }
        if records.len() < limit {
            records.push(record);
        } else {
            truncated = true;
        }
    }
    let next_cursor = records.last().filter(|_| truncated).map(export_cursor);
    Ok(MemoryExportResult {
        manifest: MemoryExportManifest {
            tiers: EXPORT_TIERS.to_vec(),
            record_count: manifest.records,
            manifest_digest: manifest.finish(),
            truncated,
        },
        records,
        next_cursor,
    })
}

/// The sessions the request's memory scope allows (MEDULLA-DECISION-ENGINE-R651.9); `None` when
/// the request names no scope. The caller's own view is every session its tenant's memory holds,
/// so the scope narrows that view and the tenant filter still decides what is stored there.
fn resolve_memory_scope(
    ctx: &GraphOpsContext<'_>,
    tenant: &str,
    request: &MemoryRecallRequest,
) -> Result<Option<BTreeSet<String>>, String> {
    let Some(reference) = &request.memory_scope else {
        return Ok(None);
    };
    let agent_id = ctx.read_authority.verified_actor()?.to_string();
    let visible: BTreeSet<String> = each_memory(ctx.core, tenant, &TIERS)
        .filter_map(|stored| {
            stored
                .record
                .session_id
                .map(|session| session.as_str().to_string())
        })
        .collect();
    super::participant_surface::resolve_scope_ref(
        ctx.raw_core,
        tenant,
        &agent_id,
        reference,
        &visible,
    )
    .map(Some)
}

/// Route the memory reads served from the graph.
pub async fn try_handle_memory_surface(
    ctx: GraphOpsContext<'_>,
    method: Method,
) -> ControlFlow<Response, Method> {
    if !matches!(
        method,
        Method::MemoryRecall { .. } | Method::MemoryExport { .. }
    ) {
        return ControlFlow::Continue(method);
    }
    let Some(tenant) = ctx
        .read_authority
        .carrier()
        .map(|carrier| carrier.tenant_scope().to_string())
    else {
        return ControlFlow::Break(Response::err(
            ctx.req_id,
            refuse("ACCESS_DENIED", "a memory read needs a verified tenant"),
        ));
    };
    let answer = match &method {
        Method::MemoryRecall { request } => {
            let now_ms = i64::try_from(authoritative_now_ms()).unwrap_or(i64::MAX);
            let documents =
                match medulla_h_graph_ops::graph_ops::assistant_profile::resolve_document_sets(
                    &ctx,
                    &request.document_set_ids,
                )
                .await
                {
                    Ok(allowed) => allowed,
                    Err(error) => return ControlFlow::Break(Response::err(ctx.req_id, error)),
                };
            let sessions = match resolve_memory_scope(&ctx, &tenant, request) {
                Ok(sessions) => sessions,
                Err(error) => return ControlFlow::Break(Response::err(ctx.req_id, error)),
            };
            let narrowing = Narrowing {
                documents,
                sessions,
            };
            recall(ctx.core, &tenant, now_ms, request, Some(&narrowing))
                .and_then(ResultPayload::of::<MemoryRecallResultKind>)
        }
        Method::MemoryExport { request } => {
            export(ctx.core, &tenant, request).and_then(ResultPayload::of::<MemoryExportResultKind>)
        }
        _ => unreachable!("only memory reads reach this arm"),
    };
    ControlFlow::Break(match answer {
        Ok(payload) => Response::ok(ctx.req_id, payload),
        Err(error) => Response::err(ctx.req_id, error),
    })
}
