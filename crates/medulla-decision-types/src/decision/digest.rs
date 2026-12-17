//! The one digest scheme the decision surface uses.
//!
//! `sha256(domain ‖ 0x00 ‖ compact-JSON(value))`, rendered `sha256:<hex>`. It
//! is the scheme the solver certificate already uses, and Python reproduces it
//! with `json.dumps(..., separators=(",", ":"), ensure_ascii=False)` over the
//! same model in field order. Every value it is applied to holds no float and
//! no non-string map key, so its JSON encoding is a pure function of the value.

use serde::Serialize;

use super::record::{CandidateFacts, DecisionInputs, DecisionRecord};
use super::statistical::StatisticalDecisionRecord;
use medulla_agent_types::agent_library::AgentLibraryLifecycle;
use medulla_query_types::solve_scalar::{digest_text, DIGEST_TEXT_PREFIX};

/// Domain of a verifier receipt (MEDULLA-DECISION-ENGINE-R138.100.2).
pub const VERIFIER_RECEIPT_DIGEST_DOMAIN: &str = "medulla/verifier-receipt/v1";

/// The digest a caller states for a verifier receipt: over the whole receipt,
/// its header and every case.
pub fn verifier_receipt_digest(
    receipt: &medulla_decision_statistical_types::decision::verifier_receipt::VerifierReceipt,
) -> String {
    digest_text(VERIFIER_RECEIPT_DIGEST_DOMAIN, receipt)
}

/// Domain of an assembly decision record. Revision 3: the digest no longer covers
/// `created_at_ms` (revision 1 did), so a record digested under the earlier domain can
/// never be mistaken for one digested under this one. (`v2` is the statistical record's
/// domain below, so the assembly record's revision skips it.)
pub const DECISION_RECORD_DIGEST_DOMAIN: &str = "eg/decision-record/v3";
/// Domain of a v2 (statistical) decision record.
pub const STATISTICAL_RECORD_DIGEST_DOMAIN: &str = "eg/decision-record/v2";
/// Domain of a decision's input set.
pub const DECISION_INPUTS_DIGEST_DOMAIN: &str = "eg/decision-inputs/v1";
/// Domain of the candidate catalog a decision was taken against.
pub const DECISION_CATALOG_DIGEST_DOMAIN: &str = "eg/decision-catalog/v1";
/// Domain of a distilled trajectory's derivation (MEDULLA-DECISION-ENGINE-R753.751).
pub const TRAJECTORY_DERIVATION_DIGEST_DOMAIN: &str = "eg/trajectory-derivation/v1";
/// Domain of a verified trace (MEDULLA-DECISION-ENGINE-R753.751).
pub const STEP_TRACE_DIGEST_DOMAIN: &str = "eg/step-trace/v1";
/// Domain of a local-model certification attestation body
/// (MEDULLA-DECISION-ENGINE-R142.100).
pub const LOCAL_CERTIFICATION_DIGEST_DOMAIN: &str = "eg/local-certification/v1";
/// Domain of a held run output proposal critique (MEDULLA-DECISION-ENGINE-R038.6).
pub const HELD_ITEM_CRITIQUE_DIGEST_DOMAIN: &str = "eg/held-item-critique/v1";

/// One catalog member, as the catalog digest sees it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
struct CatalogMember<'a> {
    component_id: &'a str,
    definition_digest: &'a str,
    lifecycle: AgentLibraryLifecycle,
}

/// The digest of one assembly record.
///
/// Computed over the record with its own `record_digest` AND `record_id`
/// fields cleared: the id is minted from the digest, so both are derived from
/// the rest of the record and neither can be an input to it. `created_at_ms` is
/// cleared too: it is recorded and never read by the math (`record.rs`), so two
/// assemblies of one request on one library digest alike whatever the clock said.
pub fn record_digest(record: &DecisionRecord) -> String {
    let mut subject = record.clone();
    subject.record_digest = String::new();
    subject.record_id = String::new();
    subject.created_at_ms = 0;
    digest_text(DECISION_RECORD_DIGEST_DOMAIN, &subject)
}

/// Domain of the assembly record digest before revision 3, which covered `created_at_ms`.
/// Kept only to name the cause of a refusal: a record sealed under it is not verified.
pub const RETIRED_DECISION_RECORD_DIGEST_DOMAIN: &str = "eg/decision-record/v1";

