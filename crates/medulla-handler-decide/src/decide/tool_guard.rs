//! Which questions can name a tool or a connector of the tenant, and the set each of them has to
//! name for it (MEDULLA-DECISION-ENGINE-R134.110.8).
//!
//! Only the host knows which servers and tools a person or a run may use. So a question that reads
//! the tools, prompts, resources or skills of the tenant's connectors states its set, and the
//! guard reads the set with the same function as the family that answers.

use medulla_decision_statistical_types::decision::process_plan::ProcessPlanRequest;
use medulla_decision_statistical_types::decision::statistical::question_kind::QuestionKind;
use medulla_decision_statistical_types::decision::tool_set::ToolSet;
use medulla_decision_types::decision::statistical::{CandidateSource, DecideRequest, TypedValue};
use medulla_handler_decide_ladder::decide::family::support::{json_param, named_tools};
use medulla_handler_decide_ladder::decide::{stat_designation, stat_load_set, stat_usage_guidance};
use medulla_handler_decide_learning::decide::family::process_plan::PARAM_REQUEST;
use medulla_handler_decide_learning_signals::decide::family::tool_relevance;
use medulla_persistence_catalog_ledgers::decision_record::is_connector_kind;

/// What a question of one kind reads of the tenant's tools and connectors, beside the components
/// its candidate source names.
enum Reach {
    /// It reads them within the set that its own typed parameter states.
    Own(fn(&DecideRequest) -> Result<ToolSet, String>),
    /// It reads the skills of the library when it plans over them, within the parameter `tool_set`.
    SkillQuery,
    /// It says whether one component is published whose id the request itself names.
    AskedId,
    /// It answers records of the tenant as their authors wrote them. A step of a stored program or
    /// playbook can name a tool; the tools themselves are not read.
    Records,
    /// It reads the request, graphs the asker may read and the decision log: no tool.
    Nothing,
}

