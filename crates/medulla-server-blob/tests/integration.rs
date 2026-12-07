//! The one integration-test binary of this package: every former test target is a module,
//! so rustc and the linker run once instead of once per file (MEDULLA-CONTRACT-R074).

#[path = "graph_store_media_types.rs"]
mod graph_store_media_types;
#[path = "graph_store_read_auth.rs"]
mod graph_store_read_auth;
#[path = "kv_dispatch.rs"]
mod kv_dispatch;
