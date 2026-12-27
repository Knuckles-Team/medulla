//! The `capability_designation` question family (MEDULLA-DECISION-ENGINE-R172.7).
//!
//! Which agents, tools or skills are best able to do a job. The model is
//! `medulla_decision_types::decision::capability_designation`. The family reads
//! the resident index (`medulla_decision_memory`), blends cosine, learned reward
//! and ontology prior (`medulla_decision_rank`), explains every choice with its
//! eligibility, and seals the typed answer in the decision record. `Decide` is
//! evaluate-only: it writes nothing.

use medulla_agent_types::agent_component::capability_descriptor::{
    project_closure, ClosureProjection, ClosureRequest, SchemaClosure,
};
use medulla_decision_memory::memory::capability_index::{Hit, IndexRefusal};
use medulla_decision_policy_types::decision::capability_designation::EntityKind;
use medulla_decision_rank::rank::capability_rank::{
    rank_capability_candidates, PoolEntry, RankPolicy,
};
use medulla_decision_statistical_types::decision::tool_set::ToolSet;
use medulla_decision_types::decision::statistical::outcome::FamilyAnswer;
use medulla_graph_core::graph::GraphView;
use medulla_h_decide_base::decide::family::DecisionFamily;
use medulla_h_decide_base::decide::stat_support::invalid_parameter;
use medulla_h_decide_runlog::decide::family::capability_designation_lo::executed;
use medulla_types::evidence_class::EvidenceClass;
use medulla_types_contract::contract::{BoundedVec, OpaqueId, ResourceId};
use medulla_types_contract::refusal_code::RefusalCode;
use std::collections::{BTreeMap, BTreeSet};
use {
    medulla_decision_policy_types::decision::capability_designation::compute_capability_eligibility,
    medulla_decision_policy_types::decision::capability_designation::CapabilityDesignation,
    medulla_decision_policy_types::decision::capability_designation::CapabilityIri,
    medulla_decision_policy_types::decision::capability_designation::CapabilityReward,
    medulla_decision_policy_types::decision::capability_designation::DesignatedCapability,
    medulla_decision_policy_types::decision::capability_designation::DesignationAsk,
    medulla_decision_policy_types::decision::capability_designation::DesignationKnobs,
    medulla_decision_policy_types::decision::capability_designation::PackOrigin,
    medulla_decision_policy_types::decision::capability_designation::SchemaProjection,
    medulla_decision_policy_types::decision::capability_designation::DESIGNATION_CAPABILITY_SCHEMA_UNAVAILABLE,
    medulla_decision_policy_types::decision::capability_designation::DESIGNATION_CLOSURE_TOO_LARGE,
    medulla_decision_policy_types::decision::capability_designation::DESIGNATION_DIM_MISMATCH,
    medulla_decision_policy_types::decision::capability_designation::DESIGNATION_EMBEDDING_VERSION_MISMATCH,
    medulla_decision_policy_types::decision::capability_designation::DESIGNATION_EMPTY_QUERY_VECTOR,
    medulla_decision_policy_types::decision::capability_designation::DESIGNATION_INDEX_CAPACITY_EXCEEDED,
    medulla_decision_policy_types::decision::capability_designation::DESIGNATION_MALFORMED_QUERY_VECTOR,
    medulla_decision_policy_types::decision::capability_designation::DESIGNATION_NO_CAPABLE_CANDIDATE,
    medulla_decision_policy_types::decision::capability_designation::DESIGNATION_NO_DESIGNATED_COMPONENT,
    medulla_decision_policy_types::decision::capability_designation::DESIGNATION_STALE_PACK_REVISION,
    medulla_decision_policy_types::decision::capability_designation::DESIGNATION_TOO_MANY_CANDIDATES,
    medulla_decision_policy_types::decision::capability_designation::DESIGNATION_TOO_MANY_REQUIRED_CAPABILITIES,
    medulla_decision_policy_types::decision::capability_designation::DESIGNATION_UNKNOWN_TARGET_CLASS,
    medulla_decision_policy_types::decision::capability_designation::KNOBS as DESIGNATION_KNOBS,
};
use {
    medulla_decision_statistical_types::decision::numeric::QuantScaleTag,
    medulla_decision_statistical_types::decision::numeric::QuantisedValue,
};
use {
    medulla_decision_statistical_types::decision::record::premise::PremiseClass,
    medulla_decision_statistical_types::decision::record::premise::PremiseProvenance,
    medulla_decision_statistical_types::decision::record::premise::PremiseRef,
    medulla_decision_statistical_types::decision::DecisionPolicy,
    medulla_decision_types::decision::record::AbstainReason,
    medulla_decision_types::decision::record::ResolutionKind,
};
use {
    medulla_decision_statistical_types::decision::statistical::question_kind::QuestionKind,
    medulla_decision_types::decision::statistical::DecideRequest,
    medulla_decision_types::decision::statistical::ScoredOption,
    medulla_decision_types::decision::statistical::StatisticalOutcome,
};
use {
    medulla_h_decide_base::decide::stat_designation::coded,
    medulla_h_decide_base::decide::stat_designation::question_of,
    medulla_h_decide_base::decide::stat_designation::DesignationRuntime,
};
use {
    medulla_h_decide_base::decide::stat_executor::Executed,
    medulla_h_decide_base::decide::stat_executor::ExecutionContext,
    medulla_h_decide_base::decide::stat_executor::FamilyExecuted,
};

