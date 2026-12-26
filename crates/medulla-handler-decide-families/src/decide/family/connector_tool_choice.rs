//! The `connector_tool_choice` question family (MEDULLA-DECISION-ENGINE-R001.101).
//!
//! Ranks through the shared matrix ladder by its head alone, so of more tools than a record
//! holds the best are kept (MEDULLA-DECISION-ENGINE-R065.1).

use medulla_handler_decide_ladder::decide::family::DecisionFamily;

/// The family of the `connector_tool_choice` question kind.
pub struct ConnectorToolChoiceFamily;

impl DecisionFamily for ConnectorToolChoiceFamily {
    fn decides_by_its_head(&self) -> bool {
        true
    }
}
