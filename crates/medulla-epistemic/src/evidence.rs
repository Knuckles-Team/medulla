//! Governed multimodal evidence citation resolution, and the research-verdict
//! mapping (MEDULLA-LEAN-JUSTIFICATION-R006).
//!
//! Evidence-bearing graph nodes store one complete `evidence_locus` property. The
//! resolver never synthesizes identity, source, policy, or derivation fields from
//! raw node metadata; malformed or incomplete loci are absent from the citation
//! graph.
//!
//! The verdict mapping is one total, additive function from the research
//! verdict taxonomy to the epistemic layer's evidence class: PROVEN
//! (`EvidenceClass::Proof`) is granted only by a verified proof (R003/R005),
//! never by a verdict; a contradiction enters as evidence and a proposal only
//! (the R034 authority), never as an automatic retraction.

use std::collections::{HashSet, VecDeque};

use medulla_modality::EvidenceLocus;
use medulla_types::evidence_class::EvidenceClass;
use serde::{Deserialize, Serialize};

use crate::adapter::BeliefGraph;
use crate::model::{EdgeKind, JustificationGraph};

/// Decode the sole stored evidence representation from an already-decoded node.
pub(crate) fn decode_locus(parsed: Option<&serde_json::Value>) -> Option<EvidenceLocus> {
    let value = parsed?.get("evidence_locus")?;
    serde_json::from_value::<EvidenceLocus>(value.clone())
        .ok()
        .filter(|locus| locus.validate().is_ok())
}

/// One evidence-bearing node reached while explaining a claim.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EvidenceCitation {
    pub evidence_id: String,
    pub kind: EdgeKind,
    pub locus: EvidenceLocus,
}

/// Resolve one evidence node's governed locus directly.
pub fn resolve_locus(bg: &BeliefGraph, evidence_id: &str) -> Option<EvidenceLocus> {
    bg.evidence_loci.get(evidence_id).cloned()
}

/// Resolve every governed locus that transitively bears on `claim_id`.
pub fn evidence_citations(bg: &BeliefGraph, claim_id: &str) -> Vec<EvidenceCitation> {
    let mut citations = Vec::new();
    let mut visited: HashSet<String> = HashSet::new();
    let mut queue: VecDeque<(String, usize)> = VecDeque::new();
    visited.insert(claim_id.to_string());
    queue.push_back((claim_id.to_string(), 0));

    while let Some((id, depth)) = queue.pop_front() {
        if depth >= crate::propagate::MAX_EXPLAIN_DEPTH {
            continue;
        }
        let Some(incoming) = bg.in_edges.get(&id) else {
            continue;
        };
        for (source, kind) in incoming {
            if !visited.insert(source.clone()) {
                continue;
            }
            if let Some(locus) = bg.evidence_loci.get(source) {
                citations.push(EvidenceCitation {
                    evidence_id: source.clone(),
                    kind: *kind,
                    locus: locus.clone(),
                });
            }
            queue.push_back((source.clone(), depth + 1));
        }
    }

    citations
}

/// Resolve citations for the root of an existing justification graph.
pub fn justification_citations(
    bg: &BeliefGraph,
    graph: &JustificationGraph,
) -> Vec<EvidenceCitation> {
    evidence_citations(bg, &graph.root.claim)
}

/// The research verdict taxonomy (MEDULLA-LEAN-JUSTIFICATION-R006): the
/// verdicts a research claim carries, each mapping to exactly one evidence
/// class through [`verdict_evidence_class`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ResearchVerdict {
    /// An established finding: converged, replicated empirical support.
    Established,
    /// An active research frontier: provisional, still moving.
    ActiveFrontier,
    /// A finding that has not been replicated.
    Unreplicated,
    /// Excluded by a conservation law: an empirical constraint, not a proof.
    ExcludedByConservation,
    /// A non-falsifiable statement: no empirical evidence can decide it.
    NonFalsifiable,
    /// A conjecture.
    Conjecture,
    /// A prediction.
    Prediction,
}

impl ResearchVerdict {
    /// Every verdict the taxonomy defines — the mapping's total domain.
    pub const ALL: [Self; 7] = [
        Self::Established,
        Self::ActiveFrontier,
        Self::Unreplicated,
        Self::ExcludedByConservation,
        Self::NonFalsifiable,
        Self::Conjecture,
        Self::Prediction,
    ];
}

