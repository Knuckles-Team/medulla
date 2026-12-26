//! The Decide question families the learning stat jobs read: command config,
//! defect triage, merge arming, probe selection, route, run adjustment and
//! tool relevance. Each family is one module; the adapters above consume their
//! pure verdicts.

pub mod command_config;
pub mod defect_triage;
pub mod merge_arming;
pub mod probe_selection;
pub mod route;
pub mod route_reasoning;
pub mod run_adjustment;
pub mod tool_relevance;