/// The family of the `capability_designation` question kind.
pub struct CapabilityDesignationFamily;

fn abstained_with(code: RefusalCode, detail: String) -> Executed {
    executed(
        StatisticalOutcome::Abstained {
            reasons: BoundedVec::new(vec![AbstainReason::Family {
                family: QuestionKind::CapabilityDesignation,
                code,
                detail,
            }])
            .expect("one reason fits the bound"),
        },
        None,
    )
}

/// The registered code of an index refusal.
fn index_code(refusal: &IndexRefusal) -> RefusalCode {
    match refusal {
        IndexRefusal::EmbeddingVersionMismatch { .. } => DESIGNATION_EMBEDDING_VERSION_MISMATCH,
        IndexRefusal::DimMismatch { .. } => DESIGNATION_DIM_MISMATCH,
        IndexRefusal::CapacityExceeded { .. } => DESIGNATION_INDEX_CAPACITY_EXCEEDED,
        IndexRefusal::MalformedVector { .. } | IndexRefusal::InvalidRecord { .. } => {
            DESIGNATION_MALFORMED_QUERY_VECTOR
        }
        IndexRefusal::UnknownEntity { .. } => DESIGNATION_MALFORMED_QUERY_VECTOR,
    }
}

fn index_detail(refusal: &IndexRefusal) -> String {
    match refusal {
        IndexRefusal::EmbeddingVersionMismatch { expected, actual } => {
            format!(
                "the index is pinned to embedding version {expected}, the question offers {actual}"
            )
        }
        IndexRefusal::DimMismatch { expected, actual } => {
            format!("the index is pinned to dimension {expected}, the question offers {actual}")
        }
        IndexRefusal::CapacityExceeded { limit } => {
            format!("a visible shard holds its limit of {limit} records")
        }
        IndexRefusal::MalformedVector { detail } | IndexRefusal::InvalidRecord { detail } => {
            detail.clone()
        }
        IndexRefusal::UnknownEntity { entity_id } => {
            format!("unknown entity {}", entity_id.as_str())
        }
    }
}

/// The query vector as unit `f32`s, or the refusal naming what is wrong.
fn query_of(ask: &DesignationAsk) -> Result<Vec<f32>, String> {
    let vector = &ask.question.query_vector;
    if vector.dim == 0 || vector.f32le_b64.is_empty() {
        return Err(coded(
            DESIGNATION_EMPTY_QUERY_VECTOR,
            "the query vector holds no values",
        ));
    }
    let values = vector
        .decode()
        .map_err(|detail| coded(DESIGNATION_MALFORMED_QUERY_VECTOR, detail))?;
    if values.iter().any(|value| !value.is_finite()) {
        return Err(coded(
            DESIGNATION_MALFORMED_QUERY_VECTOR,
            "the query vector holds a value that is not finite",
        ));
    }
    let norm = values
        .iter()
        .map(|value| f64::from(*value) * f64::from(*value))
        .sum::<f64>()
        .sqrt();
    if norm == 0.0 {
        return Err(coded(
            DESIGNATION_EMPTY_QUERY_VECTOR,
            "the query vector has no direction: every value is zero",
        ));
    }
    Ok(values
        .iter()
        .map(|value| (f64::from(*value) / norm) as f32)
        .collect())
}

