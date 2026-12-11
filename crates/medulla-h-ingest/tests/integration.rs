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
#[cfg(all(feature = "blob", feature = "decide"))]
#[path = "ontology_support/mod.rs"]
mod ontology_support;
#[path = "profile_proposals.rs"]
mod profile_proposals;

// Hoisted once for the whole binary (MEDULLA-CONTRACT-R074): competency_check,
// fact_explanation and ontology_admission share these fixtures via
// `crate::ontology_support` — declaring it per-file tripped clippy::duplicate_mod.
#[path = "ontology_support/mod.rs"]
mod ontology_support;
