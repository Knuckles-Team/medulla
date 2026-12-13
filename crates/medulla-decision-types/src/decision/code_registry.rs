//! The decision plane refusal-code registry: every family table, every module
//! table, and the lookup of a code by its token (MEDULLA-DECISION-ENGINE-R010.100.1).
//!
//! The code constants themselves live in [`super::codes`]; this module is the
//! one place that names every module that declares a table.

use medulla_decision_statistical_types::decision::codes::*;
use medulla_decision_statistical_types::decision::statistical::question_kind::QuestionKind;
use medulla_types_contract::refusal_code::RefusalCode;

/// The `REFUSALS` table of every registered family, keyed by its question
/// kind. A family module joins this list in the change that declares its table.
pub const FAMILY_TABLES: &[(QuestionKind, &[RefusalCode])] = &[
    (QuestionKind::Rank, RANK),
    (QuestionKind::ConnectorWriteBack, CONNECTOR_WRITE_BACK),
    (QuestionKind::ResolveEntity, RESOLVE_ENTITY),
    (
        QuestionKind::FeatureMatch,
        medulla_decision_statistical_types::decision::feature_match::REFUSALS,
    ),
    (
        QuestionKind::ContextPackage,
        super::context_package::REFUSALS,
    ),
    (QuestionKind::ProbeVerdict, PROBE_VERDICT),
    (QuestionKind::ProbeSelection, PROBE_SELECTION),
    (QuestionKind::Route, ROUTE),
    (QuestionKind::RoundVerdict, ROUND_VERDICT),
    (QuestionKind::StageAllocation, STAGE_ALLOCATION),
    (QuestionKind::CriterionReview, CRITERION_REVIEW),
    (
        QuestionKind::GeneratedCodeAdmission,
        GENERATED_CODE_ADMISSION,
    ),
    (QuestionKind::CredentialReuse, CREDENTIAL_REUSE),
    (
        QuestionKind::ScaleIntent,
        medulla_decision_program_types::decision::statistical::scale::REFUSALS,
    ),
    (QuestionKind::RecursionMode, RECURSION_SIGNALS),
    (
        QuestionKind::SubCallAdmission,
        medulla_decision_policy_types::decision::sub_call::REFUSALS,
    ),
    (
        QuestionKind::RetrievalPlan,
        super::statistical::run_credit::REFUSALS,
    ),
    (
        QuestionKind::RetrievalPlan,
        super::statistical::retrieval_plan::REFUSALS,
    ),
    (
        QuestionKind::RetrievalPlan,
        super::statistical::feedback::REFUSALS,
    ),
    (
        QuestionKind::ThoughtSearch,
        medulla_decision_statistical_types::decision::thought_search::REFUSALS,
    ),
    (
        QuestionKind::CommandConfig,
        medulla_decision_statistical_types::decision::command_config::REFUSALS,
    ),
    (
        QuestionKind::GraphIntake,
        medulla_decision_policy_types::decision::graph_intake::REFUSALS,
    ),
    (
        QuestionKind::ToolNecessity,
        medulla_decision_program_types::decision::tool_necessity::REFUSALS,
    ),
    (
        QuestionKind::DecisionTableEval,
        medulla_decision_program_types::decision::process_decision::REFUSALS,
    ),
    (
        QuestionKind::BranchSelect,
        medulla_decision_program_types::decision::process_decision::REFUSALS,
    ),
    (
        QuestionKind::ItemRecommendation,
        medulla_decision_statistical_types::decision::item_recommendation::REFUSALS,
    ),
    (
        QuestionKind::RunAdjustment,
        medulla_decision_policy_types::decision::run_adjustment::REFUSALS,
    ),
    (
        QuestionKind::PathPreference,
        medulla_decision_statistical_types::decision::path_success::REFUSALS,
    ),
    (
        QuestionKind::Placement,
        super::statistical::placement::REFUSALS,
    ),
    (
        QuestionKind::CorrectionAdmission,
        super::trace_fix_binding::REFUSALS,
    ),
    (
        QuestionKind::ContextReplacement,
        super::context_replacement::REFUSALS,
    ),
    (
        QuestionKind::TaskPlan,
        medulla_decision_policy_types::decision::task_plan::trajectory_budget::REFUSALS,
    ),
    (
        QuestionKind::TaskPlan,
        medulla_decision_policy_types::decision::task_plan::trajectory_projection::REFUSALS,
    ),
    (
        QuestionKind::TaskPlan,
        medulla_decision_program_types::decision::task_plan::branch_breadth::REFUSALS,
    ),
    (
        QuestionKind::TaskPlan,
        medulla_decision_program_types::decision::task_plan::pairwise::REFUSALS,
    ),
    (
        QuestionKind::ProgramLookup,
        medulla_decision_program_types::decision::program_store::REFUSALS,
    ),
    (
        QuestionKind::SkillWorkflowCompile,
        medulla_decision_program_types::decision::skill_workflow::REFUSALS,
    ),
    (
        QuestionKind::FeedbackLoop,
        medulla_decision_program_types::decision::checker_feedback::REFUSALS,
    ),
    (
        QuestionKind::SkillUpgrade,
        medulla_decision_program_types::decision::skill_upgrade_request::REFUSALS,
    ),
    (
        QuestionKind::PlanningAdmission,
        medulla_decision_program_types::decision::planning_admission::REFUSALS,
    ),
    (QuestionKind::EditConcentration, CONCENTRATION_REFUSALS),
    (QuestionKind::ContextBudget, super::context_source::REFUSALS),
    (QuestionKind::A2aRoute, super::a2a_route::REFUSALS),
    (QuestionKind::TeamCoordination, TEAM_REFUSALS),
    (
        QuestionKind::PaperAdmission,
        medulla_decision_statistical_types::decision::paper_admission::REFUSALS,
    ),
    (QuestionKind::HeldItemAdmission, super::held_item::REFUSALS),
    (
        QuestionKind::ServingTechniqueActivation,
        medulla_decision_program_types::decision::serving_technique::REFUSALS,
    ),
    (
        QuestionKind::ReasoningParadigm,
        medulla_decision_policy_types::decision::statistical::reasoning_paradigm::REFUSALS,
    ),
    (
        QuestionKind::CapacityProposal,
        medulla_decision_policy_types::decision::statistical::capacity::REFUSALS,
    ),
    (
        QuestionKind::ProcessRemediation,
        medulla_decision_policy_types::decision::process_remediation::REFUSALS,
    ),
    (
        QuestionKind::ProcessPlan,
        medulla_decision_statistical_types::decision::process_plan::PROCESS_PLAN_REFUSALS,
    ),
    (
        QuestionKind::ToolActionAdmission,
        medulla_decision_policy_types::decision::tool_action::REFUSALS,
    ),
    (
        QuestionKind::InstructionDisclosure,
        super::instruction_disclosure::REFUSALS,
    ),
    (
        QuestionKind::ComparativeAnalysisPlan,
        medulla_decision_statistical_types::decision::comparative_analysis::REFUSALS,
    ),
    (
        QuestionKind::ChangesetReview,
        medulla_decision_policy_types::decision::changeset_review::REFUSALS,
    ),
    (
        QuestionKind::TemporalBasis,
        medulla_decision_program_types::decision::temporal_query::REFUSALS,
    ),
    (
        QuestionKind::FieldShielding,
        medulla_decision_statistical_types::decision::field_shielding::REFUSALS,
    ),
    (
        QuestionKind::RuntimeQuota,
        medulla_decision_statistical_types::decision::run_governance::REFUSALS,
    ),
    (
        QuestionKind::TaskPlan,
        medulla_decision_program_types::decision::task_plan::TASK_PLAN_REFUSALS,
    ),
    (QuestionKind::ToolRelevance, super::tool_relevance::REFUSALS),
    (
        QuestionKind::ResearchNext,
        medulla_decision_statistical_types::decision::research_voi::REFUSALS,
    ),
    (
        QuestionKind::InsightSelection,
        medulla_decision_statistical_types::decision::program_store::insight::REFUSALS,
    ),
    (
        QuestionKind::BranchOutcome,
        medulla_decision_statistical_types::decision::branch_fusion::REFUSALS,
    ),
    (
        QuestionKind::AutonomyVerdict,
        medulla_decision_statistical_types::decision::autonomy::REFUSALS,
    ),
    (
        QuestionKind::SkillEvolution,
        medulla_decision_policy_types::decision::skill_evolution::REFUSALS,
    ),
    (
        QuestionKind::FanoutAggregate,
        medulla_decision_program_types::decision::task_plan::fanout::REFUSALS,
    ),
    (
        QuestionKind::DelegationAdmission,
        medulla_decision_statistical_types::decision::delegation::REFUSALS,
    ),
    (
        QuestionKind::CapabilityDesignation,
        medulla_decision_policy_types::decision::capability_designation::REFUSALS,
    ),
    (
        QuestionKind::LoadSet,
        medulla_decision_policy_types::decision::load_set::REFUSALS,
    ),
    (
        QuestionKind::UsageGuidance,
        medulla_decision_program_types::decision::usage_guidance::REFUSALS,
    ),
    (
        QuestionKind::AdversarialAdmission,
        medulla_decision_statistical_types::decision::trajectory_verdict::REFUSALS,
    ),
    (
        QuestionKind::PlaybookTriage,
        medulla_decision_policy_types::decision::playbook::REFUSALS,
    ),
    (
        QuestionKind::TrajectoryJoin,
        medulla_decision_statistical_types::decision::trajectory_verdict::JOIN_REFUSALS,
    ),
    (
        QuestionKind::StepVerification,
        medulla_decision_statistical_types::decision::trajectory_verdict::VERIFY_REFUSALS,
    ),
    (
        QuestionKind::RewardDecomposition,
        medulla_decision_statistical_types::decision::reward::REFUSALS,
    ),
    (
        QuestionKind::CurriculumPromotion,
        medulla_decision_policy_types::decision::curriculum::REFUSALS,
    ),
    (
        QuestionKind::PopulationDrift,
        medulla_decision_policy_types::decision::population::DRIFT_REFUSALS,
    ),
    (
        QuestionKind::FanoutWidth,
        medulla_decision_policy_types::decision::population::FANOUT_REFUSALS,
    ),
    (
        QuestionKind::TrajectoryLadder,
        medulla_decision_program_types::decision::trajectory_ladder::REFUSALS,
    ),
    (
        QuestionKind::AnalystSynthesis,
        medulla_decision_policy_types::decision::analyst_synthesis::REFUSALS,
    ),
    (
        QuestionKind::ResolveConflict,
        medulla_decision_statistical_types::decision::resolve_conflict::REFUSALS,
    ),
    (
        QuestionKind::CouncilCoordination,
        medulla_decision_program_types::decision::council::REFUSALS,
    ),
    (
        QuestionKind::MergeArming,
        medulla_decision_policy_types::decision::merge_arming::REFUSALS,
    ),
    (
        QuestionKind::RevertOrFixForward,
        medulla_decision_program_types::decision::revert_or_fix_forward::REFUSALS,
    ),
];

