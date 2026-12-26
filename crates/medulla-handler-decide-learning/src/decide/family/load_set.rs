//! The `load_set` question family (MEDULLA-DECISION-ENGINE-R176.3).
//!
//! Which tools, skills and agents a job should have loaded. The family asks the
//! capability designation read of `capability_designation` once per required
//! capability and once over the whole job, merges the answers with
//! `merge_load_set` (bounded, ordered, pure), and seals the typed answer with
//! one premise per chosen component. `Decide` is evaluate-only: it writes
//! nothing, and every refusal is typed.

use std::collections::{BTreeMap, BTreeSet};

use medulla_decision_outcome_types::decision::load_set::{merge_load_set, LoadComponent};
use medulla_decision_run_types::decision::load_set_knobs::LoadSetKnobs;
use medulla_decision_run_types::decision::load_set_knobs::KNOBS as LOAD_SET_KNOBS;
use medulla_decision_types::decision::statistical::outcome::FamilyAnswer;
use medulla_graph_core::graph::GraphView;
use medulla_method_contract::contract::{BoundedVec, TenantId};
use medulla_types::evidence_class::EvidenceClass;
use {
    medulla_decision_policy_types::decision::capability_designation::CapabilityDesignationQuestion,
    medulla_decision_policy_types::decision::capability_designation::DesignatedCapability,
    medulla_decision_policy_types::decision::capability_designation::DesignationAsk,
    medulla_decision_policy_types::decision::capability_designation::DesignationKnobs,
    medulla_decision_policy_types::decision::capability_designation::DesignationWeights,
    medulla_decision_policy_types::decision::capability_designation::EntityKind,
    medulla_decision_policy_types::decision::capability_designation::PackOrigin,
    medulla_decision_policy_types::decision::capability_designation::QueryVector,
    medulla_decision_policy_types::decision::capability_designation::DESIGNATION_CAPABILITY_SCHEMA_UNAVAILABLE,
    medulla_decision_policy_types::decision::capability_designation::MAX_DESIGNATIONS,
    medulla_decision_policy_types::decision::capability_designation::Q32_ONE,
};
use {
    medulla_decision_policy_types::decision::load_set::LoadSetAnswer,
    medulla_decision_policy_types::decision::load_set::LoadSetQuestion,
    medulla_decision_policy_types::decision::load_set::LOAD_SET_NO_DESIGNATED_COMPONENT,
    medulla_decision_policy_types::decision::load_set::LOAD_SET_STALE_PACK_REVISION,
};
use {
    medulla_decision_statistical_types::decision::numeric::QuantScaleTag,
    medulla_decision_statistical_types::decision::numeric::QuantisedValue,
};
use {
    medulla_decision_statistical_types::decision::promotion_tier::TieredSkill,
    medulla_decision_statistical_types::decision::promotion_tier::ALWAYS_ON_CAPABILITIES,
    medulla_decision_statistical_types::decision::promotion_tier::ALWAYS_ON_TOOL_REMOVED,
    medulla_decision_statistical_types::decision::promotion_tier::PERSONA_UNKNOWN,
    medulla_decision_statistical_types::decision::promotion_tier::PREMISE_ALWAYS_ON,
    medulla_decision_statistical_types::decision::promotion_tier::PREMISE_PERSONA,
    medulla_decision_statistical_types::decision::promotion_tier::TIER_REVIEW_MISSING,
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

use medulla_handler_decide_ladder::decide::stat_load_set::question_of;
use medulla_handler_decide_ladder::decide::stat_support::invalid_parameter;
use {
    medulla_handler_decide_ladder::decide::stat_designation::coded,
    medulla_handler_decide_ladder::decide::stat_designation::DesignationRuntime,
};
use {
    medulla_handler_decide_ladder::decide::stat_executor::Executed,
    medulla_handler_decide_ladder::decide::stat_executor::ExecutionContext,
    medulla_handler_decide_ladder::decide::stat_executor::FamilyExecuted,
};

use medulla_handler_decide_ladder::decide::family::DecisionFamily;
use {
    crate::decide::family::capability_designation::designate,
    crate::decide::family::capability_designation::Designated,
    medulla_handler_decide_admission::decide::family::capability_designation_lo::executed,
};

/// The family of the `load_set` question kind.
pub struct LoadSetFamily;

fn tenant_of(request: &DecideRequest) -> Result<TenantId, String> {
    TenantId::new(request.tenant_id.as_str())
        .map_err(|detail| invalid_parameter(format!("tenant: {detail}")))
}

fn abstained(code: medulla_method_contract::refusal_code::RefusalCode, detail: String) -> Executed {
    executed(
        StatisticalOutcome::Abstained {
            reasons: BoundedVec::new(vec![AbstainReason::Family {
                family: QuestionKind::LoadSet,
                code,
                detail,
            }])
            .expect("one reason fits the bound"),
        },
        None,
    )
}

/// The designation question one read of the load set asks.
fn ask_of(
    question: &LoadSetQuestion,
    tenant: &TenantId,
    capability: Option<&str>,
    k: usize,
    reward_weight_q32: i64,
) -> Result<DesignationAsk, String> {
    let k = u8::try_from(k.clamp(1, usize::from(MAX_DESIGNATIONS)))
        .map_err(|_| invalid_parameter("k exceeds the designation bound"))?;
    Ok(DesignationAsk {
        question: CapabilityDesignationQuestion {
            tenant_id: tenant.clone(),
            query_vector: QueryVector::from_f32(
                &question.embedding_version,
                &question.job_embedding,
            )
            .map_err(|detail| invalid_parameter(format!("job_embedding: {detail}")))?,
            required_capabilities: capability.into_iter().map(str::to_string).collect(),
            required_policy_tags: BTreeSet::new(),
            k,
            weights: DesignationWeights {
                cosine_q32: Q32_ONE,
                reward_q32: reward_weight_q32,
                prior_q32: 0,
            },
            ontology_prior: None,
            target_classes: BTreeSet::new(),
        },
        graph: question.graph.clone(),
        servers: question.servers.clone(),
        tools: question.tools.clone(),
    })
}

/// The merge's view of one designation: the record's kind comes from the
/// resident index, never from a field of the sealed designation layout.
fn components_of(
    runtime: &DesignationRuntime,
    tenant: &TenantId,
    designations: &[DesignatedCapability],
    packs: &mut BTreeMap<String, PackOrigin>,
) -> Vec<LoadComponent> {
    let snapshots = runtime.index.visible(tenant);
    designations
        .iter()
        .map(|designated| {
            let kind = snapshots
                .iter()
                .find_map(|snapshot| snapshot.record(&designated.entity_id))
                .map(|record| record.entity_kind)
                .unwrap_or(EntityKind::Tool);
            if let Some(pack) = &designated.pack {
                packs.insert(designated.entity_id.as_str().to_string(), pack.clone());
            }
            LoadComponent {
                id: designated.entity_id.as_str().to_string(),
                kind,
                score_q32: designated.score_q32,
                capabilities: designated.capabilities.clone(),
                pack: designated
                    .pack
                    .as_ref()
                    .map(|pack| pack.connector.clone())
                    .unwrap_or_default(),
            }
        })
        .collect()
}

/// The job-text tokens the load set matches a tool against (MEDULLA-CQ-ORCH-
/// R009.5/R009.6): lowercased runs of two or more alphanumerics.
fn job_text_tokens(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|token| token.chars().count() >= 2)
        .map(|token| token.to_lowercase())
        .collect()
}

