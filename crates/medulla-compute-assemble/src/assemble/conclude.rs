//! Running the ladder and turning its result into a record's conclusion.

use medulla_agent_types::agent_component::ComponentDependency;
use medulla_agent_types::agent_library::AgentLibraryEntryDraft;
use medulla_agent_types_agent_graph::agent_graph::AgentGraphDraft;
use medulla_decision_outcome_types::{
    decision::derivation::coverage_derivation, decision::derivation::required_capabilities,
    decision::derivation::weakest, decision::derivation::RequiredCapability,
};
use medulla_decision_policy_types::solve::ModelSpec;
use medulla_decision_types::decision::request::effective_solver_budget;
use medulla_types::evidence_class::EvidenceClass;
use medulla_types_contract::contract::BoundedVec;
use {
    medulla_decision_statistical_types::decision::record::premise::CoverageDerivation,
    medulla_decision_statistical_types::decision::record::premise::Elimination,
    medulla_decision_statistical_types::decision::record::premise::PremiseRef,
    medulla_decision_statistical_types::decision::record::premise::Violation,
    medulla_decision_statistical_types::decision::DecisionErrorCode,
    medulla_decision_statistical_types::decision::UnknownCostRule,
    medulla_decision_statistical_types::decision::MAX_ASSEMBLY_REQUIRED_CAPABILITIES,
    medulla_decision_types::decision::record::AbstainReason,
    medulla_decision_types::decision::record::CandidateFacts,
    medulla_decision_types::decision::record::DecisionInputs,
    medulla_decision_types::decision::record::DecisionOutcome,
    medulla_decision_types::decision::record::ResolutionKind,
    medulla_decision_types::decision::record::SlotAssignment,
    medulla_decision_types::decision::record::TemplateFacts,
    medulla_decision_types::decision::record::UniquenessProof,
    medulla_decision_types::decision::record::WhyNot,
};

use super::admit_topology;
use super::eliminate::Screened;
use super::model::Building;
use super::search::{search, Answer, SolveContext};
use super::topology::{self, Posed, Question};
use super::{agent, eliminate, facts, model, template, uniqueness, why_not, AssembleError};
use medulla_decision_policy::solve::Verdict;

/// Every record field the decision function computes.
pub struct Decided {
    pub resolution_kind: ResolutionKind,
    pub evidence_class: EvidenceClass,
    pub premises: Vec<PremiseRef>,
    pub eliminated: Vec<Elimination>,
    pub derivations: Vec<CoverageDerivation>,
    pub outcome: DecisionOutcome,
    pub why_not: Vec<WhyNot>,
    pub model: Option<ModelSpec>,
    pub agents: Vec<AgentLibraryEntryDraft>,
    pub graph: Option<AgentGraphDraft>,
    pub uniqueness: Vec<UniquenessProof>,
}

/// Whether a verified certificate supports a `Solved` outcome.
pub(super) fn verdict_supports_solved(verdict: &Verdict) -> bool {
    match verdict {
        Verdict::ProvenOptimal { .. }
        | Verdict::ProvenGap { .. }
        | Verdict::OptimalityRequiresReplay { .. } => true,
        Verdict::ProvenInfeasible { .. }
        | Verdict::InfeasibilityRequiresReplay
        | Verdict::Unresolved { .. } => false,
    }
}

/// What every assembly over one input set shares, template or not.
pub struct Ladder<'a> {
    pub inputs: &'a DecisionInputs,
    pub required: Vec<RequiredCapability>,
    pub screened: Screened,
    pub currency: Option<String>,
}

/// Decide, then add what the request's own constraints contribute to the
/// record: the profile premise (and its attribution of an uncoverable
/// capability) and the coding-agent claims. A claim premise weakens the
/// evidence class to the weakest premise, like every other premise.
pub(super) fn decide(inputs: &DecisionInputs) -> Result<Decided, AssembleError> {
    let mut decided = decide_core(inputs)?;
    super::profile::attribute(inputs, &mut decided);
    let mut added: Vec<PremiseRef> = super::profile::premise(inputs).into_iter().collect();
    added.extend(super::coding_agent::premises(inputs));
    let solved = matches!(decided.outcome, DecisionOutcome::Solved { .. });
    if solved {
        added.extend(super::primitive::premises(inputs));
    }
    added.extend(super::prompt::premises(inputs, solved));
    // `EvidenceClass` orders strongest first, so the weaker of two is the larger.
    decided.evidence_class = decided
        .evidence_class
        .max(weakest(added.iter().map(|premise| premise.class)));
    decided.premises.extend(added);
    Ok(decided)
}