/// Whether `stored` is the digest a pre-revision-3 engine sealed `record` with. A store
/// written by such an engine holds records this engine does not verify; a reader that finds
/// its digest does not re-check uses this to refuse with the cause, not as a verification.
pub fn sealed_under_retired_domain(record: &DecisionRecord, stored: &str) -> bool {
    let mut subject = record.clone();
    subject.record_digest = String::new();
    subject.record_id = String::new();
    digest_text(RETIRED_DECISION_RECORD_DIGEST_DOMAIN, &subject) == stored
}

/// The durable component id a record with `record_digest` is committed as:
/// `"decision:" + hex`.
pub fn record_id(record_digest: &str) -> String {
    let hex = record_digest
        .strip_prefix(DIGEST_TEXT_PREFIX)
        .unwrap_or(record_digest);
    format!(
        "{}{hex}",
        crate::decision::request::DECISION_COMPONENT_ID_PREFIX
    )
}

/// The digest of one statistical record, cleared the same way.
pub fn statistical_record_digest(record: &StatisticalDecisionRecord) -> String {
    let mut subject = record.clone();
    subject.record_digest = String::new();
    digest_text(STATISTICAL_RECORD_DIGEST_DOMAIN, &subject)
}

/// The digest of a decision's input set.
pub fn inputs_digest(inputs: &DecisionInputs) -> String {
    digest_text(DECISION_INPUTS_DIGEST_DOMAIN, inputs)
}

/// The digest of the candidate catalog a decision was taken against.
///
/// Sorted here rather than trusted from the caller: the catalog is read from a
/// store whose iteration order is an implementation detail, and a digest that
/// depended on it would be a compare-and-set that fails at random.
pub fn catalog_digest(members: &[(&str, &str, AgentLibraryLifecycle)]) -> String {
    let mut sorted: Vec<CatalogMember<'_>> = members
        .iter()
        .map(
            |(component_id, definition_digest, lifecycle)| CatalogMember {
                component_id,
                definition_digest,
                lifecycle: *lifecycle,
            },
        )
        .collect();
    sorted.sort_unstable_by_key(|member| (member.component_id, member.definition_digest));
    digest_text(DECISION_CATALOG_DIGEST_DOMAIN, &sorted)
}

/// The catalog digest of a candidate list: `(id, definition digest,
/// lifecycle)` of each candidate. The one place both the assembly read and
/// the commit's compare-and-set compute it.
pub fn candidates_catalog_digest(candidates: &[CandidateFacts]) -> String {
    let members: Vec<_> = candidates
        .iter()
        .map(|candidate| {
            (
                candidate.component_id.as_str(),
                candidate.definition_digest.as_str(),
                candidate.lifecycle,
            )
        })
        .collect();
    catalog_digest(&members)
}

/// Domain of a thought-search best path (MEDULLA-DECISION-ENGINE-R750.751).
pub const THOUGHT_PATH_DIGEST_DOMAIN: &str = "eg/thought-path/v1";

/// The digest of a root-to-best thought path: its node ids and scores, in
/// path order.
pub fn thought_path_digest(
    path: &[(
        u32,
        medulla_decision_statistical_types::decision::numeric::QuantisedValue,
    )],
) -> String {
    digest_text(THOUGHT_PATH_DIGEST_DOMAIN, &path)
}

/// The hex tail of a `sha256:<hex>` digest.
fn hex_tail(digest: String) -> String {
    digest
        .strip_prefix(DIGEST_TEXT_PREFIX)
        .map(str::to_string)
        .unwrap_or(digest)
}

/// SHA-256 of the sorted source ids joined by newlines, domain-separated,
/// as 64 lowercase hex characters (MEDULLA-DECISION-ENGINE-R753.751).
pub fn trajectory_derivation_digest(sorted_ids: &[String]) -> String {
    hex_tail(digest_text(
        TRAJECTORY_DERIVATION_DIGEST_DOMAIN,
        &sorted_ids.join("\n"),
    ))
}

/// SHA-256 of the step digests in trace order, domain-separated, as 64
/// lowercase hex characters (MEDULLA-DECISION-ENGINE-R753.751).
pub fn step_trace_digest(step_digests: &[&str]) -> String {
    hex_tail(digest_text(STEP_TRACE_DIGEST_DOMAIN, &step_digests))
}