/// How many job-text tokens the component's own text -- its id and its
/// capabilities -- holds, exactly.
fn job_text_relevance(job_tokens: &[String], component: &LoadComponent) -> usize {
    let mut tokens: BTreeSet<String> = BTreeSet::new();
    for text in std::iter::once(component.id.as_str())
        .chain(component.capabilities.iter().map(String::as_str))
    {
        tokens.extend(job_text_tokens(text));
    }
    job_tokens
        .iter()
        .filter(|token| tokens.contains(*token))
        .count()
}

/// A chosen component that comes from a pack revision older than the newest
/// one the index holds for the same connector.
fn stale_pack(
    runtime: &DesignationRuntime,
    tenant: &TenantId,
    chosen: &[LoadComponent],
    packs: &BTreeMap<String, PackOrigin>,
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
    chosen.iter().find_map(|component| {
        let pack = packs.get(&component.id)?;
        let latest = *newest.get(&pack.connector)?;
        (pack.binding_revision < latest).then(|| {
            format!(
                "component {} comes from revision {} of the {} pack, the index holds revision {latest}",
                component.id, pack.binding_revision, pack.connector
            )
        })
    })
}

fn premises_of(
    question: &LoadSetQuestion,
    chosen: &[LoadComponent],
    packs: &BTreeMap<String, PackOrigin>,
    excluded: usize,
    graph_revision: u64,
    policy: &DecisionPolicy,
) -> Vec<PremiseRef> {
    let mut out = Vec::new();
    let required: BTreeSet<&String> = question.required_capabilities.iter().collect();
    for component in chosen {
        let held: Vec<&String> = component
            .capabilities
            .iter()
            .filter(|capability| required.contains(capability))
            .collect();
        let named: Vec<&String> = if held.is_empty() {
            component.capabilities.iter().collect()
        } else {
            held
        };
        let capability = named
            .iter()
            .map(|capability| capability.as_str())
            .collect::<Vec<_>>()
            .join(",");
        let (class, provenance) = match packs.get(&component.id) {
            Some(pack) => (
                PremiseClass::Claim,
                PremiseProvenance::ConnectorPack {
                    connector: pack.connector.clone(),
                    binding_revision: pack.binding_revision,
                    pack_digest: pack.pack_digest.clone(),
                    entry_digest: pack.entry_digest.clone(),
                },
            ),
            None => (
                PremiseClass::Observation,
                PremiseProvenance::Observation {
                    evaluation_id: format!("graph@{graph_revision}"),
                },
            ),
        };
        out.push(PremiseRef {
            subject: component.id.clone(),
            fact: format!(
                "load_set:component={}/{capability}/{}",
                component.id, component.score_q32
            ),
            class,
            provenance,
            trust_tier: None,
        });
    }
    let observation = || PremiseProvenance::Observation {
        evaluation_id: format!("graph@{graph_revision}"),
    };
    out.push(PremiseRef {
        subject: "graph".to_string(),
        fact: format!("load_set:graph_revision={graph_revision}"),
        class: PremiseClass::Observation,
        provenance: observation(),
        trust_tier: None,
    });
    out.push(PremiseRef {
        subject: "load_set".to_string(),
        fact: format!("load_set:excluded={excluded}"),
        class: PremiseClass::Observation,
        provenance: observation(),
        trust_tier: None,
    });
    let policy_digest =
        medulla_decision_statistical_types::decision::digest::policy_part::policy_digest(policy);
    for spec in LOAD_SET_KNOBS {
        out.push(PremiseRef {
            subject: "policy".to_string(),
            fact: format!("knob:{}={}", spec.name, policy.knob(spec).render()),
            class: PremiseClass::Definition,
            provenance: PremiseProvenance::Policy {
                policy_digest: policy_digest.clone(),
            },
            trust_tier: None,
        });
    }
    out
}

