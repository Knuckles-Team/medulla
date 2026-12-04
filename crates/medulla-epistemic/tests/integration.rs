//! The one integration-test binary of this package: every former test target is a module,
//! so rustc and the linker run once instead of once per file (MEDULLA-CONTRACT-R074).

#[path = "x1_au_occurrence_chain.rs"]
mod x1_au_occurrence_chain;
#[path = "x1_evidence_chain.rs"]
mod x1_evidence_chain;
#[path = "x2_au_locus_kinds_chain.rs"]
mod x2_au_locus_kinds_chain;
