//! The one integration-test binary of this package: every former test target is a module,
//! so rustc and the linker run once instead of once per file (MEDULLA-CONTRACT-R074).

#[path = "architecture_view.rs"]
mod architecture_view;
#[path = "dashboard_asset.rs"]
mod dashboard_asset;
#[path = "defect_intake.rs"]
mod defect_intake;
#[path = "lifecycle_derive.rs"]
mod lifecycle_derive;
#[path = "lifecycle_trace.rs"]
mod lifecycle_trace;
#[path = "object_model.rs"]
mod object_model;
#[path = "ontology_edits.rs"]
mod ontology_edits;
#[path = "sensitive_detect.rs"]
mod sensitive_detect;
#[path = "source_hierarchy.rs"]
mod source_hierarchy;
#[path = "spec_status_derive.rs"]
mod spec_status_derive;
