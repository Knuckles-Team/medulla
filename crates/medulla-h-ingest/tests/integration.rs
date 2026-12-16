//! The one integration-test binary of this package: every former test target is a module,
//! so rustc and the linker run once instead of once per file (MEDULLA-CONTRACT-R074).

#[path = "admit_facts_subclass.rs"]
mod admit_facts_subclass;
#[path = "changeset_node.rs"]
mod changeset_node;
#[path = "competency_check.rs"]
mod competency_check;
#[path = "defect_intake.rs"]
mod defect_intake;
#[path = "fact_explanation.rs"]
mod fact_explanation;
#[path = "gate_verdict_judges.rs"]
mod gate_verdict_judges;
#[path = "ontology_admission.rs"]
mod ontology_admission;
#[path = "ontology_sample.rs"]
mod ontology_sample;
#[path = "ontology_slice.rs"]
mod ontology_slice;
// The one shared-fixture module of the binary (MEDULLA-CONTRACT-R074.1): the
// former per-target `mod` items are `use crate::ontology_support` instead, so
// the file loads once (clippy::duplicate_mod).
#[cfg(all(feature = "blob", feature = "decide"))]
#[path = "ontology_support/mod.rs"]
mod ontology_support;
#[path = "profile_proposals.rs"]
mod profile_proposals;
