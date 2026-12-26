//! The `pre_tool_risk` question family (MEDULLA-DECISION-ENGINE-R001.101).
//!
//! Ranks through the shared matrix ladder; the registry's default hooks
//! carry it, so this family overrides none.

use medulla_handler_decide_ladder::decide::family::DecisionFamily;

/// The family of the `pre_tool_risk` question kind.
pub struct PreToolRiskFamily;

impl DecisionFamily for PreToolRiskFamily {}