/// The always-on skills, then the persona set, each with the tier it holds, within `max_tools`
/// (MEDULLA-DECISION-ENGINE-R714.3, R714.4). A persona the graph lacks refuses `PERSONA_UNKNOWN`;
/// a persona skill with no tier refuses `TIER_REVIEW_MISSING`. The premises `tier:always_on=<n>/<max>`
/// and `persona:<id>` are appended to `premises`.
fn tiered_skills(
    ctx: &ExecutionContext,
    question: &LoadSetQuestion,
    read: &medulla_handler_decide_ladder::decide::stat_load_set::LoadSetRead,
    premises: &mut Vec<PremiseRef>,
) -> Result<Vec<TieredSkill>, String> {
    use {
        medulla_handler_decide_ladder::decide::stat_skill_tier::always_on_set,
        medulla_handler_decide_ladder::decide::stat_skill_tier::read_tiers,
    };
    let tiers = read_tiers(ctx.store, ctx.tenant_id)?;
    let mut entries: Vec<TieredSkill> = always_on_set(&tiers)
        .into_iter()
        .map(|skill_ref| TieredSkill {
            tier: tiers.get(&skill_ref).copied(),
            skill_ref,
        })
        .collect();
    let always_on = entries.len();
    let observation = || PremiseProvenance::Observation {
        evaluation_id: format!("graph@{}", read.graph_revision),
    };
    if let Some(persona) = &question.persona {
        let included = read.personas.get(persona).ok_or_else(|| {
            coded(
                PERSONA_UNKNOWN,
                format!("the graph holds no persona {persona}"),
            )
        })?;
        for skill_ref in included {
            let Some(tier) = tiers.get(skill_ref).copied() else {
                return Err(coded(
                    TIER_REVIEW_MISSING,
                    format!("persona {persona} includes {skill_ref}, which holds no tier"),
                ));
            };
            if !entries.iter().any(|entry| &entry.skill_ref == skill_ref) {
                entries.push(TieredSkill {
                    skill_ref: skill_ref.clone(),
                    tier: Some(tier),
                });
            }
        }
        premises.push(PremiseRef {
            subject: persona.clone(),
            fact: format!("{PREMISE_PERSONA}{persona}"),
            class: PremiseClass::Observation,
            provenance: observation(),
            trust_tier: None,
        });
    }
    entries.truncate(usize::from(question.max_tools));
    premises.push(PremiseRef {
        subject: "load_set".to_string(),
        fact: format!(
            "{PREMISE_ALWAYS_ON}{always_on}/{}",
            medulla_server_request_context::knob_config::knobs().skills_always_on_max
        ),
        class: PremiseClass::Observation,
        provenance: observation(),
        trust_tier: None,
    });
    Ok(entries)
}

