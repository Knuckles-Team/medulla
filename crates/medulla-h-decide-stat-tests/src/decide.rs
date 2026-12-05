#[allow(missing_docs)] // docs pending: reached across the crate split
#[cfg(all(any(test, feature = "test-support"), feature = "decide"))]
pub mod stat_tests;