/// One total, additive mapping from the research verdict taxonomy to the
/// epistemic layer's evidence class (MEDULLA-LEAN-JUSTIFICATION-R006):
/// every verdict maps to exactly one class, and the mapping is the ONE
/// verdict-class surface — no second mapping, no second class type.
///
/// Total: every verdict in [`ResearchVerdict::ALL`] has a class.
/// Additive: `PROVEN` (`EvidenceClass::Proof`) is granted only by a verified
/// proof (R003/R005) — the mapping NEVER grants it; the prover never upgrades
/// testimony, empirical, or contested classes through a verdict; and a missing
/// proof never downgrades a claim to false or to any refuted class (the
/// codomain is exactly the empirical and claim classes — `EvidenceClass` has
/// no refuted variant, and the mapping never leaves those two).
pub fn verdict_evidence_class(verdict: ResearchVerdict) -> EvidenceClass {
    match verdict {
        // An established finding and a conservation exclusion rest on
        // converged empirical constraint: the empirical class.
        ResearchVerdict::Established | ResearchVerdict::ExcludedByConservation => {
            EvidenceClass::Observation
        }
        // Everything else is a claim: frontier activity, unreplicated
        // findings, non-falsifiable statements, conjectures, predictions.
        ResearchVerdict::ActiveFrontier
        | ResearchVerdict::Unreplicated
        | ResearchVerdict::NonFalsifiable
        | ResearchVerdict::Conjecture
        | ResearchVerdict::Prediction => EvidenceClass::Claim,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::propagate::explain_belief;
    use crate::AuthorityPolicy;
    use medulla_modality::{
        DerivationId, EvidenceAddress, EvidenceLocusId, OccurrenceId, OpaqueRef, ResourceId,
    };

    fn r(namespace: &str, suffix: u8) -> OpaqueRef {
        OpaqueRef::scoped(namespace, &format!("00000000000000{suffix:02x}")).unwrap()
    }

    fn page_locus(page: u32, suffix: u8) -> EvidenceLocus {
        EvidenceLocus {
            id: EvidenceLocusId::from_token(&format!("00000000000000{suffix:02x}")).unwrap(),
            subject: ResourceId::Occurrence(
                OccurrenceId::from_token(&format!("00000000000001{suffix:02x}")).unwrap(),
            ),
            address: EvidenceAddress::PageRegion {
                page,
                x: 10.0,
                y: 20.0,
                width: 100.0,
                height: 40.0,
            },
            policy_ref: r("policy", suffix),
            derivation_ref: DerivationId::from_token(&format!("00000000000002{suffix:02x}"))
                .unwrap(),
        }
    }

    #[test]
    fn decode_requires_a_complete_valid_locus() {
        let locus = page_locus(4, 1);
        let value = serde_json::json!({
            "confidence": 0.8,
            "evidence_locus": serde_json::to_value(&locus).unwrap()
        });
        assert_eq!(decode_locus(Some(&value)), Some(locus));
        assert_eq!(
            decode_locus(Some(&serde_json::json!({"confidence": 0.8}))),
            None
        );
    }

    #[test]
    fn resolve_locus_is_a_direct_lookup() {
        let locus = page_locus(4, 1);
        let graph =
            BeliefGraph::from_parts([("evidence-1", 0.9)], Vec::<(&str, &str, EdgeKind)>::new())
                .with_evidence_locus("evidence-1", locus.clone());

        assert_eq!(resolve_locus(&graph, "evidence-1"), Some(locus));
        assert_eq!(resolve_locus(&graph, "absent"), None);
    }

    #[test]
    fn citations_resolve_direct_and_transitive_loci() {
        let direct = page_locus(4, 1);
        let transitive = page_locus(7, 2);
        let graph = BeliefGraph::from_parts(
            [("claim-1", 0.5), ("evidence-1", 0.9), ("evidence-2", 0.8)],
            [
                ("evidence-1", "claim-1", EdgeKind::Supports),
                ("evidence-2", "evidence-1", EdgeKind::Supports),
            ],
        )
        .with_evidence_locus("evidence-1", direct.clone())
        .with_evidence_locus("evidence-2", transitive.clone());

        let citations = evidence_citations(&graph, "claim-1");
        assert_eq!(citations.len(), 2);
        assert_eq!(citations[0].locus, direct);
        assert_eq!(citations[1].locus, transitive);

        let justification = explain_belief(&graph, "claim-1", &AuthorityPolicy::default());
        assert_eq!(justification_citations(&graph, &justification), citations);
    }

    #[test]
    fn citations_do_not_fabricate_missing_loci() {
        let graph = BeliefGraph::from_parts(
            [("claim-1", 0.5), ("evidence-1", 0.9)],
            [("evidence-1", "claim-1", EdgeKind::Supports)],
        );
        assert!(evidence_citations(&graph, "claim-1").is_empty());
    }

    // spec: MEDULLA-LEAN-JUSTIFICATION-R006
    #[test]
    fn verdict_mapping_is_total_and_additive() {
        // TOTAL: every verdict maps to exactly one class.
        let expected = [
            (ResearchVerdict::Established, EvidenceClass::Observation),
            (ResearchVerdict::ActiveFrontier, EvidenceClass::Claim),
            (ResearchVerdict::Unreplicated, EvidenceClass::Claim),
            (
                ResearchVerdict::ExcludedByConservation,
                EvidenceClass::Observation,
            ),
            (ResearchVerdict::NonFalsifiable, EvidenceClass::Claim),
            (ResearchVerdict::Conjecture, EvidenceClass::Claim),
            (ResearchVerdict::Prediction, EvidenceClass::Claim),
        ];
        assert_eq!(ResearchVerdict::ALL.len(), expected.len());
        for (verdict, class) in expected {
            assert_eq!(verdict_evidence_class(verdict), class);
        }

        // PROVEN is granted only by a verified proof (R003/R005): the mapping
        // never grants the proof class, and its codomain never leaves the
        // empirical and claim classes — a missing proof never downgrades a
        // claim to false or to any refuted class (EvidenceClass has no
        // refuted variant).
        for verdict in ResearchVerdict::ALL {
            let class = verdict_evidence_class(verdict);
            assert_ne!(class, EvidenceClass::Proof);
            assert!(matches!(
                class,
                EvidenceClass::Observation | EvidenceClass::Claim
            ));
        }

        // ADDITIVE: a testimony-class claim with no proof stays testimony.
        // Under the existing weakest-class composition (belief revision's
        // `.max()` over the evidence classes), no verdict's class strengthens
        // a Claim-class claim: the mapped class joins the evidence, the
        // weakest class is unchanged.
        for verdict in ResearchVerdict::ALL {
            assert_eq!(
                EvidenceClass::Claim.max(verdict_evidence_class(verdict)),
                EvidenceClass::Claim,
                "a verdict never upgrades a testimony-class claim"
            );
        }

        // CONTRADICTION: a proof that contradicts a recorded belief enters as
        // evidence and a proposal only — the R034 authority is the ONE
        // retraction surface, and a proposal never retracts.
        #[cfg(feature = "epistemic-tms")]
        {
            // ev attacks x, x attacks c: a genuine contradiction over c's
            // status — the shape a PROVEN proof contradicting a recorded
            // belief enters as.
            let bg = BeliefGraph::from_parts(
                [("ev", 0.9), ("x", 0.5), ("c", 0.5)],
                [
                    ("ev", "x", EdgeKind::Attacks),
                    ("x", "c", EdgeKind::Attacks),
                ],
            );
            let policy = AuthorityPolicy::default();
            assert!(crate::tms::is_skeptically_accepted(&bg, "c"));

            // Resolving the contradiction is a read-only PROPOSAL: the
            // minimal evidence set that would flip `c`, taken by immutable
            // reference — never an automatic retraction.
            let proposal = crate::query::what_evidence_would_change_this(&bg, "c", &policy)
                .expect("a contradiction over c yields a minimal flip proposal");
            assert!(!proposal.evidence_ids.is_empty());

            // The graph is untouched: no automatic retraction ran.
            assert!(
                crate::tms::is_skeptically_accepted(&bg, "c"),
                "a proposal must not retract: c is still grounded-accepted"
            );
        }
    }
}