/// The task embedding after the active adapter, unit length again; the base
/// vector when no adapter is active, the adapter serves another width, or the
/// adapted vector has no direction (MEDULLA-DECISION-ENGINE-R172.13).
pub fn adapted_query(runtime: &DesignationRuntime, base: Vec<f32>) -> Vec<f32> {
    let Some(applied) = &runtime.adapter else {
        return base;
    };
    let Some(adapted) = applied.served.adapt(&base) else {
        return base;
    };
    let norm = adapted
        .iter()
        .map(|value| f64::from(*value) * f64::from(*value))
        .sum::<f64>()
        .sqrt();
    if !norm.is_finite() || norm == 0.0 {
        return base;
    }
    adapted
        .iter()
        .map(|value| (f64::from(*value) / norm) as f32)
        .collect()
}

/// The first required capability no visible record covers, sorted order.
fn first_uncovered(
    runtime: &DesignationRuntime,
    ask: &DesignationAsk,
    subtypes: &BTreeMap<String, BTreeSet<String>>,
) -> Option<String> {
    let snapshots = runtime.index.visible(&ask.question.tenant_id);
    ask.question
        .required_capabilities
        .iter()
        .find(|capability| {
            let one: BTreeSet<String> = BTreeSet::from([(*capability).clone()]);
            snapshots.iter().all(|snapshot| {
                snapshot
                    .filtered_pool(&one, &BTreeSet::new(), subtypes)
                    .is_empty()
            })
        })
        .cloned()
}

fn observation(epoch: u64) -> PremiseProvenance {
    PremiseProvenance::Observation {
        evaluation_id: format!("capability_index@{epoch}"),
    }
}

fn premise(
    subject: &str,
    fact: String,
    class: PremiseClass,
    provenance: PremiseProvenance,
) -> PremiseRef {
    PremiseRef {
        subject: subject.to_string(),
        fact,
        class,
        provenance,
        trust_tier: None,
    }
}

fn resource(value: &str) -> Result<ResourceId, String> {
    ResourceId::new(value).map_err(|detail| invalid_parameter(format!("{value}: {detail}")))
}

/// One closure per required capability, projected by
/// `medulla_agent_types::agent_component::capability_descriptor::project_closure`
/// (MEDULLA-DECISION-ENGINE-R650.2.3): the capability and every class below
/// it, sorted, at the schema digest the closure was derived at. A closure
/// larger than `designation.closure_max_members` refuses
/// `DESIGNATION_CLOSURE_TOO_LARGE`.
fn closures_of(
    ask: &DesignationAsk,
    question_id: &str,
    projection: &SchemaProjection,
    schema_digest: &str,
    max_members: usize,
) -> Result<Vec<ClosureProjection>, String> {
    if ask.question.required_capabilities.is_empty() {
        return Ok(Vec::new());
    }
    let request_id = resource(question_id)?;
    let schema =
        SchemaClosure::new(schema_digest, projection.edges()).map_err(invalid_parameter)?;
    ask.question
        .required_capabilities
        .iter()
        .map(|capability| {
            project_closure(
                &ClosureRequest {
                    tenant: ask.question.tenant_id.clone(),
                    request_id: request_id.clone(),
                    capability_id: resource(capability)?,
                    max_members,
                },
                &schema,
            )
            .map_err(|refused| {
                coded(
                    DESIGNATION_CLOSURE_TOO_LARGE,
                    format!(
                        "the closure of {} holds more than designation.closure_max_members {}",
                        refused.capability_id.as_str(),
                        refused.limit
                    ),
                )
            })
        })
        .collect()
}

