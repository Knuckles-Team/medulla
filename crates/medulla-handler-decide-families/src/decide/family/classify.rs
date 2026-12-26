//! The `classify` question family (MEDULLA-DECISION-ENGINE-R001.101).
//!
//! Ranks through the shared matrix ladder; the registry's default hooks
//! carry it, so this family overrides none.

use medulla_handler_decide_ladder::decide::family::DecisionFamily;

/// The family of the `classify` question kind.
pub struct ClassifyFamily;

impl DecisionFamily for ClassifyFamily {}
