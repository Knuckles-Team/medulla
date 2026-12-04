//! The one integration-test binary of this package: every former test target is a module,
//! so rustc and the linker run once instead of once per file (MEDULLA-CONTRACT-R074).

#[path = "admit_facts_subclass.rs"]
mod admit_facts_subclass;
#[path = "changeset_node.rs"]
mod changeset_node;
#[path = "defect_intake.rs"]
mod defect_intake;
#[path = "gate_verdict_judges.rs"]
mod gate_verdict_judges;
#[path = "ontology_slice.rs"]
mod ontology_slice;
#[path = "profile_proposals.rs"]
mod profile_proposals;
