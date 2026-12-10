//! medulla-ann-codes-tests: white-box tests of the durable semantic ANN code tier.
//!
//! Layer L3 (MEDULLA-CONTRACT-R056.11), beside `medulla-ann-codes`. Every module
//! is a test module: the crate is empty outside a test build with the `ann-redb`
//! feature. The tests reach the crate-private items of `medulla-ann-codes` only
//! through `medulla_ann_codes::semantic_ann_codes::test_access`, which exists only
//! under that crate's `test-support` feature, so the write door stays enforced by
//! visibility in every production build.

#![forbid(unsafe_code)]
#![deny(missing_docs)]
#![cfg(all(test, feature = "ann-redb"))]

use medulla_ann_codes::test_scope_grant;

mod semantic_ann_codes;