fn decide_core(inputs: &DecisionInputs) -> Result<Decided, AssembleError> {
    match prepare(inputs)? {
        Prepared::Done(decided) => Ok(*decided),
        Prepared::Ready(ladder) => match inputs.templates.is_empty() {
            true => decide_one(&ladder, None),
            false => template::enumerate(&ladder),
        },
    }
}

/// The ladder's steps 1b and 2: either a decision reached before any search, or
/// the ladder the search runs over.
pub(super) enum Prepared<'a> {
    Done(Box<Decided>),
    Ready(Ladder<'a>),
}

pub(super) fn prepare(inputs: &DecisionInputs) -> Result<Prepared<'_>, AssembleError> {
    let budget = inputs.request.requirements.constraints.cost_budget.as_ref();
    let currency = facts::objective_currency(
        inputs.candidates.as_slice(),
        budget.map(|budget| budget.currency.as_str()),
    );
    let screened = eliminate::screen(inputs, currency.as_deref());
    if let Some(refused) = super::primitive::screen_request(inputs)? {
        let mut eliminated = screened.eliminated;
        eliminated.extend(refused.eliminated);
        return Ok(Prepared::Done(Box::new(abstained(
            &[],
            eliminated,
            refused.reasons,
        ))));
    }
    if let Some(reasons) = super::coding_agent::refusals(inputs)? {
        return Ok(Prepared::Done(Box::new(abstained(
            &[],
            screened.eliminated,
            reasons,
        ))));
    }
    let required = match required_capabilities(
        &inputs.request.requirements,
        inputs.steps.as_slice(),
        &inputs.ontology_digest,
    ) {
        Ok(required) => required,
        Err(reasons) => {
            return Ok(Prepared::Done(Box::new(abstained(
                &[],
                screened.eliminated,
                reasons,
            ))))
        }
    };
    if required.len() > MAX_ASSEMBLY_REQUIRED_CAPABILITIES {
        return Err(AssembleError::new(
            DecisionErrorCode::RecordTooLarge,
            format!("more than {MAX_ASSEMBLY_REQUIRED_CAPABILITIES} required capabilities"),
        ));
    }
    if let Some(reasons) = pinned_ineligible(inputs, &screened.eliminated) {
        return Ok(Prepared::Done(Box::new(abstained(
            &required,
            screened.eliminated,
            reasons,
        ))));
    }
    if inputs.policy.unknown_cost == UnknownCostRule::ExcludeWhenStrict {
        if let Some((component_id, field)) =
            super::objective::first_unknown_size_or_cost(inputs, &screened.legal)
        {
            let reason = AbstainReason::UnknownFact {
                component_id,
                field: field.to_string(),
            };
            return Ok(Prepared::Done(Box::new(abstained(
                &required,
                screened.eliminated,
                vec![reason],
            ))));
        }
    }
    let ladder = Ladder {
        inputs,
        required,
        screened,
        currency,
    };
    Ok(Prepared::Ready(ladder))
}