/// The premises of one designation answer: one per designation (entity, cosine,
/// reward, prior, blended score, eligibility), one `knob:<name>=<value>` per
/// knob read, the index epoch, embedding version, schema digest and candidate
/// pool size, and one per subsumption path used (MEDULLA-DECISION-ENGINE-R172.9).
fn premises_of(
    answer: &CapabilityDesignation,
    policy: &DecisionPolicy,
    policy_digest: &str,
) -> Vec<PremiseRef> {
    let epoch = answer.index_epoch;
    let mut out = Vec::new();
    for designated in &answer.designations {
        out.push(premise(
            designated.entity_id.as_str(),
            format!(
                "designation:cosine={};reward={};prior={};score={};eligible={}",
                designated.cosine_q32,
                designated.reward_q32,
                designated.prior_q32,
                designated.score_q32,
                designated.eligibility.eligible
            ),
            PremiseClass::Observation,
            observation(epoch),
        ));
        // The descriptor each capability was served with, and the record
        // revision its reward was read at (MEDULLA-DECISION-ENGINE-R650.5).
        for descriptor in &designated.descriptors {
            out.push(premise(
                designated.entity_id.as_str(),
                format!(
                    "descriptor_version:{}={}",
                    descriptor.capability_id.as_str(),
                    descriptor.version
                ),
                PremiseClass::Observation,
                observation(epoch),
            ));
        }
        out.push(premise(
            designated.entity_id.as_str(),
            format!(
                "reward_revision:{}={}",
                designated.entity_id.as_str(),
                designated.record_revision
            ),
            PremiseClass::Observation,
            observation(epoch),
        ));
        if !designated.eligibility.target_paths.is_empty() {
            let paths: Vec<String> = designated
                .eligibility
                .target_paths
                .iter()
                .map(|path| path.join(">"))
                .collect();
            let (class, provenance, digest) = match &designated.pack {
                Some(pack) => (
                    PremiseClass::Claim,
                    PremiseProvenance::ConnectorPack {
                        connector: pack.connector.clone(),
                        binding_revision: pack.binding_revision,
                        pack_digest: pack.pack_digest.clone(),
                        entry_digest: pack.entry_digest.clone(),
                    },
                    pack.pack_digest.clone(),
                ),
                None => (PremiseClass::Observation, observation(epoch), String::new()),
            };
            out.push(premise(
                designated.entity_id.as_str(),
                format!(
                    "target_designation:component={};path={};pack_digest={digest};graph_revision={}",
                    designated.entity_id.as_str(),
                    paths.join("|"),
                    designated.record_revision
                ),
                class,
                provenance,
            ));
        }
        for path in &designated.eligibility.subsumption_paths {
            out.push(premise(
                designated.entity_id.as_str(),
                format!("subsumption:{}", path.join(">")),
                PremiseClass::Proof,
                PremiseProvenance::SchemaSource {
                    source_key: "composed".to_string(),
                    schema_digest: answer.schema_digest.clone(),
                },
            ));
        }
    }
    // The ontology each closure was classified under, and every closure member.
    let ontology_digests: std::collections::BTreeSet<&str> = answer
        .closures
        .iter()
        .map(|closure| closure.ontology_digest.as_str())
        .collect();
    for digest in ontology_digests {
        out.push(premise(
            "schema",
            format!("ontology_digest:{digest}"),
            PremiseClass::Definition,
            PremiseProvenance::SchemaSource {
                source_key: "composed".to_string(),
                schema_digest: digest.to_string(),
            },
        ));
    }
    for closure in &answer.closures {
        for member in &closure.members {
            out.push(premise(
                closure.capability_id.as_str(),
                format!("closure_member:{}", member.as_str()),
                PremiseClass::Proof,
                PremiseProvenance::SchemaSource {
                    source_key: "composed".to_string(),
                    schema_digest: closure.ontology_digest.clone(),
                },
            ));
        }
    }
    for spec in DESIGNATION_KNOBS {
        out.push(premise(
            "policy",
            format!("knob:{}={}", spec.name, policy.knob(spec).render()),
            PremiseClass::Definition,
            PremiseProvenance::Policy {
                policy_digest: policy_digest.to_string(),
            },
        ));
    }
    for fact in [
        format!("index_epoch={epoch}"),
        format!("embedding_version={}", answer.embedding_version),
        format!("candidate_pool_size={}", answer.candidate_pool_size),
        format!("capability_filtered={}", answer.capability_filtered),
    ] {
        out.push(premise(
            "capability_index",
            fact,
            PremiseClass::Observation,
            observation(epoch),
        ));
    }
    out.push(premise(
        "schema",
        format!("schema_digest={}", answer.schema_digest),
        PremiseClass::Definition,
        PremiseProvenance::SchemaSource {
            source_key: "composed".to_string(),
            schema_digest: answer.schema_digest.clone(),
        },
    ));
    out
}

