//! The one integration-test binary of this package: every former test target is a module,
//! so rustc and the linker run once instead of once per file (MEDULLA-CONTRACT-R074).

#[path = "edges_source.rs"]
mod edges_source;
#[path = "group_stage.rs"]
mod group_stage;
#[path = "order_skip_stage.rs"]
mod order_skip_stage;
#[path = "quoted_predicate_chain.rs"]
mod quoted_predicate_chain;
#[path = "return_property_columns.rs"]
mod return_property_columns;
#[path = "union_and_window.rs"]
mod union_and_window;
