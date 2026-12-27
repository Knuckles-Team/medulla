//! The one integration-test binary of this package: every test file is a module of it, so rustc
//! and the linker run once (MEDULLA-CONTRACT-R074).

#[path = "retired_terms.rs"]
mod retired_terms;
#[cfg(all(feature = "owl", feature = "shacl"))]
#[path = "shacl_slices.rs"]
mod shacl_slices;
