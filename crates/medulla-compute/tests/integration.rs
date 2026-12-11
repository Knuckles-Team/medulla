//! The one integration-test binary of this package: every former test target is a module,
//! so rustc and the linker run once instead of once per file (MEDULLA-CONTRACT-R074).

#[path = "characterization.rs"]
mod characterization;
#[path = "grammar_expansion.rs"]
mod grammar_expansion;
#[path = "lean_graph_model.rs"]
mod lean_graph_model;
#[path = "leiden_community_detection.rs"]
mod leiden_community_detection;
#[path = "source_symbol_edit.rs"]
mod source_symbol_edit;
#[path = "spec_artifacts.rs"]
mod spec_artifacts;
#[path = "sql_ddl_extraction.rs"]
mod sql_ddl_extraction;