/// Answer one load-set question (MEDULLA-DECISION-ENGINE-R176.3 to R176.5).
pub(crate) fn load_set_outcome(
    ctx: &ExecutionContext,
    request: &DecideRequest,
    policy: &DecisionPolicy,
) -> Result<Executed, String> {
    let question = question_of(request)?;
    let tenant = tenant_of(request)?;
    let runtime = ctx.designation.as_ref().ok_or_else(|| {
        coded(
            DESIGNATION_CAPABILITY_SCHEMA_UNAVAILABLE,
            "the designation index, schema closure and agents were not read",
        )
    })?;
    let read = runtime.load_set.as_ref().ok_or_else(|| {
        coded(
            DESIGNATION_CAPABILITY_SCHEMA_UNAVAILABLE,
            "the agents of the load-set graph were not read",
        )
    })?;
    let required: Vec<&String> = {
        let mut seen = BTreeSet::new();
        question
            .required_capabilities
            .iter()
            .filter(|capability| seen.insert(capability.as_str()))
            .collect()
    };
    // A tenant policy never removes an always-on capability (MEDULLA-DECISION-ENGINE-R715.1).
    if let Some(removed) = question
        .removed_capabilities
        .iter()
        .find(|capability| ALWAYS_ON_CAPABILITIES.contains(&capability.as_str()))
    {
        return Err(coded(
            ALWAYS_ON_TOOL_REMOVED,
            format!("a tenant policy removes the always-on capability {removed}"),
        ));
    }
    if question.job_text.trim().is_empty() && required.is_empty() {
        return Err(invalid_parameter(
            "a load set needs job text or a required capability",
        ));
    }
    if required.len() > usize::from(question.max_tools) {
        return Err(invalid_parameter(format!(
            "{} required capabilities exceed max_tools {}",
            required.len(),
            question.max_tools
        )));
    }
    if question.job_embedding.is_empty() || question.embedding_version.is_empty() {
        return Err(invalid_parameter(
            "a load set ranks by the job embedding: job_embedding and embedding_version are required",
        ));
    }
    let knobs = LoadSetKnobs::from_policy(policy);
    let designation_knobs = DesignationKnobs::from_policy(policy);
    let question_id = &request.question.question_id;
    let mut packs: BTreeMap<String, PackOrigin> = BTreeMap::new();
    let mut per_capability: Vec<Vec<LoadComponent>> = Vec::new();
    for capability in &required {
        let ask = ask_of(
            question,
            &tenant,
            Some(capability.as_str()),
            knobs.per_capability_k,
            designation_knobs.reward_weight_q32,
        )?;
        match designate(ctx, runtime, &ask, question_id, policy)? {
            Designated::Answer(answer) => per_capability.push(components_of(
                runtime,
                &tenant,
                &answer.designations,
                &mut packs,
            )),
            Designated::Abstain(_, detail) => {
                // The answer never hides an abstention inside a partial set.
                return Ok(abstained(
                    LOAD_SET_NO_DESIGNATED_COMPONENT,
                    format!("no designated component for capability {capability}: {detail}"),
                ));
            }
        }
    }
    let ask = ask_of(
        question,
        &tenant,
        None,
        usize::from(question.max_tools),
        designation_knobs.reward_weight_q32,
    )?;
    let overall = match designate(ctx, runtime, &ask, question_id, policy)? {
        Designated::Answer(answer) => {
            let mut components = components_of(runtime, &tenant, &answer.designations, &mut packs);
            // MEDULLA-CQ-ORCH-R009.5/R009.6: the load set answers the job text,
            // not the embedding alone. When the job text names a tool's own text
            // (its id or a capability it provides), tools that hold no job-text
            // token drop out of the overall fill -- an unrelated mail tool does
            // not answer "list docker containers", and the matching container
            // tool leads. At least one tool must match for the fill to narrow;
            // a job text no tool names leaves the ranking untouched. Required
            // capabilities and non-tool components are untouched: a named
            // requirement is answered by its designation, and the merge ranks
            // what stays.
            let job_tokens = job_text_tokens(question.job_text.trim());
            if !job_tokens.is_empty() {
                let job_tool = |component: &LoadComponent| {
                    component.kind == EntityKind::Tool
                        && job_text_relevance(&job_tokens, component) > 0
                };
                if components.iter().any(&job_tool) {
                    components.retain(|component| {
                        component.kind != EntityKind::Tool || job_tool(component)
                    });
                }
            }
            components
        }
        Designated::Abstain(_, detail) => {
            if required.is_empty() {
                return Ok(abstained(
                    LOAD_SET_NO_DESIGNATED_COMPONENT,
                    format!("no component is designated for the job: {detail}"),
                ));
            }
            Vec::new()
        }
    };
    let merge = merge_load_set(&per_capability, &overall, &read.agents, question, &knobs);
    if let Some(detail) = stale_pack(runtime, &tenant, &merge.tools, &packs) {
        return Err(coded(LOAD_SET_STALE_PACK_REVISION, detail));
    }
    let mut premises = premises_of(
        question,
        &merge.tools,
        &packs,
        merge.excluded,
        read.graph_revision,
        policy,
    );
    let tiered = tiered_skills(ctx, question, read, &mut premises)?;
    let mut scores: Vec<ScoredOption> = merge
        .tools
        .iter()
        .map(|tool| ScoredOption {
            option_id: tool.id.clone(),
            score: QuantisedValue {
                scale: QuantScaleTag::Q32,
                value: tool.score_q32,
            },
            probability: None,
        })
        .collect();
    // The always-on capabilities follow the ranked list, outside `max_tools`.
    let mut tools: Vec<String> = merge.tools.iter().map(|tool| tool.id.clone()).collect();
    for capability in ALWAYS_ON_CAPABILITIES {
        if !tools.iter().any(|tool| tool == capability) {
            tools.push(capability.to_string());
            scores.push(ScoredOption {
                option_id: capability.to_string(),
                score: QuantisedValue {
                    scale: QuantScaleTag::Q32,
                    value: Q32_ONE,
                },
                probability: None,
            });
            // R176.5: the sealed record carries one component premise per entry
            // of the answer's tools list, so the always-on capabilities (R715.1)
            // carry one too. They come from no pack, so -- like a component with
            // no pack origin -- their premise is an Observation of the graph
            // revision.
            premises.push(PremiseRef {
                subject: capability.to_string(),
                fact: format!("load_set:component={capability}/{capability}/{Q32_ONE}"),
                class: PremiseClass::Observation,
                provenance: PremiseProvenance::Observation {
                    evaluation_id: format!("graph@{}", read.graph_revision),
                },
                trust_tier: None,
            });
        }
    }
    let mut skills: Vec<String> = tiered.iter().map(|entry| entry.skill_ref.clone()).collect();
    for skill in merge.skills {
        if !skills.contains(&skill) {
            skills.push(skill);
        }
    }
    skills.truncate(knobs.max_skills.max(tiered.len()));
    let answer = LoadSetAnswer {
        tools,
        skills,
        tiered_skills: tiered,
        agents: merge.agents,
        graph_revision: read.graph_revision,
        premises: premises.clone(),
    };
    Ok(executed(
        StatisticalOutcome::advisory(BoundedVec::new(scores).map_err(invalid_parameter)?, false),
        Some(FamilyExecuted {
            answer: Some(FamilyAnswer::LoadSet(Box::new(answer))),
            premises,
            resolution: None,
            evidence: None,
        }),
    ))
}

impl DecisionFamily for LoadSetFamily {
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
        Some(load_set_outcome(ctx, request, policy))
    }

    /// Pack facts enter as claims of their connector.
    fn evidence_class(&self, _outcome: &StatisticalOutcome) -> Option<EvidenceClass> {
        Some(EvidenceClass::Claim)
    }

    fn resolution_kind(&self, outcome: &StatisticalOutcome) -> Option<ResolutionKind> {
        match outcome {
            StatisticalOutcome::Abstained { .. } => Some(ResolutionKind::Abstention),
            _ => Some(ResolutionKind::Optimization),
        }
    }
}
