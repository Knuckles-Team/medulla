//! The one integration-test binary of this package: every former test target is a module,
//! so rustc and the linker run once instead of once per file (MEDULLA-CONTRACT-R074).

#[path = "delivery_arming.rs"]
mod delivery_arming;
#[path = "delivery_ending.rs"]
mod delivery_ending;
#[path = "delivery_feedback.rs"]
mod delivery_feedback;
#[path = "delivery_mandate.rs"]
mod delivery_mandate;
#[path = "delivery_open.rs"]
mod delivery_open;
#[path = "delivery_recovery.rs"]
mod delivery_recovery;
#[path = "delivery_rounds.rs"]
mod delivery_rounds;
#[path = "delivery_stage.rs"]
mod delivery_stage;
#[path = "delivery_superseded.rs"]
mod delivery_superseded;
#[path = "scenario_bundle.rs"]
mod scenario_bundle;
