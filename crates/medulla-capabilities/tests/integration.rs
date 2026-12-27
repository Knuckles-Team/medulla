//! The one integration-test binary of this package: every former test target is a module,
//! so rustc and the linker run once instead of once per file (MEDULLA-CONTRACT-R074).

#[path = "asked_rights.rs"]
mod asked_rights;
#[cfg(all(feature = "contract-schema", feature = "canonical-ledger"))]
#[path = "canonical_form.rs"]
mod canonical_form;
#[path = "consistency.rs"]
mod consistency;
#[path = "contract_registry.rs"]
mod contract_registry;
#[cfg(feature = "contract-schema")]
#[path = "decision_ontology.rs"]
mod decision_ontology;
#[path = "guardrail_contract.rs"]
mod guardrail_contract;
#[path = "invariants.rs"]
mod invariants;
#[cfg(all(feature = "contract-schema", feature = "canonical-ledger"))]
#[path = "previous_release_requests.rs"]
mod previous_release_requests;
#[path = "skill_package_regeneration.rs"]
mod skill_package_regeneration;
#[cfg(all(feature = "contract-schema", feature = "canonical-ledger"))]
#[path = "wire_vectors.rs"]
mod wire_vectors;