/// The `REFUSALS` table of every module that declares one in a crate below the
/// decision plane, keyed by module name. A module joins this list in the change
/// that declares its table; the uniqueness test collects it with every family
/// table (MEDULLA-DECISION-ENGINE-R010.100.1).
pub fn module_tables() -> Vec<(&'static str, Vec<RefusalCode>)> {
    use medulla_catalog_source_types::asset_usage;
    use medulla_source_types_machine::meeting_transcript;
    use medulla_types::{archimate_exchange, code_explanation, design_read, participant_refusals};
    use medulla_types_contract::{bookmark_query, media_tag, paper_ingest, transition_refused};
    use {
        medulla_decision_statistical_types::belief_revision,
        medulla_decision_statistical_types::claims,
        medulla_decision_statistical_types::context_facts,
        medulla_decision_statistical_types::source_toc,
    };
    let codes = |pairs: &[(RefusalCode, &str)]| pairs.iter().map(|(code, _)| *code).collect();
    vec![
        ("memory_change", medulla_decision_statistical_types::decision::memory_benchmark::REFUSALS.to_vec()),
        // MEDULLA-DECISION-ENGINE-R144.1, R144.2: the indexless retrieval refusals.
        ("indexless", medulla_decision_program_types::decision::indexless_retrieval::REFUSALS.to_vec()),
        ("safety", medulla_decision_statistical_types::decision::safety::REFUSALS.to_vec()),
        ("limits", medulla_decision_statistical_types::decision::limit_types::REFUSALS.to_vec()),
        ("entry_trust", medulla_decision_statistical_types::decision::entry_types::REFUSALS.to_vec()),
        ("failure", medulla_decision_statistical_types::failure_patterns::REFUSALS.to_vec()),
        // MEDULLA-DECISION-ENGINE-R702.4: the served correction refusals.
        ("correction", medulla_decision_policy_types::correction::REFUSALS.to_vec()),
        // MEDULLA-DECISION-ENGINE-R708.4: the knowledge flag refusals.
        ("knowledge_flag", medulla_decision_knowledge_flag::knowledge_flag::REFUSALS.to_vec()),
        // MEDULLA-DECISION-ENGINE-R710.4: the friction report refusals.
        ("friction", medulla_decision_friction::friction::REFUSALS.to_vec()),
        // MEDULLA-DECISION-ENGINE-R711.4: the skill evaluation refusals.
        ("skill_eval", medulla_decision_policy_types::skill_eval::REFUSALS.to_vec()),
        // MEDULLA-DECISION-ENGINE-R714.5, R715.1: the skill tier and always-on refusals.
        ("promotion_tier", medulla_decision_statistical_types::decision::promotion_tier::REFUSALS.to_vec()),
        // MEDULLA-DECISION-ENGINE-R713.4: the skill telemetry refusals.
        ("skill_telemetry", medulla_decision_statistical_types::skill_telemetry::REFUSALS.to_vec()),
        // MEDULLA-DECISION-ENGINE-R709.2, R709.4: the knowledge curation refusals.
        (
            "knowledge_curation",
            medulla_decision_policy_types::knowledge_curation::REFUSALS.to_vec(),
        ),
        // MEDULLA-DECISION-ENGINE-R810.4: the program optimization job refusals.
        ("program", super::program::REFUSALS.to_vec()),
        // MEDULLA-DECISION-ENGINE-R142.100: the local-model certification refusals.
        (
            "local_certification",
            super::local_certification::REFUSALS.to_vec(),
        ),
        (
            "delegation_quality",
            medulla_decision_policy_types::decision::delegation_quality::REFUSALS.to_vec(),
        ),
        (
            "distilled",
            medulla_decision_statistical_types::decision::statistical::distilled::REFUSALS.to_vec(),
        ),
        (
            "retrieval_drift",
            medulla_decision_policy_types::decision::statistical::retrieval_drift::REFUSALS.to_vec(),
        ),
        ("asset_usage", asset_usage::REFUSALS.to_vec()),
        ("archimate_exchange", archimate_exchange::REFUSALS.to_vec()),
        // MEDULLA-CQ-ORCH-R702.12: the served process document refusals.
        (
            "process_exchange",
            medulla_types::process_exchange::REFUSALS.to_vec(),
        ),
        // MEDULLA-ORCH-VOCAB-R009.101.1: the harness session index refusals.
        (
            "harness_session",
            medulla_types::harness_session::REFUSALS.to_vec(),
        ),
        // MEDULLA-ORCH-VOCAB-R012.8: the policy activation refusals.
        (
            "policy_document",
            medulla_types::policy_document::REFUSALS.to_vec(),
        ),
        // MEDULLA-ORCH-VOCAB-R009.100: the served run-trace export refusals.
        (
            "run_trace_export",
            medulla_types::run_trace_export::REFUSALS.to_vec(),
        ),
        // MEDULLA-CQ-ORCH-R700.4: the served process compile and the import codes it keeps.
        (
            "process_compile",
            medulla_types::process_import::COMPILE_REFUSALS
                .iter()
                .chain(medulla_types::process_import::REFUSALS)
                .map(|code| RefusalCode::new(code))
                .collect(),
        ),
        ("belief_revision", codes(belief_revision::REFUSALS)),
        ("claims", codes(claims::REFUSALS)),
        ("context_facts", context_facts::REFUSALS.to_vec()),
        ("meeting_transcript", codes(meeting_transcript::REFUSALS)),
        ("participant_refusals", participant_refusals::REFUSALS.to_vec()),
        // MEDULLA-MEDIA-VOCAB-R001.100.2: the media tag ingest refusals.
        ("media_tag", media_tag::REFUSALS.to_vec()),
        // MEDULLA-MEDIA-VOCAB-R001.102.4: the bookmark search and relations refusals.
        ("bookmark", bookmark_query::REFUSALS.to_vec()),
        // MEDULLA-MEDIA-VOCAB-R001.103, R001.104: the explanation and design reads.
        ("code_explanation", code_explanation::REFUSALS.to_vec()),
        ("design_read", design_read::REFUSALS.to_vec()),
        // MEDULLA-MEDIA-VOCAB-R002.5.5: the paper ingest refusals.
        ("paper", paper_ingest::REFUSALS.to_vec()),
        // MEDULLA-MEDIA-VOCAB-R650.4: the media attachment and derivation refusals.
        ("memory", medulla_work_types::memory::REFUSALS.to_vec()),
        // MEDULLA-DECISION-ENGINE-R173.7: the harness edit lifecycle.
        (
            "harness_edit",
            medulla_work_types::harness_edit::REFUSALS.to_vec(),
        ),
        // MEDULLA-DECISION-ENGINE-R160.4: skill package publication.
        (
            "package_publication",
            super::package_validation::REFUSALS.to_vec(),
        ),
        ("source_toc", source_toc::REFUSALS.to_vec()),
        ("transition_refused", transition_refused::REFUSALS.to_vec()),
        (
            "lifecycle",
            medulla_source_types::lifecycle::REFUSALS.to_vec(),
        ),
        // MEDULLA-SDLC-R002.7: the deploy record refusals.
        (
            "deploy_record",
            medulla_source_types::deploy_record::REFUSALS.to_vec(),
        ),
        // MEDULLA-DECISION-ENGINE-R901: the agent goal refusals.
        (
            "agent_goal",
            medulla_source_types::agent_goal::REFUSALS.to_vec(),
        ),
        // MEDULLA-UNIFIED-DATA-PLANE-R790: the connector run refusals.
        (
            "connector_run",
            medulla_source_types::connector_run::REFUSALS.to_vec(),
        ),
        // MEDULLA-UNIFIED-DATA-PLANE-R791: the source connection and mapping refusals.
        (
            "source_connection",
            medulla_source_types::source_connection::REFUSALS.to_vec(),
        ),
        // MEDULLA-BUSINESS-OPS-R004: the approval gate question's refusal.
        (
            "approval_gate",
            medulla_source_types::approval_gate::REFUSALS.to_vec(),
        ),
        // MEDULLA-ORCH-VOCAB-R819.2: the agent template instantiate refusals.
        (
            "agent_template",
            medulla_agent_types::agent_template::REFUSALS.to_vec(),
        ),
        (
            "topology_enforcement",
            medulla_agent_graph_types::agent_topology::enforcement::REFUSALS.to_vec(),
        ),
        (
            "search_task",
            medulla_work_types::search_task::REFUSALS.to_vec(),
        ),
        ("topology", medulla_query_types::topology::REFUSALS.to_vec()),
        // The decision-read refusals of the `DecisionLog` read ops: an id the caller cannot
        // read answers as absent, and a why-not option outside the record's candidates is
        // refused (MEDULLA-DECISION-ENGINE-R870.1).
        (
            "decision_reads",
            vec![
                RefusalCode::new("DECISION_NOT_FOUND"),
                RefusalCode::new("OPTION_NOT_VISIBLE"),
            ],
        ),
        // The standalone topology question's read refusal (R111.1).
        (
            "topology_question",
            vec![RefusalCode::new(
                medulla_decision_statistical_types::decision::statistical::topology::TOPOLOGY_SCHEMA_UNAVAILABLE,
            )],
        ),
    ]
}