/// Why a matched record comes from a stale pack revision: some visible record
/// of the same connector carries a newer binding revision
/// (MEDULLA-DECISION-ENGINE-R172.12.4).
fn stale_pack(
    runtime: &DesignationRuntime,
    tenant: &medulla_types_contract::contract::TenantId,
    matched: &[&Hit],
) -> Option<String> {
    let mut newest: BTreeMap<String, u64> = BTreeMap::new();
    for snapshot in runtime.index.visible(tenant) {
        let all = snapshot.filtered_pool(&BTreeSet::new(), &BTreeSet::new(), &BTreeMap::new());
        for slot in all {
            if let Some(pack) = snapshot.record_at(slot).and_then(|r| r.pack.as_ref()) {
                let seen = newest.entry(pack.connector.clone()).or_insert(0);
                *seen = (*seen).max(pack.binding_revision);
            }
        }
    }
    matched.iter().find_map(|hit| {
        let pack = hit.record.pack.as_ref()?;
        let latest = *newest.get(&pack.connector)?;
        (pack.binding_revision < latest).then(|| {
            format!(
                "component {} comes from revision {} of the {} pack, the index holds revision {latest}",
                hit.record.entity_id.as_str(),
                pack.binding_revision,
                pack.connector
            )
        })
    })
}

/// What one designation read concluded: the answer, or an abstention naming
/// its registered code (an abstention is not a request refusal).
pub(crate) enum Designated {
    Answer(CapabilityDesignation),
    Abstain(RefusalCode, String),
}

/// The descriptors a designated component carries: one per capability it
/// provides that its pack projection graph holds, sorted by capability id, each
/// with the reliability derived from the component's reward
/// (MEDULLA-DECISION-ENGINE-R650.3). A component with no pack origin carries none.
fn descriptors_of_entity(
    runtime: &DesignationRuntime,
    pack: Option<&PackOrigin>,
    capabilities: &BTreeSet<CapabilityIri>,
    reward_q32: i64,
) -> Vec<medulla_agent_types::agent_component::capability_descriptor::CapabilityDescriptor> {
    let Some(origin) = pack else {
        return Vec::new();
    };
    let mut found: Vec<_> = capabilities
        .iter()
        .filter_map(|iri| {
            runtime
                .descriptors
                .get(&(origin.connector.clone(), iri.as_str().to_string()))
        })
        .cloned()
        .map(|mut descriptor| {
            descriptor.reliability =
                medulla_agent_types::agent_component::capability_descriptor::derived_reliability(
                    Some(reward_q32),
                );
            descriptor
        })
        .collect();
    found.sort_by(|a, b| a.capability_id.as_str().cmp(b.capability_id.as_str()));
    found
}

/// Why a question ends without a candidate when no capability is to be named.
const NOTHING_VISIBLE: &str = "no visible candidate meets every required capability and policy tag";

/// The hits a question with this tool set may see: its tools, the other components of their packs
/// and what comes from no pack. A tool or a skill of another server takes no part, so it takes no
/// place among the best.
fn hits_within<'a>(hits: &'a [Hit], within: &ToolSet) -> Vec<&'a Hit> {
    let pack = |hit: &Hit| hit.record.pack.as_ref().map(|pack| pack.connector.clone());
    let named = |hit: &Hit| {
        let connector = pack(hit).unwrap_or_default();
        within.holds(hit.record.entity_id.as_str(), &connector)
    };
    let is_tool = |hit: &Hit| hit.record.entity_kind == EntityKind::Tool;
    let packs: BTreeSet<Option<String>> = hits
        .iter()
        .filter(|hit| is_tool(hit) && named(hit))
        .map(pack)
        .collect();
    hits.iter()
        .filter(|hit| match pack(hit) {
            _ if is_tool(hit) => named(hit),
            None => true,
            connector => named(hit) || packs.contains(&connector),
        })
        .collect()
}