/// Decide over one topology: the one-agent graph, or one template.
pub fn decide_one(
    ladder: &Ladder<'_>,
    template: Option<&TemplateFacts>,
) -> Result<Decided, AssembleError> {
    let inputs = ladder.inputs;
    let eliminated = ladder.screened.eliminated.clone();
    let question = match topology::pose(inputs, template) {
        Posed::Plain => None,
        Posed::Ask(question) => Some(question),
        Posed::Refused(reasons) => return Ok(abstained(&ladder.required, eliminated, reasons)),
    };
    let built = match build(ladder, template, question.as_deref())? {
        Building::Ready(built) => built,
        Building::Abstain(reasons) => return Ok(abstained(&ladder.required, eliminated, reasons)),
    };
    let context = SolveContext::new(inputs, built, template)?;
    let validator = |chosen: &[(usize, &CandidateFacts)]| {
        agent::drafts(inputs, &context.inputs_digest, template, chosen)
    };
    let question = question.as_deref();
    match search(&context, &validator)? {
        Ok(answer) => {
            let uniqueness = if template.is_none() && question.is_none() {
                uniqueness::unique_selection(ladder, &context, &answer)
            } else {
                uniqueness::Proofs::default()
            };
            Ok(solved(
                &context,
                question,
                &ladder.required,
                eliminated,
                answer,
                &uniqueness,
            ))
        }
        Err(reasons) => Ok(abstained(&ladder.required, eliminated, reasons)),
    }
}

/// The template's programme: the assembly rows, then -- for a topology
/// question -- its width/rounds variables and rows.
fn build(
    ladder: &Ladder<'_>,
    template: Option<&TemplateFacts>,
    question: Option<&Question<'_>>,
) -> Result<Building, AssembleError> {
    let slots = template.map_or(1, |template| template.slot_nodes().len());
    let legal = (ladder.screened.legal.as_slice(), slots);
    let currency = ladder.currency.as_deref();
    let mut built = match model::build(ladder.inputs, &ladder.required, legal, currency)? {
        Building::Ready(built) => built,
        abstain @ Building::Abstain(_) => return Ok(abstain),
    };
    if let Some(reasons) = question
        .map(|q| q.extend(&mut built))
        .transpose()?
        .flatten()
    {
        return Ok(Building::Abstain(reasons));
    }
    Ok(Building::Ready(built))
}

/// An external agent the request pinned but step 1b had to refuse is named as
/// such, rather than as an anonymous infeasible pin.
fn pinned_ineligible(
    inputs: &DecisionInputs,
    eliminated: &[Elimination],
) -> Option<Vec<AbstainReason>> {
    let reasons: Vec<AbstainReason> = inputs
        .request
        .requirements
        .pins
        .iter()
        .filter(|pin| {
            eliminated.iter().any(|elimination| {
                elimination.component_id == pin.component_id
                    && elimination.violation == Violation::IneligibleExternalAgent
            })
        })
        .map(|pin| AbstainReason::IneligibleExternalAgent {
            component_id: pin.component_id.clone(),
        })
        .collect();
    (!reasons.is_empty()).then_some(reasons)
}

/// A record conclusion that is an abstention.
pub(super) fn abstained(
    required: &[RequiredCapability],
    eliminated: Vec<Elimination>,
    mut reasons: Vec<AbstainReason>,
) -> Decided {
    reasons.truncate(64);
    let premises: Vec<PremiseRef> = required.iter().map(|r| r.because.clone()).collect();
    let derivations: Vec<CoverageDerivation> = reasons
        .iter()
        .filter_map(|reason| {
            let AbstainReason::UncoveredCapability { capability: iri } = reason else {
                return None;
            };
            coverage_derivation(iri, None)
        })
        .collect();
    Decided {
        resolution_kind: ResolutionKind::Abstention,
        evidence_class: weakest(premises.iter().map(|premise| premise.class)),
        premises,
        eliminated,
        derivations,
        outcome: DecisionOutcome::Abstained {
            reasons: BoundedVec::new(reasons).expect("truncated to the bound"),
        },
        why_not: Vec::new(),
        model: None,
        agents: Vec::new(),
        graph: None,
        uniqueness: Vec::new(),
    }
}

/// Each chosen candidate once, in candidate order.
fn distinct<'a>(chosen: &[(usize, &'a CandidateFacts)]) -> Vec<&'a CandidateFacts> {
    let mut out: Vec<&CandidateFacts> = chosen.iter().map(|(_, candidate)| *candidate).collect();
    out.sort_by(|a, b| a.component_id.cmp(&b.component_id));
    out.dedup_by(|a, b| a.component_id == b.component_id);
    out
}

