//! The one integration-test binary of this package: every former test target is a module,
//! so rustc and the linker run once instead of once per file (MEDULLA-CONTRACT-R074).

#[path = "asset_usage.rs"]
mod asset_usage;
#[path = "bookmark_query.rs"]
mod bookmark_query;
#[path = "connector_schema_datatypes.rs"]
mod connector_schema_datatypes;
#[path = "contract_wave.rs"]
mod contract_wave;
#[path = "dashboard.rs"]
mod dashboard;
#[path = "data_product.rs"]
mod data_product;
#[path = "engine_capabilities.rs"]
mod engine_capabilities;
#[path = "glossary.rs"]
mod glossary;
#[path = "harness_components.rs"]
mod harness_components;
#[path = "harness_lessons.rs"]
mod harness_lessons;
#[path = "ingest_capabilities.rs"]
mod ingest_capabilities;
#[path = "ingest_rules.rs"]
mod ingest_rules;
#[path = "lifecycle_records.rs"]
mod lifecycle_records;
#[path = "lineage.rs"]
mod lineage;
#[path = "meeting_transcript.rs"]
mod meeting_transcript;
#[path = "memory_sync_contract.rs"]
mod memory_sync_contract;
#[path = "ontology_diff.rs"]
mod ontology_diff;
#[path = "ontology_edit.rs"]
mod ontology_edit;
#[path = "pack_contract.rs"]
mod pack_contract;
#[path = "profile.rs"]
mod profile;
#[path = "quality.rs"]
mod quality;
#[path = "skill_plan.rs"]
mod skill_plan;
#[path = "source_governance.rs"]
mod source_governance;
#[path = "source_symbol_edit.rs"]
mod source_symbol_edit;
#[path = "stewardship.rs"]
mod stewardship;