/// Read one designation question from the resident index
/// (MEDULLA-DECISION-ENGINE-R172.7). `Err` is a typed refusal text; nothing is
/// written. The `load_set` family calls this once per required capability.
pub(crate) fn designate(
    ctx: &ExecutionContext,
    runtime: &DesignationRuntime,
    ask: &DesignationAsk,
    question_id: &str,
    policy: &DecisionPolicy,
) -> Result<Designated, String> {
    let question = &ask.question;
    let knobs = DesignationKnobs::from_policy(policy);
    if question.required_capabilities.len() > knobs.max_required_capabilities {
        return Err(coded(
            DESIGNATION_TOO_MANY_REQUIRED_CAPABILITIES,
            format!(
                "{} required capabilities, at most {} are allowed",
                question.required_capabilities.len(),
                knobs.max_required_capabilities
            ),
        ));
    }
    if usize::from(question.k) > knobs.max_k {
        return Err(coded(
            DESIGNATION_TOO_MANY_CANDIDATES,
            format!("k is {}, at most {} are allowed", question.k, knobs.max_k),
        ));
    }
    question.weights.validate().map_err(invalid_parameter)?;
    let query = adapted_query(runtime, query_of(ask)?);
    if !question.required_capabilities.is_empty() || !question.target_classes.is_empty() {
        if let Some(detail) = &runtime.schema_error {
            return Err(coded(DESIGNATION_CAPABILITY_SCHEMA_UNAVAILABLE, detail));
        }
        if runtime.schema_digest.is_empty() {
            return Err(coded(
                DESIGNATION_CAPABILITY_SCHEMA_UNAVAILABLE,
                "the schema closure has no digest",
            ));
        }
    }
    if let Some(unknown) = question
        .target_classes
        .iter()
        .find(|class| !runtime.projection.knows(class))
    {
        return Err(coded(
            DESIGNATION_UNKNOWN_TARGET_CLASS,
            format!("{unknown} is not a class of the composed schema"),
        ));
    }
    // The policy bounds the pool one question reads: a visible shard above
    // the policy's record limit refuses the whole question.
    if let Some(over) = runtime
        .index
        .visible(&question.tenant_id)
        .iter()
        .map(|snapshot| snapshot.live_count())
        .find(|live| *live > knobs.max_records_per_shard)
    {
        return Err(coded(
            DESIGNATION_INDEX_CAPACITY_EXCEEDED,
            format!(
                "a visible shard holds {over} records, above designation.max_records_per_shard {}",
                knobs.max_records_per_shard
            ),
        ));
    }
    let closures = closures_of(
        ask,
        question_id,
        &runtime.projection,
        &runtime.schema_digest,
        knobs.closure_max_members,
    )?;
    let subtypes: BTreeMap<String, BTreeSet<String>> = closures
        .iter()
        .map(|closure| {
            (
                closure.capability_id.as_str().to_string(),
                closure
                    .members
                    .iter()
                    .map(|member| member.as_str().to_string())
                    .collect(),
            )
        })
        .collect();
    let k = usize::from(question.k);
    let mut shortlist = k.max(knobs.oversample_factor.max(1) * k).max(1);
    let within =
        medulla_h_decide_base::decide::family::support::seen_of(&ask.tool_set(), ctx.reader);
    if !question.target_classes.is_empty() || !within.is_whole() {
        // Either filter applies before the cut to k: read every live record.
        let widest = runtime
            .index
            .visible(&question.tenant_id)
            .iter()
            .map(|snapshot| snapshot.live_count())
            .max()
            .unwrap_or(0);
        shortlist = shortlist.max(widest);
    }
    let read = runtime
        .index
        .read(
            &question.tenant_id,
            &question.query_vector.embedding_version,
            &query,
            &question.required_capabilities,
            &question.required_policy_tags,
            &subtypes,
            shortlist,
            knobs.flat_threshold,
        )
        .map_err(|refusal| coded(index_code(&refusal), index_detail(&refusal)))?;
    if k > 0 && read.capability_filtered == 0 {
        let first = first_uncovered(runtime, ask, &subtypes)
            .filter(|_| within.is_whole())
            .unwrap_or_else(|| NOTHING_VISIBLE.to_string());
        return Ok(Designated::Abstain(DESIGNATION_NO_CAPABLE_CANDIDATE, first));
    }
    let asked = hits_within(&read.hits, &within);
    if k > 0 && asked.is_empty() && !within.is_whole() {
        // The same words as when nobody has a tool for it: the answer does not tell that another
        // server has one.
        return Ok(Designated::Abstain(
            DESIGNATION_NO_CAPABLE_CANDIDATE,
            NOTHING_VISIBLE.to_string(),
        ));
    }
    // The sizes tell nothing of what lies outside the set either.
    let (pool_size, filtered) = if within.is_whole() {
        (read.candidate_pool_size, read.capability_filtered)
    } else {
        (asked.len() as _, asked.len() as _)
    };
    let matched: Vec<&Hit> = asked
        .into_iter()
        .filter(|hit| {
            question.target_classes.is_empty()
                || !runtime
                    .projection
                    .target_paths(&hit.record, &question.target_classes)
                    .is_empty()
        })
        .collect();
    if !question.target_classes.is_empty() {
        if matched.is_empty() {
            let target = question.target_classes.iter().next().cloned();
            return Ok(Designated::Abstain(
                DESIGNATION_NO_DESIGNATED_COMPONENT,
                format!(
                    "no visible component applies to or executes {}",
                    target.unwrap_or_default()
                ),
            ));
        }
        if let Some(detail) = stale_pack(runtime, &question.tenant_id, &matched) {
            return Err(coded(DESIGNATION_STALE_PACK_REVISION, detail));
        }
    }
    let rewards: BTreeMap<OpaqueId, CapabilityReward> = ctx
        .store
        .capability_rewards(ctx.tenant_id)?
        .into_iter()
        .map(|reward| (reward.entity_id.clone(), reward))
        .collect();
    let by_entity: BTreeMap<OpaqueId, &Hit> = matched
        .iter()
        .map(|hit| (hit.record.entity_id.clone(), *hit))
        .collect();
    let pool: Vec<PoolEntry> = matched
        .iter()
        .map(|hit| PoolEntry {
            entity_id: hit.record.entity_id.clone(),
            vector: hit.vector.clone(),
            ontology_type: hit.record.ontology_type.clone(),
            alternatives: hit.record.swappable_with.clone(),
        })
        .collect();
    // The rank recomputes each cosine from the question's query vector, so it
    // must read the ADAPTED query the index was searched with
    // (MEDULLA-DECISION-ENGINE-R172.13); without an adapter it is the base.
    let adapted_question;
    let rank_question = if runtime.adapter.is_some() {
        let mut adapted = question.clone();
        adapted.query_vector =
            medulla_decision_policy_types::decision::capability_designation::QueryVector::from_f32(
                &question.query_vector.embedding_version,
                &query,
            )
            .map_err(invalid_parameter)?;
        adapted_question = adapted;
        &adapted_question
    } else {
        question
    };
    let ranked =
        rank_capability_candidates(pool, rank_question, &rewards, &RankPolicy::from(&knobs));
    let designations: Vec<DesignatedCapability> = ranked
        .into_iter()
        .filter_map(|candidate| {
            let hit = by_entity.get(&candidate.entity_id)?;
            let mut eligibility =
                compute_capability_eligibility(&hit.record, question, &runtime.projection);
            eligibility.reward = candidate.reward_q32;
            Some(DesignatedCapability {
                entity_id: candidate.entity_id,
                score_q32: candidate.score_q32,
                cosine_q32: candidate.cosine_q32,
                reward_q32: candidate.reward_q32,
                prior_q32: candidate.prior_q32,
                ontology_type: candidate.ontology_type,
                capabilities: hit.record.capabilities.clone(),
                alternatives: candidate.alternatives,
                applies_to: hit.record.applies_to.clone(),
                executes: hit.record.executes.clone(),
                pack: hit.record.pack.clone(),
                descriptors: descriptors_of_entity(
                    runtime,
                    hit.record.pack.as_ref(),
                    &hit.record.capabilities,
                    candidate.reward_q32,
                ),
                record_revision: hit.record.record_revision,
                eligibility,
            })
        })
        .collect();
    let answer = CapabilityDesignation {
        designations,
        candidate_pool_size: pool_size,
        capability_filtered: filtered,
        index_epoch: read.index_epoch,
        embedding_version: read
            .embedding_version
            .clone()
            .unwrap_or_else(|| question.query_vector.embedding_version.clone()),
        schema_digest: runtime.schema_digest.clone(),
        closures,
    };
    Ok(Designated::Answer(answer))
}

