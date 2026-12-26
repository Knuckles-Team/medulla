//! The concrete question families (MEDULLA-DECISION-ENGINE-R001.101): one
//! `DecisionFamily` implementation per question kind, each in its own
//! `family/<kind>.rs` file. The trait, its kernel and the shared parameter
//! helpers live in `medulla_handler_decide_ladder::decide::family`.

pub mod agent_plan;
#[cfg(feature = "decide")]
pub mod assemble;
pub mod classify;
pub mod comparative_analysis;
pub mod connector_event_triage;
pub mod connector_tool_choice;
pub mod connector_write_back;
pub mod context_budget;
pub mod enrichment_schedule;
pub mod feature_match;
pub mod harness_contrast;
pub mod ingestion_lane;
pub mod placement;
pub mod placement_plan;
pub mod planning_admission;
pub mod pre_tool_risk;
pub mod research_voi;
pub mod retrieval_plan;
pub mod schema_mapping;
pub mod skill_upgrade;
pub mod task_context;
pub mod template_choice;
pub mod thought_search;
pub mod tool_subset;
pub mod workflow_plan;
