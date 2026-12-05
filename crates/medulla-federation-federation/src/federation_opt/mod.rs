//! The federation optimizer (CONCEPT:MEDULLA-KG.query.query-federation, EH-563; design:
//! `plans/refactor/architecture/FEDERATION-OPTIMIZER-DESIGN.md`).
//!
//! A foreign leaf (`Op::ForeignScan`, `Op::Foreign`) no longer means "fetch the whole
//! source, then evaluate locally". The optimizer lowers it to a [`RemoteRequest`] that
//! carries only what the source can evaluate — declared by its [`SourceCapabilities`] — and
//! keeps the rest as the local residual:
//!
//!  * **bind join** — a `ForeignScan { join: true }` over a non-empty local candidate set
//!    sends the local ids as batched key lookups (AIMD-sized batches, learned fallback)
//!    instead of fetching the source; the local intersect still decides the result;
//!  * **LIMIT propagation** — a source op immediately followed by `Limit k` asks the source
//!    for `k` rows (refilling from a full fetch when de-duplication leaves fewer);
//!  * **pagination** — a paged HTTP source is read to its end (or the limit/budget), never
//!    silently truncated to page one.
//!
//! Every query runs under a [`FederationBudget`] (typed refusal, never partial rows) and
//! records a [`FragmentTrace`] per remote fragment for EXPLAIN/PROFILE. Pushed requests only
//! ever NARROW what is fetched from sources the caller's own registry resolved.
//! `MEDULLA_FEDERATION_OPT=0` restores the naive full-fetch path (the equivalence
//! oracle).

mod accel;
pub mod capability;
mod columns;
pub(crate) mod oq2;
pub fn enabled() -> bool {
    !matches!(
        std::env::var("MEDULLA_FEDERATION_OPT").ok().as_deref(),
        Some("0")
    )
}
pub fn explain_source(op: &medulla_query_types::wire::Op) -> Option<String> {
    let identity = match op {
        medulla_query_types::wire::Op::Foreign { name } => {
            remote::Identity::of_spec(&ForeignSourceSpec::Named { name: name.clone() }, None)
        }
        medulla_query_types::wire::Op::ForeignScan { source, .. } => {
            remote::Identity::of_spec(source, None)
        }
        _ => return None,
    };
    Some(trace::redacted_label(&identity.label))
}
pub fn foreign_source_rows(
    spec: &ForeignSourceSpec,
    registry: Option<&ForeignSourceRegistry>,
) -> Result<RowSet, String> {
    match spec {
        ForeignSourceSpec::Named { name } => {
            let registry = registry.ok_or_else(|| {
                format!(
                    "federation: Op::ForeignScan names foreign source '{name}' but no \
                     ForeignSourceRegistry is attached to the PlanCtx \
                     (CONCEPT:MEDULLA-KG.query.symmetric-foreign-scan)"
                )
            })?;
            registry.resolve(name)
        }
        other => crate::federation::source_for(other).fetch(),
    }
}
pub(crate) fn fuse_foreign(input: RowSet, foreign: RowSet, join: bool) -> RowSet {
    if join && !input.is_empty() {
        let keep = foreign.id_set();
        input.intersect_keep_order(&keep)
    } else {
        foreign
    }
}

/// Is the federation optimizer active? True unless `MEDULLA_FEDERATION_OPT=0`.

/// The plan-only source identity for EXPLAIN. This uses the same fingerprint as
/// execution while omitting registered names, URLs, DSNs and credentials.

/// Resolve a foreign [`ForeignSourceSpec`] to ALL of its rows through the single leaf-source
/// seam (CONCEPT:MEDULLA-KG.query.symmetric-foreign-scan) — the naive full fetch. A `Named` spec
/// resolves through the `registry` on the `PlanCtx` (a clean typed error if none is
/// attached); every self-describing spec resolves via [`crate::federation::source_for`].

/// Fuse a foreign RowSet with the local candidate set the SAME way for EVERY foreign kind:
/// `join=false` ⇒ the foreign rows REPLACE the input (a pure source); `join=true` ⇒
/// intersect keyed on id, preserving the input's order (a foreign∩local JOIN). An empty
/// input under `join=true` keeps the source behaviour (MEDULLA-405: an empty intermediate
/// re-seeds).
