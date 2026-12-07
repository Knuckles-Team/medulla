//! `Method::JustifyClaim` (MEDULLA-LEAN-JUSTIFICATION-R002/R003): the served
//! machine-check of one claim through the engine's ONE justification source.
//!
//! The handler is a pure pass-through over [`medulla_prover::dispatch`]: the
//! request carries the claim's identity and formalized content, the dispatch
//! refuses every non-formalized shape `CLAIM_NOT_DECIDABLE` without a backend
//! invocation (the claim's evidence class is left unchanged), and a checked
//! theorem is bound as the R006 proof contract (`{claim_id, proof}`) under
//! the engine's serving generation. A refusal is the typed `Response::err`
//! code — never a result and never a silent downgrade; a claim left
//! unjustified keeps its prior state (R001/R004, plan decision D4).
//!
//! The handler writes nothing: justification recording rides the existing
//! epistemic claim-state surface (`Method::Claims`' proof receipt), which
//! stays the single writer of claim state (MEDULLA-DECISION-ENGINE-R652.3).
//! The serving generation is the engine's OCC write-version scalar — the
//! same primitive the read paths bind scopes to (`uql_statement.rs`,
//! `dispatch.rs`); R006's "schema and index generation" has no scalar
//! primitive in the engine, and this is the generation counter reads already
//! key staleness on.
//!
//! Gated `epistemic` (same build-tier fallback convention as `CausalVerify`):
//! a build without the feature answers the dispatch "not available in this
//! build" catch-all, and the wire stays compatible.

use medulla_graph_core::graph::GraphCore;
use medulla_protocol_types::protocol::Response;
use medulla_protocol_types::protocol::ResultPayload;
use medulla_prover::dispatch::{dispatch, Claim, ClaimContent, DispatchOutcome};
use medulla_prover::{bind_proof, production_backend, ProverRefusal, ProverRefusalCode};
use medulla_query_types::justify_wire::{JustifyClaimContent, JustifyClaimResult};
use medulla_types::evidence_class::EvidenceClass;

/// Serve one `JustifyClaim` for the request graph.
///
/// `generation` is the caller's asserted serving generation: when it differs
/// from the engine's current serving generation the request refuses
/// `PROOF_GENERATION_STALE` (the R006 refusal) BEFORE any backend work — a
/// stale generation never silently drops the claim to unproven (R003). When
/// absent, the check runs fresh and the bound proof names the current
/// serving generation.
pub fn handle_justify_claim(
    req_id: u64,
    claim_id: &str,
    content: &JustifyClaimContent,
    generation: Option<&str>,
    core: &GraphCore,
) -> Response {
    // The serving generation: the engine's OCC write-version scalar.
    let serving = core.version().to_string();

    // R006: the serving generation differs from the checked (asserted) one —
    // refuse before any backend work; the refusal is the typed code, and the
    // claim's prior justification state is untouched (never a silent
    // downgrade, R003).
    if let Some(asserted) = generation.filter(|asserted| asserted != &serving) {
        return Response::err(
            req_id,
            ProverRefusal::with_detail(
                ProverRefusalCode::ProofGenerationStale,
                format!(
                    "the asserted generation {asserted} differs from the serving generation {serving}"
                ),
            )
            .to_string(),
        );
    }

    // The one backend: the production registry installs the single Lean
    // adapter lazily; with the pin absent the adapter refuses every check
    // `PROVER_UNAVAILABLE` and the engine serves prior justification state
    // unchanged (R001/D4). The registry's slot is never empty on this route.
    let Some(backend) = production_backend() else {
        return Response::err(req_id, ProverRefusal::unavailable().to_string());
    };

    let claim_content = claim_content_of(content);
    let decision = dispatch(
        backend.as_ref(),
        &Claim {
            claim_id,
            // A claim presented for justification is a claim: the class the
            // epistemic layer holds travels through dispatch unchanged, and
            // this pure pass never writes it (R002/T-005).
            evidence_class: EvidenceClass::Claim,
            content: &claim_content,
        },
        medulla_work_types::scheduler_config::reasoning_knobs().prover_max_steps,
    );

    match decision.outcome {
        // The kernel checked the theorem: bind it as the R006 proof under
        // the serving generation (R003). A partial check never binds — it
        // fails closed with the code that accompanies every partial proof
        // (R004, plan decision D4).
        DispatchOutcome::Checked(check) => match bind_proof(&check, &serving) {
            Ok(proof) => Response::ok(
                req_id,
                ResultPayload::of::<medulla_protocol_types::result_contract::query::JustifyClaim>(
                    JustifyClaimResult {
                        claim_id: claim_id.to_string(),
                        proof,
                    },
                ),
            ),
            Err(refusal) => Response::err(req_id, refusal.to_string()),
        },
        // R004: budget exhaustion fails closed with the typed code; the
        // partial proof never binds and never surfaces — a refusal is never
        // a result (D4), and the claim keeps its prior justification state.
        DispatchOutcome::BudgetExhausted { refusal, .. } => {
            Response::err(req_id, refusal.to_string())
        }
        // Testimony, empirical measurement, unformalized natural language:
        // `CLAIM_NOT_DECIDABLE`, the class unchanged (R002/T-005). The
        // backend's own refusals keep their typed codes (`PROVER_UNAVAILABLE`,
        // `PROOF_DIGEST_MISMATCH`) and the prior justification state is served
        // unchanged (R001/R004).
        DispatchOutcome::NotDecidable(refusal) | DispatchOutcome::Refused(refusal) => {
            Response::err(req_id, refusal.to_string())
        }
    }
}

/// The wire content into the dispatch pass's content shape — the one
/// formalization the backend admits is the reviewed theorem; every other
/// shape stays out of the prover path (R002).
fn claim_content_of(content: &JustifyClaimContent) -> ClaimContent {
    match content {
        JustifyClaimContent::Theorem {
            theorem_statement,
            proof_artifact,
        } => ClaimContent::Theorem {
            theorem_statement: theorem_statement.clone(),
            proof_artifact: proof_artifact.clone(),
        },
        JustifyClaimContent::Testimony => ClaimContent::Testimony,
        JustifyClaimContent::Measurement => ClaimContent::Measurement,
        JustifyClaimContent::NaturalLanguage => ClaimContent::NaturalLanguage,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: MEDULLA-LEAN-JUSTIFICATION-R003
    // The wire content maps onto the dispatch pass's content shape without
    // loss: only the reviewed theorem reaches the backend; every other shape
    // stays out of the prover path (R002).
    #[test]
    fn wire_content_maps_onto_the_dispatch_content() {
        assert_eq!(
            claim_content_of(&JustifyClaimContent::Theorem {
                theorem_statement: "2 + 2 = 4".to_string(),
                proof_artifact: "rfl".to_string(),
            }),
            ClaimContent::Theorem {
                theorem_statement: "2 + 2 = 4".to_string(),
                proof_artifact: "rfl".to_string(),
            }
        );
        assert!(!claim_content_of(&JustifyClaimContent::Testimony).is_backend_admitted());
        assert!(!claim_content_of(&JustifyClaimContent::Measurement).is_backend_admitted());
        assert!(!claim_content_of(&JustifyClaimContent::NaturalLanguage).is_backend_admitted());
        assert!(claim_content_of(&JustifyClaimContent::Theorem {
            theorem_statement: "2 + 2 = 4".to_string(),
            proof_artifact: "rfl".to_string(),
        })
        .is_backend_admitted());
    }
}
