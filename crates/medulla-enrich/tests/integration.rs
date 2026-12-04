//! The one integration-test binary of this package: every former test target is a module,
//! so rustc and the linker run once instead of once per file (MEDULLA-CONTRACT-R074).

#[path = "capability_card.rs"]
mod capability_card;
#[path = "fit_topics.rs"]
mod fit_topics;
#[path = "projection.rs"]
mod projection;
#[path = "proposal_rank.rs"]
mod proposal_rank;
#[path = "symbol_edit_verify.rs"]
mod symbol_edit_verify;
#[path = "topic_classify.rs"]
mod topic_classify;