/// Every registered code: the shared codes first, then each family and module
/// table. A code may appear in more than one table.
pub fn registered() -> impl Iterator<Item = RefusalCode> {
    SHARED
        .iter()
        .chain(FOLDED.iter())
        .chain(PROMOTION.iter())
        .chain(FAMILY_TABLES.iter().flat_map(|(_, table)| table.iter()))
        .chain(super::usage::REFUSALS.iter())
        .chain(medulla_decision_policy_types::decision::transfer::REFUSALS.iter())
        .chain(medulla_decision_policy_types::decision::evidence_stream::REFUSALS.iter())
        .chain(medulla_decision_statistical_types::decision::execution_part::REFUSALS.iter())
        .chain(medulla_decision_policy_types::decision::importance_penalty::REFUSALS.iter())
        .chain(medulla_agent_types::agent_component::red_team::REFUSALS.iter())
        .chain(medulla_decision_statistical_types::decision::memory_rewrite::REFUSALS.iter())
        .chain(super::statistical::retrieval_generation::REFUSALS.iter())
        .copied()
        .chain(module_tables().into_iter().flat_map(|(_, table)| table))
}

/// Resolve a wire string to its registered code, shared codes first. The
/// assembly and commit surface's closed `DecisionErrorCode` set is registered
/// too: an assembly refusal folds under `RefusalOrigin::ASSEMBLE` with its own
/// code (MEDULLA-DECISION-ENGINE-R010.100.2).
pub fn resolve(code: &str) -> Option<RefusalCode> {
    registered()
        .find(|registered| registered.as_str() == code)
        .or_else(|| decision_error_code(code))
}