/// Answer one designation question from the resident index
/// (MEDULLA-DECISION-ENGINE-R172.7). Every refusal is typed and writes nothing.
pub(crate) fn capability_designation_outcome(
    ctx: &ExecutionContext,
    request: &DecideRequest,
    policy: &DecisionPolicy,
) -> Result<Executed, String> {
    let ask = question_of(request)?;
    let runtime = ctx.designation.as_ref().ok_or_else(|| {
        coded(
            DESIGNATION_CAPABILITY_SCHEMA_UNAVAILABLE,
            "the designation index and schema closure were not read",
        )
    })?;
    let answer = match designate(ctx, runtime, ask, &request.question.question_id, policy)? {
        Designated::Answer(answer) => answer,
        Designated::Abstain(code, detail) => return Ok(abstained_with(code, detail)),
    };
    let policy_digest =
        medulla_decision_statistical_types::decision::digest::policy_part::policy_digest(policy);
    let mut premises = premises_of(&answer, policy, &policy_digest);
    // A designated skill that has an evaluation suite states its quality (MEDULLA-DECISION-ENGINE-R713.5).
    let prior = medulla_server_api_knob_config::knob_config::knobs().skill_quality_prior_runs;
    for designated in &answer.designations {
        let entity = designated.entity_id.as_str();
        if let Some(report) =
            crate::decide::stat_skill_eval::read_report(ctx.store, ctx.tenant_id, entity)?
        {
            let quality = medulla_decision_stats::decision::skill_telemetry::quality_ppm(
                report.pass_rate_ppm,
                report.case_count,
                prior,
            );
            premises.push(premise(
                entity,
                format!("skill:quality={quality}"),
                PremiseClass::Observation,
                observation(answer.index_epoch),
            ));
        }
    }
    if let Some(applied) = &runtime.adapter {
        premises.push(premise(
            "adapter",
            applied.fact(),
            PremiseClass::Observation,
            observation(answer.index_epoch),
        ));
    }
    let scores: Vec<ScoredOption> = answer
        .designations
        .iter()
        .map(|designated| ScoredOption {
            option_id: designated.entity_id.as_str().to_string(),
            score: QuantisedValue {
                scale: QuantScaleTag::Q32,
                value: designated.score_q32,
            },
            probability: None,
        })
        .collect();
    // MEDULLA-DECISION-ENGINE-R172.12.5: "Pack facts are claims: a designation
    // with such a premise seals with EvidenceClass::Claim." The answer decides
    // its own evidence class here — a designation carries such a premise when
    // it names target paths AND rests on a connector pack — and the record
    // stage seals the class the answer names ahead of the family hook.
    let evidence = if answer.designations.iter().any(|designated| {
        !designated.eligibility.target_paths.is_empty() && designated.pack.is_some()
    }) {
        EvidenceClass::Claim
    } else {
        EvidenceClass::Observation
    };
    Ok(executed(
        StatisticalOutcome::advisory(BoundedVec::new(scores).map_err(invalid_parameter)?, false),
        Some(FamilyExecuted {
            answer: Some(FamilyAnswer::CapabilityDesignation(Box::new(answer))),
            premises,
            resolution: None,
            evidence: Some(evidence),
        }),
    ))
}