/// Every kind of question. The match has no other arm, so a new kind does not compile before
/// somebody has said here what it reads.
fn reach(kind: QuestionKind) -> Reach {
    match kind {
        QuestionKind::ToolRelevance => {
            Reach::Own(|request| tool_relevance::assignment(request).map(|asked| asked.tool_set()))
        }
        QuestionKind::LoadSet => {
            Reach::Own(|request| stat_load_set::question_of(request).map(|asked| asked.tool_set()))
        }
        QuestionKind::CapabilityDesignation => Reach::Own(|request| {
            stat_designation::question_of(request).map(|asked| asked.tool_set())
        }),
        QuestionKind::ProcessPlan => Reach::Own(|request| {
            json_param::<ProcessPlanRequest>(request, PARAM_REQUEST).map(|asked| asked.tool_set())
        }),
        QuestionKind::UsageGuidance => {
            Reach::Own(|request| stat_usage_guidance::question_of(request).map(|asked| asked.tools))
        }
        QuestionKind::TaskPlan => Reach::SkillQuery,
        QuestionKind::RetrievalPlan | QuestionKind::ToolNecessity => Reach::AskedId,
        QuestionKind::ProgramLookup
        | QuestionKind::PathPreference
        | QuestionKind::InsightSelection
        | QuestionKind::PlaybookTriage
        | QuestionKind::Promotion => Reach::Records,
        QuestionKind::Route
        | QuestionKind::Rank
        | QuestionKind::Classify
        | QuestionKind::ResolveEntity
        | QuestionKind::SchemaMapping
        | QuestionKind::TemplateChoice
        | QuestionKind::IngestionLane
        | QuestionKind::EnrichmentSchedule
        | QuestionKind::PreToolRisk
        | QuestionKind::ConnectorEventTriage
        | QuestionKind::ConnectorToolChoice
        | QuestionKind::ConnectorWriteBack
        | QuestionKind::ToolSubset
        | QuestionKind::HarnessConfig
        | QuestionKind::HarnessContrast
        | QuestionKind::Placement
        | QuestionKind::PlacementPlan
        | QuestionKind::ContextBudget
        | QuestionKind::OverWindowPlan
        | QuestionKind::InstructionDisclosure
        | QuestionKind::ChangesetReview
        | QuestionKind::TemporalBasis
        | QuestionKind::RoundVerdict
        | QuestionKind::StageAllocation
        | QuestionKind::ProbeVerdict
        | QuestionKind::ItemRecommendation
        | QuestionKind::BranchOutcome
        | QuestionKind::EditConcentration
        | QuestionKind::ThoughtSearch
        | QuestionKind::ComparativeAnalysisPlan
        | QuestionKind::ContextPackage
        | QuestionKind::Topology
        | QuestionKind::SkillWorkflowCompile
        | QuestionKind::SkillUpgrade
        | QuestionKind::TeamCoordination
        | QuestionKind::ContextReplacement
        | QuestionKind::RecursionMode
        | QuestionKind::SubCallAdmission
        | QuestionKind::CommandConfig
        | QuestionKind::RunAdjustment
        | QuestionKind::CorrectionAdmission
        | QuestionKind::FieldShielding
        | QuestionKind::GraphIntake
        | QuestionKind::DecisionTableEval
        | QuestionKind::BranchSelect
        | QuestionKind::FeedbackLoop
        | QuestionKind::PlanningAdmission
        | QuestionKind::ToolActionAdmission
        | QuestionKind::A2aRoute
        | QuestionKind::PaperAdmission
        | QuestionKind::HeldItemAdmission
        | QuestionKind::CriterionReview
        | QuestionKind::GeneratedCodeAdmission
        | QuestionKind::CredentialReuse
        | QuestionKind::RuntimeQuota
        | QuestionKind::FanoutAggregate
        | QuestionKind::DelegationAdmission
        | QuestionKind::AnswerRanking
        | QuestionKind::ServingTechniqueActivation
        | QuestionKind::ReasoningParadigm
        | QuestionKind::ModelCapacity
        | QuestionKind::ProcessRemediation
        | QuestionKind::IngestShortfall
        | QuestionKind::CapacityProposal
        | QuestionKind::ScaleIntent
        | QuestionKind::ProbeSelection
        | QuestionKind::RewardDecomposition
        | QuestionKind::ResearchNext
        | QuestionKind::FeatureMatch
        | QuestionKind::CurriculumPromotion
        | QuestionKind::PopulationDrift
        | QuestionKind::FanoutWidth
        | QuestionKind::AutonomyVerdict
        | QuestionKind::TrajectoryJoin
        | QuestionKind::StepVerification
        | QuestionKind::AdversarialAdmission
        | QuestionKind::SkillEvolution
        | QuestionKind::TrajectoryLadder
        | QuestionKind::AnalystSynthesis
        | QuestionKind::Recruit
        | QuestionKind::ResolveConflict
        | QuestionKind::CouncilCoordination
        | QuestionKind::MergeArming
        | QuestionKind::RevertOrFixForward
        | QuestionKind::DefectTriage => Reach::Nothing,
    }
}

