//! Refusal codes of the per-tenant usage ledger (MEDULLA-DECISION-ENGINE-R801.4).
//!
//! The ledger is not a question family, so its table is not keyed by a
//! question kind; `code_registry::resolve` reads it beside the shared codes. A code is
//! returned before any ledger row is written.

use medulla_method_contract::refusal_code::RefusalCode;

/// A record `tenant` differs from the verified tenant.
pub const USAGE_UNKNOWN_TENANT: RefusalCode = RefusalCode::new("USAGE_UNKNOWN_TENANT");
/// A wire count is negative.
pub const USAGE_NEGATIVE_COUNT: RefusalCode = RefusalCode::new("USAGE_NEGATIVE_COUNT");
/// `tokens_cached` exceeds `tokens_in`.
pub const USAGE_CACHED_EXCEEDS_INPUT: RefusalCode = RefusalCode::new("USAGE_CACHED_EXCEEDS_INPUT");
/// The batch exceeds `usage.max_batch`.
pub const USAGE_BATCH_TOO_LARGE: RefusalCode = RefusalCode::new("USAGE_BATCH_TOO_LARGE");
/// A `content_digest` is not 64 lowercase hex characters.
pub const USAGE_BAD_DIGEST: RefusalCode = RefusalCode::new("USAGE_BAD_DIGEST");
/// The reasoning part of a record does not fit the call.
pub const USAGE_REASONING_INVALID: RefusalCode = RefusalCode::new("USAGE_REASONING_INVALID");
/// A new price entry starts at or before the latest entry of its key with other prices.
pub const PRICE_WINDOW_OVERLAP: RefusalCode = RefusalCode::new("PRICE_WINDOW_OVERLAP");
/// A read cursor is not hex, not UTF-8, or names a key outside the verified tenant.
pub const USAGE_BAD_CURSOR: RefusalCode = RefusalCode::new("USAGE_BAD_CURSOR");
/// The ledger store failed; nothing was written.
pub const USAGE_STORE_FAILED: RefusalCode = RefusalCode::new("USAGE_STORE_FAILED");

/// The usage ledger's own refusal codes.
pub const REFUSALS: &[RefusalCode] = &[
    PRICE_WINDOW_OVERLAP,
    USAGE_BAD_CURSOR,
    USAGE_BAD_DIGEST,
    USAGE_BATCH_TOO_LARGE,
    USAGE_CACHED_EXCEEDS_INPUT,
    USAGE_NEGATIVE_COUNT,
    USAGE_REASONING_INVALID,
    USAGE_STORE_FAILED,
    USAGE_UNKNOWN_TENANT,
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decision::code_registry;
    use medulla_decision_statistical_types::decision::codes;

    #[test]
    fn usage_codes_are_registered_and_distinct() {
        for code in REFUSALS {
            assert_eq!(code_registry::resolve(code.as_str()), Some(*code));
            assert!(!codes::SHARED.contains(code));
        }
        let unique: std::collections::BTreeSet<_> = REFUSALS.iter().collect();
        assert_eq!(unique.len(), REFUSALS.len());
    }
}