/// The registered code of one `DecisionErrorCode` token.
fn decision_error_code(code: &str) -> Option<RefusalCode> {
    medulla_decision_statistical_types::decision::DecisionErrorCode::ALL
        .iter()
        .find(|registered| registered.as_str() == code)
        .map(|registered| RefusalCode::new(registered.as_str()))
}

#[cfg(test)]
mod thought_search_registration_tests {
    use super::resolve;
    use medulla_decision_statistical_types::decision::statistical::errors::StatisticalErrorCode;
    use medulla_decision_statistical_types::decision::thought_search::REFUSALS;

    // spec: MEDULLA-DECISION-ENGINE-R750.752
    #[test]
    fn declared_refusals_are_registered_statistical_codes() {
        for code in REFUSALS {
            assert_eq!(resolve(code.as_str()), Some(*code));
            assert!(StatisticalErrorCode::ALL
                .iter()
                .any(|known| known.as_str() == code.as_str()));
        }
    }
}

#[cfg(test)]
mod task_plan_registration_tests {
    // spec: MEDULLA-DECISION-ENGINE-R134.6
    #[test]
    fn every_planner_code_is_registered_upper_snake() {
        use super::resolve;
        for code in medulla_decision_program_types::decision::task_plan::TASK_PLAN_REFUSALS {
            assert_eq!(resolve(code.as_str()), Some(*code));
            assert!(code
                .as_str()
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b == b'_'));
        }
        for raised in [
            "EMPTY_PLAN",
            "PLAN_CYCLE",
            "DISCONNECTED_OUTPUT",
            "BINDING_NOT_DEPENDENCY",
            "PLAN_PARAMETER_CONFLICT",
        ] {
            assert!(resolve(raised).is_some(), "{raised} is registered");
        }
    }
}