impl DecisionFamily for CapabilityDesignationFamily {
    fn constraints(&self, request: &DecideRequest) -> Result<(), String> {
        question_of(request).map(|_| ())
    }

    fn conclude(
        &self,
        ctx: &ExecutionContext,
        request: &DecideRequest,
        policy: &DecisionPolicy,
        _graph_view: Option<&GraphView>,
    ) -> Option<Result<Executed, String>> {
        Some(capability_designation_outcome(ctx, request, policy))
    }

    /// A designation ranks committed index records. The answer decides its own
    /// evidence class when it is built (MEDULLA-DECISION-ENGINE-R172.12.5: a
    /// designation resting on a pack's facts seals with `EvidenceClass::Claim`,
    /// any other ranking seals with `EvidenceClass::Observation`), and the
    /// record stage seals the class the answer names ahead of this hook; the
    /// hook stays the conservative default for outcomes that carry no answer.
    fn evidence_class(&self, _outcome: &StatisticalOutcome) -> Option<EvidenceClass> {
        Some(EvidenceClass::Observation)
    }

    fn resolution_kind(&self, outcome: &StatisticalOutcome) -> Option<ResolutionKind> {
        match outcome {
            StatisticalOutcome::Abstained { .. } => Some(ResolutionKind::Abstention),
            _ => Some(ResolutionKind::Statistical),
        }
    }
}