fn solved(
    context: &SolveContext<'_>,
    question: Option<&Question<'_>>,
    required: &[RequiredCapability],
    eliminated: Vec<Elimination>,
    answer: Answer,
    uniqueness: &uniqueness::Proofs,
) -> Decided {
    let chosen = context.chosen(&answer.selected);
    let components = distinct(&chosen);
    let derivations: Vec<CoverageDerivation> = required
        .iter()
        .filter_map(|requirement| {
            let covering = components
                .iter()
                .find(|candidate| candidate.classified_under(&requirement.iri))?;
            coverage_derivation(&requirement.iri, Some(covering))
        })
        .collect();
    let mut premises: Vec<PremiseRef> = required.iter().map(|r| r.because.clone()).collect();
    premises.extend(
        components
            .iter()
            .flat_map(|candidate| candidate.fact_premises.iter().cloned()),
    );
    premises.extend(question.map(Question::premises).unwrap_or_default());
    premises.extend(
        medulla_decision_policy_types::decision::evidence_stream::premises(
            context.inputs.request.evidence_streams.as_slice(),
        ),
    );
    premises.extend(uniqueness.premises.iter().cloned());
    premises.extend(super::objective::premises(context.inputs, &components));
    let topology = question.map(|question| {
        let offset = context.built.vars.len();
        let plan = question.plan(&context.built.shape, &answer.selected, offset);
        (plan, question.facts.depth, question.caps)
    });
    let topology = match topology {
        None => None,
        Some((plan, depth, caps)) => match admit_topology(&plan, depth, &caps) {
            Ok(record) => {
                premises.extend(topology::admit::premises(
                    &record,
                    &context.inputs.policy_digest,
                ));
                Some(Box::new(plan))
            }
            // The plan breached a cap: the record names the refusal code, not a plan.
            Err(refusal) => {
                let label = refusal.code().as_str().to_string();
                return abstained(
                    required,
                    eliminated,
                    vec![AbstainReason::Infeasible {
                        constraints: BoundedVec::new(vec![label]).expect("one label fits"),
                    }],
                );
            }
        },
    };
    let edge_classes = derivations
        .iter()
        .flat_map(|d| d.chain.iter().map(|edge| edge.class));
    let evidence_class = weakest(
        premises
            .iter()
            .map(|premise| premise.class)
            .chain(edge_classes),
    );
    let limit = effective_solver_budget(&context.inputs.policy, &context.inputs.request)
        .max_why_not_per_slot;
    let why_not = why_not::explain(context, &answer.model, &answer.selected, limit);
    let (agents, graph) = answer.drafts;
    let slots = chosen
        .iter()
        .map(|(slot, candidate)| slot_assignment(context.template, *slot, candidate))
        .collect();
    Decided {
        resolution_kind: if uniqueness.entailment {
            ResolutionKind::Entailment
        } else if !uniqueness.proofs.is_empty() {
            ResolutionKind::Constraint
        } else {
            ResolutionKind::Optimization
        },
        evidence_class,
        premises,
        eliminated,
        derivations,
        outcome: DecisionOutcome::Solved {
            graph_digest: medulla_agent_types_agent_graph::agent_graph::draft_definition_digest(
                &graph,
            ),
            slots: BoundedVec::new(slots).expect("a selection fits the slot bound"),
            certificate: Box::new(answer.certificate),
            topology,
        },
        why_not,
        model: Some(answer.spec),
        agents,
        graph: Some(graph),
        uniqueness: uniqueness.proofs.clone(),
    }
}

/// The slot a chosen candidate fills: its kind, qualified by the template
/// node it was placed in when the answer is a template graph.
pub fn slot_label(template: Option<&TemplateFacts>, slot: usize, kind: &str) -> String {
    match template.and_then(|template| template.slot_nodes().get(slot).copied()) {
        Some(node) => format!("{}/{kind}", node.node_id),
        None => kind.to_string(),
    }
}

fn slot_assignment(
    template: Option<&TemplateFacts>,
    slot: usize,
    candidate: &CandidateFacts,
) -> SlotAssignment {
    SlotAssignment {
        slot: slot_label(template, slot, agent::slot_name(candidate.kind)),
        component: ComponentDependency {
            component_id: candidate.component_id.clone(),
            kind: candidate.kind,
            definition_digest: candidate.definition_digest.clone(),
        },
    }
}
