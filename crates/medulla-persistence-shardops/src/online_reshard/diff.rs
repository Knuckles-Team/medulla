//! [`compute_delta`]'s per-table diff halves, split out of `online_reshard.rs` itself
//! so the parent file's KISS `lines_per_file`/`functions_per_file`/`statements_per_file`
//! budget has room for the graft/reshard/migration machinery it still owns.

use super::*;

/// The audit half of [`compute_delta`], under `security`: the entries with a seq beyond the
/// bulk's tail. Split out so
/// `compute_delta` stays under the complexity cap.
pub(super) fn diff_audit(bulk: &RawGraphRows, latest: &RawGraphRows, delta: &mut RawGraphDelta) {
    #[cfg(feature = "security")]
    {
        let base_audit_max = bulk.audit.iter().map(|(seq, _)| *seq).max();
        for (seq, blob) in &latest.audit {
            if base_audit_max.is_none_or(|m| *seq > m) {
                delta.upsert_audit.push((*seq, blob.clone()));
            }
        }
    }
}