/// Whether `request` reads tools or connectors and names no set of them. A question that is
/// malformed is refused here in the words of its family.
pub(super) fn reads_the_whole_tenant(request: &DecideRequest) -> Result<bool, String> {
    let kind = request.question.kind;
    let plans_over_skills = request
        .params
        .iter()
        .any(|param| matches!(param.value, TypedValue::SkillPlanQuery(_)));
    let own = match reach(kind) {
        Reach::Own(set) => Some(set(request)?),
        // Any question that carries a plan parameter is planned, whatever its kind.
        Reach::SkillQuery | Reach::AskedId | Reach::Records | Reach::Nothing => None,
    };
    // The one kind whose candidates come from its own index, within its own set.
    let indexed = kind == QuestionKind::ToolRelevance;
    let scans_connectors = !indexed
        && matches!(&request.candidates, CandidateSource::AgentLibrary { scope }
            if scope.kinds.iter().any(|kind| is_connector_kind(*kind)));
    let named = named_tools(request.params.as_slice())?;
    // A set that stands beside the one its reader takes has to be one as well.
    let typed = request
        .params
        .iter()
        .filter_map(|param| match &param.value {
            TypedValue::ToolAssignment(asked) => Some(asked.tool_set()),
            TypedValue::LoadSet(asked) => Some(asked.tool_set()),
            TypedValue::CapabilityDesignation(asked) => Some(asked.tool_set()),
            _ => None,
        });
    let every_set = own.into_iter().chain(named.clone()).chain(typed);
    Ok(((scans_connectors || plans_over_skills) && named.is_none())
        || every_set.into_iter().any(|set| set.is_whole()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decide::family::registry::tests::all_kinds;
    use medulla_agent_types::agent_component::{AgentComponentKind, ComponentDependency};
    use medulla_decision_statistical_types::decision::tool_set::{AskedTools, TOOL_SET_PARAM};
    use medulla_decision_types::decision::request::LibraryCandidateScope;
    use medulla_decision_types::decision::statistical::{
        QuestionSafety, StatisticalQuestion, TypedParam,
    };
    use medulla_method_contract::contract::BoundedVec;

    fn request(
        kind: QuestionKind,
        of: AgentComponentKind,
        params: Vec<TypedParam>,
    ) -> DecideRequest {
        DecideRequest {
            tenant_id: "tenant-a".to_string(),
            question: StatisticalQuestion {
                question_id: "q".to_string(),
                kind,
                safety: QuestionSafety::Ordinary,
            },
            candidates: CandidateSource::AgentLibrary {
                scope: LibraryCandidateScope {
                    kinds: BoundedVec::new(vec![of]).unwrap(),
                    classification_under: None,
                },
            },
            feature_schema: ComponentDependency {
                component_id: "schema".to_string(),
                kind: AgentComponentKind::FeatureSchema,
                definition_digest: "0".repeat(64),
            },
            head: None,
            policy: medulla_agent_types::agent_component::DecisionPolicyRef::Default,
            params: BoundedVec::new(params).unwrap(),
            max_records: None,
            belief_as_of: BoundedVec::default(),
            evidence_streams: BoundedVec::default(),
        }
    }

    fn tool_set(servers: Option<Vec<String>>) -> TypedParam {
        TypedParam {
            name: TOOL_SET_PARAM.to_string(),
            value: TypedValue::ToolSet(Box::new(AskedTools {
                servers: servers.map(|names| BoundedVec::new(names).unwrap()),
                tools: None,
            })),
        }
    }

    /// Whether the question is let through to its family for an asker other than System.
    fn passes(request: &DecideRequest) -> bool {
        matches!(reads_the_whole_tenant(request), Ok(false))
    }

    // spec: MEDULLA-DECISION-ENGINE-R134.110.8
    #[test]
    fn no_kind_of_question_scans_the_tools_of_the_tenant_without_a_set() {
        for kind in all_kinds() {
            for of in [
                AgentComponentKind::Tool,
                AgentComponentKind::Toolset,
                AgentComponentKind::McpServer,
                AgentComponentKind::McpPrompt,
                AgentComponentKind::McpResource,
                AgentComponentKind::SystemPrompt,
                AgentComponentKind::Skill,
            ] {
                assert!(!passes(&request(kind, of, Vec::new())), "{kind:?} {of:?}");
                let unnamed = request(kind, of, vec![tool_set(None)]);
                assert!(!passes(&unnamed), "{kind:?} {of:?}");
                let twice = request(kind, of, vec![tool_set(Some(vec![])), tool_set(None)]);
                assert!(!passes(&twice), "{kind:?} {of:?}");
                if !matches!(reach(kind), Reach::Own(_)) {
                    let named = request(kind, of, vec![tool_set(Some(vec![]))]);
                    assert!(passes(&named), "{kind:?} {of:?}");
                }
            }
        }
    }

    // spec: MEDULLA-DECISION-ENGINE-R134.110.8
    #[test]
    fn a_question_about_no_tool_needs_no_set() {
        for kind in all_kinds() {
            let passed = passes(&request(kind, AgentComponentKind::A2aAgentCard, Vec::new()));
            let own = matches!(reach(kind), Reach::Own(_));
            assert_eq!(passed, !own, "{kind:?}");
        }
    }
}
