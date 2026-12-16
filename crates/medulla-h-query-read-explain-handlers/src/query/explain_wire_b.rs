use super::*;

#[cfg(feature = "epistemic-tms")]
pub fn resolve_conflict_wire(
    node_ids: &[String],
    semantics: &str,
    view: &medulla_graph_core::graph::GraphView,
) -> Result<medulla_protocol_types_result_contract::support_03::ResolveConflictResult, String> {
    let bg = medulla_epistemic::BeliefGraph::from_graph_view(view);
    let bg = restrict_belief_graph_to_component(&bg, node_ids);

    let (extension_sets, surviving, defeated, undecided): ConflictClassification = match semantics {
        "grounded" => resolve_conflict_grounded(&bg, node_ids),
        "preferred" | "stable" => {
            resolve_conflict_preferred_or_stable(&bg, node_ids, semantics == "preferred")
        }
        other => {
            return Err(format!(
                "ResolveConflict: unknown semantics '{other}' (expected \
                 grounded|preferred|stable)"
            ));
        }
    };

    // `extension_sets` reports each computed extension PROJECTED onto the caller's
    // requested `node_ids` — matching the scope `surviving`/`defeated`/`undecided`
    // already use. `BeliefGraph::from_graph_view` necessarily builds the argumentation
    // framework off every argument in the graph (Dung semantics need the whole attack
    // topology to compute an extension correctly), so an unfiltered extension would
    // leak every OTHER unattacked claim in the graph (which is trivially always "in"
    // any extension) into a response about a specific, caller-named conflict — turning
    // a targeted 3-argument query into a whole-graph dump. Filtering to `node_ids`
    // keeps the extension's SET MEMBERSHIP semantics for the queried arguments intact
    // (an id here really is in that extension) while not describing arguments the
    // caller never asked about.
    Ok(
        medulla_protocol_types_result_contract::support_03::ResolveConflictResult {
            semantics: semantics.to_string(),
            surviving,
            defeated,
            undecided,
            extension_sets: extension_sets
                .into_iter()
                .map(|e| e.into_iter().filter(|id| node_ids.contains(id)).collect())
                .collect(),
        },
    )
}

/// The `"grounded"` arm of [`resolve_conflict_wire`]: each queried id is
/// `surviving` (in the grounded extension), `defeated` (attacked by some member of
/// it), or `undecided` (neither).
#[cfg(feature = "epistemic-tms")]
pub fn resolve_conflict_grounded(
    bg: &medulla_epistemic::BeliefGraph,
    node_ids: &[String],
) -> ConflictClassification {
    let grounded = medulla_epistemic::grounded_extension(bg);
    let mut surviving = Vec::new();
    let mut defeated = Vec::new();
    let mut undecided = Vec::new();
    for id in node_ids {
        if grounded.contains(id) {
            surviving.push(id.clone());
        } else if medulla_epistemic::augmented_attackers(bg, id)
            .iter()
            .any(|a| grounded.contains(a))
        {
            defeated.push(id.clone());
        } else {
            undecided.push(id.clone());
        }
    }
    (vec![grounded], surviving, defeated, undecided)
}

/// The `"preferred"`/`"stable"` arm of [`resolve_conflict_wire`]: each queried id
/// is `surviving` (in every extension), `defeated` (in no extension), or
/// `undecided` (in some but not all, or there are no extensions at all).
#[cfg(feature = "epistemic-tms")]
pub fn resolve_conflict_preferred_or_stable(
    bg: &medulla_epistemic::BeliefGraph,
    node_ids: &[String],
    preferred: bool,
) -> ConflictClassification {
    let extensions = if preferred {
        medulla_epistemic::preferred_extensions(bg)
    } else {
        medulla_epistemic::stable_extensions(bg)
    };
    let mut surviving = Vec::new();
    let mut defeated = Vec::new();
    let mut undecided = Vec::new();
    for id in node_ids {
        if extensions.is_empty() {
            undecided.push(id.clone());
        } else if extensions.iter().all(|e| e.contains(id)) {
            surviving.push(id.clone());
        } else if extensions.iter().all(|e| !e.contains(id)) {
            defeated.push(id.clone());
        } else {
            undecided.push(id.clone());
        }
    }
    (extensions, surviving, defeated, undecided)
}

/// Restrict `bg` to the weakly-connected component (over ALL its epistemic edges,
/// direction ignored) reachable from `seeds`. Dung argumentation semantics are
/// separable across disconnected components of the attack/support topology -- an
/// argument with no attack/support path to `seeds` cannot influence (or be
/// influenced by) any of them under grounded/preferred/stable semantics -- so this
/// changes nothing about `seeds`' own computed status. It DOES change the argument
/// COUNT `medulla_epistemic::tms` sees: unrestricted, `BeliefGraph::from_graph_view`
/// carries every node in the whole graph as a trivially-unattacked "argument"
/// (`from_graph_view` seeds `priors` from every node, whether or not it
/// participates in any epistemic edge), so a caller-scoped 3-argument query over a
/// graph that happens to also hold dozens of unrelated `Claim`s would otherwise
/// blow `tms::MAX_PREFERRED_ARGUMENTS` and silently fall back to a single
/// (grounded-only) extension -- misclassifying a genuinely credulous id as
/// `defeated` instead of `undecided`. Restricting to the component actually
/// relevant to `seeds` keeps the argument count proportional to the query, not the
/// whole graph.
#[cfg(feature = "epistemic-tms")]
pub fn restrict_belief_graph_to_component(
    bg: &medulla_epistemic::BeliefGraph,
    seeds: &[String],
) -> medulla_epistemic::BeliefGraph {
    let mut adjacency: std::collections::HashMap<&str, Vec<&str>> =
        std::collections::HashMap::new();
    for (target, edges) in &bg.in_edges {
        for (source, _kind) in edges {
            adjacency
                .entry(target.as_str())
                .or_default()
                .push(source.as_str());
            adjacency
                .entry(source.as_str())
                .or_default()
                .push(target.as_str());
        }
    }

    let mut reachable: std::collections::BTreeSet<String> = seeds.iter().cloned().collect();
    let mut stack: Vec<String> = seeds.to_vec();
    while let Some(node) = stack.pop() {
        if let Some(neighbors) = adjacency.get(node.as_str()) {
            for &neighbor in neighbors {
                if reachable.insert(neighbor.to_string()) {
                    stack.push(neighbor.to_string());
                }
            }
        }
    }

    let priors = bg
        .priors
        .iter()
        .filter(|(id, _)| reachable.contains(id.as_str()))
        .map(|(id, confidence)| (id.clone(), *confidence))
        .collect();
    let in_edges = bg
        .in_edges
        .iter()
        .filter(|(target, _)| reachable.contains(target.as_str()))
        .map(|(target, edges)| {
            (
                target.clone(),
                edges
                    .iter()
                    .filter(|(source, _)| reachable.contains(source.as_str()))
                    .cloned()
                    .collect(),
            )
        })
        .collect();
    medulla_epistemic::BeliefGraph {
        priors,
        in_edges,
        ..Default::default()
    }
}

/// `Method::WhatChanged` (EPI-P3-5, L53) — between two transaction times, which beliefs
/// changed and why, over the WHOLE graph (`medulla_epistemic::what_changed`).
#[cfg(feature = "epistemic-tms")]
pub fn what_changed_wire(
    view: &medulla_graph_core::graph::GraphView,
    tx_from: u64,
    tx_to: u64,
) -> medulla_protocol_types_result_contract::support_02::WhatChangedResult {
    let bg = medulla_epistemic::BeliefGraph::from_graph_view(view);
    let policy = medulla_epistemic::AuthorityPolicy::default();
    let changed = medulla_epistemic::what_changed(&bg, tx_from, tx_to, &policy);
    medulla_protocol_types_result_contract::support_02::WhatChangedResult {
        changed: changed
            .iter()
            .map(
                |c| medulla_protocol_types_result_contract::support_02::ChangedBeliefWire {
                    id: c.id.clone(),
                    believed_before: c.believed_before,
                    believed_after: c.believed_after,
                    confidence_before: c.confidence_before,
                    confidence_after: c.confidence_after,
                    evidence_added: c.evidence_added.clone(),
                    evidence_removed: c.evidence_removed.clone(),
                    reason: c.reason.clone(),
                },
            )
            .collect(),
    }
}

/// SURPASS gap-closure ("unify the two evidence resolvers"): map an
/// `medulla_alignment::ResolvedArtifact` onto its wire twin.
#[cfg(all(feature = "evidence-graph", feature = "alignment"))]
pub fn resolved_artifact_wire(
    r: medulla_alignment::ResolvedArtifact,
) -> medulla_protocol_types_result_contract::support_03::ResolvedArtifactWire {
    match r {
        medulla_alignment::ResolvedArtifact::Text {
            subject_ref,
            excerpt,
        } => medulla_protocol_types_result_contract::support_03::ResolvedArtifactWire {
            kind: "text".to_string(),
            subject_ref,
            excerpt: Some(excerpt),
            blob_ref: None,
            note: None,
            reason: None,
        },
        medulla_alignment::ResolvedArtifact::Blob {
            subject_ref,
            blob_ref,
            note,
        } => medulla_protocol_types_result_contract::support_03::ResolvedArtifactWire {
            kind: "blob".to_string(),
            subject_ref,
            excerpt: None,
            blob_ref: Some(blob_ref),
            note: Some(note),
            reason: None,
        },
        medulla_alignment::ResolvedArtifact::Unresolved {
            subject_ref,
            reason,
        } => medulla_protocol_types_result_contract::support_03::ResolvedArtifactWire {
            kind: "unresolved".to_string(),
            subject_ref,
            excerpt: None,
            blob_ref: None,
            note: None,
            reason: Some(unresolved_reason_wire(reason).to_string()),
        },
    }
}

/// Stable, machine-readable string form of `medulla_alignment::UnresolvedReason` for
/// `ResolvedArtifactWire.reason` — the resolver reason-code catalog GOC-05's
/// acceptance gates require ("Attach exact resolver outputs and every
/// unresolved reason code").
#[cfg(all(feature = "evidence-graph", feature = "alignment"))]
pub fn unresolved_reason_wire(reason: medulla_alignment::UnresolvedReason) -> &'static str {
    match reason {
        medulla_alignment::UnresolvedReason::MissingRendition => "missing_rendition",
        medulla_alignment::UnresolvedReason::CodecUnavailable => "codec_unavailable",
        medulla_alignment::UnresolvedReason::PolicyDenied => "policy_denied",
        medulla_alignment::UnresolvedReason::CorruptBytes => "corrupt_bytes",
        medulla_alignment::UnresolvedReason::OutOfRange => "out_of_range",
    }
}

/// X-1 (CONCEPT:MEDULLA-X1) — wire-project an `medulla_epistemic::EvidenceCitation`. `kind`
/// renders the `EdgeKind` via `Debug` (the SAME flat-string convention
/// `JustificationNodeWire::rule` uses for `JustRule`); `locus` reuses the
/// `evidence_locus_wire` mapper already defined above for `ExplainProvenance`.
/// SURPASS gap-closure ("unify the two evidence resolvers"): when `resolver` is
/// `Some` (the `alignment` feature is compiled in AND a blob store is configured —
/// see `explain_evidence_wire`), the citation's `locus` is ALSO resolved through it
/// (`medulla_alignment::EvidenceResolver::resolve`), attaching the REAL excerpt/blob
/// digest as `resolved` instead of leaving the caller with locus metadata alone.
#[cfg(all(feature = "evidence-graph", feature = "alignment"))]
pub fn evidence_citation_wire(
    c: &medulla_epistemic::EvidenceCitation,
    resolver: Option<&medulla_server_blob::blob::cas_resolver::CasEvidenceResolver<'_>>,
) -> medulla_protocol_types_result_contract::support_03::EvidenceCitationWire {
    let resolved = resolver
        .and_then(|resolver| medulla_alignment::EvidenceResolver::resolve(resolver, &c.locus))
        .map(resolved_artifact_wire);
    medulla_protocol_types_result_contract::support_03::EvidenceCitationWire {
        evidence_id: c.evidence_id.clone(),
        kind: format!("{:?}", c.kind),
        locus: evidence_locus_wire(&c.locus),
        resolved,
    }
}

/// The `alignment`-less counterpart of the dual-gated `evidence_citation_wire`
/// above: `resolved` is always `None` (no `CasEvidenceResolver` exists to call in
/// this build) — same wire shape, honest absence rather than a fabricated
/// resolution.
#[cfg(all(feature = "evidence-graph", not(feature = "alignment")))]
pub fn evidence_citation_wire(
    c: &medulla_epistemic::EvidenceCitation,
) -> medulla_protocol_types_result_contract::support_03::EvidenceCitationWire {
    medulla_protocol_types_result_contract::support_03::EvidenceCitationWire {
        evidence_id: c.evidence_id.clone(),
        kind: format!("{:?}", c.kind),
        locus: evidence_locus_wire(&c.locus),
        resolved: None,
    }
}

/// `Method::ExplainEvidence` (CONCEPT:MEDULLA-X1) — build a `BeliefGraph` off `view` and
/// resolve `node_id`'s cited multimodal evidence (`medulla_epistemic::evidence_citations`).
/// SURPASS gap-closure ("unify the two evidence resolvers"): `blob_store`, when
/// `Some`, backs a `CasEvidenceResolver` over the SAME `view` snapshot so every
/// citation ALSO carries its resolved content — see `evidence_citation_wire`.
#[cfg(all(feature = "evidence-graph", feature = "alignment"))]
pub fn explain_evidence_wire(
    node_id: &str,
    view: &medulla_graph_core::graph::GraphView,
    blob_store: Option<std::sync::Arc<dyn medulla_server_blob::blob::ChunkStore>>,
) -> medulla_protocol_types_result_contract::support_03::ExplainEvidenceResult {
    let bg = medulla_epistemic::BeliefGraph::from_graph_view(view);
    let citations = medulla_epistemic::evidence_citations(&bg, node_id);

    // CONCEPT:MEDULLA-OS.observability.slow-query-descriptor — OTEL epistemic span attributes (WS-1b),
    // same idiom as the other epistemic handlers above. `ExplainEvidence` runs no belief
    // propagation (no posterior confidence is computed here), so `epistemic.status` is a
    // fixed descriptor rather than a believed/contested verdict; `contradiction_count`/
    // `policy_labels` come from a cheap local classification of `bg.in_edges` (already
    // loaded by `from_graph_view` above) by `EdgeKind` — not a new propagation pass.
    let ins = bg.in_edges.get(node_id).map(Vec::as_slice).unwrap_or(&[]);
    let supporting = ins
        .iter()
        .filter(|(_, k)| *k == medulla_epistemic::EdgeKind::Supports)
        .count();
    let contradicting = ins
        .iter()
        .filter(|(_, k)| {
            matches!(
                k,
                medulla_epistemic::EdgeKind::Contradicts | medulla_epistemic::EdgeKind::Attacks
            )
        })
        .count();
    let policy_labels =
        medulla_epistemic::classify_policy_labels(supporting, contradicting, 0).join(",");
    let _span = tracing::debug_span!(
        "epistemic.explain_evidence",
        epistemic.status = "cited",
        epistemic.contradiction_count = contradicting,
        epistemic.policy_labels = %policy_labels,
    )
    .entered();

    let resolver = blob_store.map(|store| {
        medulla_server_blob::blob::cas_resolver::CasEvidenceResolver::new(view, store)
    });

    medulla_protocol_types_result_contract::support_03::ExplainEvidenceResult {
        citations: citations
            .iter()
            .map(|c| evidence_citation_wire(c, resolver.as_ref()))
            .collect(),
    }
}

/// The `alignment`-less counterpart of the dual-gated `explain_evidence_wire`
/// above: byte-for-byte the pre-existing behavior (locus metadata only, no
/// resolved content — there is no `CasEvidenceResolver` to build without the
/// `alignment` feature).
#[cfg(all(feature = "evidence-graph", not(feature = "alignment")))]
pub fn explain_evidence_wire(
    node_id: &str,
    view: &medulla_graph_core::graph::GraphView,
) -> medulla_protocol_types_result_contract::support_03::ExplainEvidenceResult {
    let bg = medulla_epistemic::BeliefGraph::from_graph_view(view);
    let citations = medulla_epistemic::evidence_citations(&bg, node_id);

    let ins = bg.in_edges.get(node_id).map(Vec::as_slice).unwrap_or(&[]);
    let supporting = ins
        .iter()
        .filter(|(_, k)| *k == medulla_epistemic::EdgeKind::Supports)
        .count();
    let contradicting = ins
        .iter()
        .filter(|(_, k)| {
            matches!(
                k,
                medulla_epistemic::EdgeKind::Contradicts | medulla_epistemic::EdgeKind::Attacks
            )
        })
        .count();
    let policy_labels =
        medulla_epistemic::classify_policy_labels(supporting, contradicting, 0).join(",");
    let _span = tracing::debug_span!(
        "epistemic.explain_evidence",
        epistemic.status = "cited",
        epistemic.contradiction_count = contradicting,
        epistemic.policy_labels = %policy_labels,
    )
    .entered();

    medulla_protocol_types_result_contract::support_03::ExplainEvidenceResult {
        citations: citations.iter().map(evidence_citation_wire).collect(),
    }
}

/// `Method::CausalEstimate` (EPI-P3-3/P3-6) — build an `medulla_epistemic::CausalGraph`
/// from the request-carried `variables` (rejecting an out-of-topological-order
/// parent as an explicit error, never a panic — mirrors
/// `CausalGraph::add_variable`'s own contract), then run whichever of the crate's
/// two non-counterfactual queries `mode` selects over `do_values`: the do-calculus
/// intervention (`CausalGraph::intervene`, `mode: Intervene` — the default) or the
/// observational conditioning query (`CausalGraph::observe`, `mode: Observe`).
/// Results are re-ordered to match the request's `variables` order (a `HashMap`
/// iteration order is not itself meaningful).
#[cfg(feature = "epistemic-causal")]
pub fn causal_estimate_wire(
    variables: &[medulla_protocol_types_result_contract::support_03::StructuralEquationWire],
    do_values: &std::collections::BTreeMap<String, f64>,
    mode: medulla_protocol_types_result_contract::support_03::CausalQueryModeWire,
) -> Result<medulla_protocol_types_result_contract::support_03::CausalEstimateResult, String> {
    let mut g = medulla_epistemic::CausalGraph::new();
    for v in variables {
        let parents: Vec<(&str, f64)> = v.parents.iter().map(|(p, w)| (p.as_str(), *w)).collect();
        g.add_variable(v.id.clone(), parents, v.bias, v.noise_var)?;
    }
    let values: std::collections::HashMap<String, f64> =
        do_values.iter().map(|(k, v)| (k.clone(), *v)).collect();
    let estimates = match mode {
        medulla_protocol_types_result_contract::support_03::CausalQueryModeWire::Intervene => {
            g.intervene(&values)?
        }
        medulla_protocol_types_result_contract::support_03::CausalQueryModeWire::Observe => {
            g.observe(&values)?
        }
    };

    let ordered = variables
        .iter()
        .map(|v| {
            let est = estimates.get(&v.id).copied().unwrap_or_else(|| {
                unreachable!("intervene()/observe() return an estimate for every declared variable")
            });
            (
                v.id.clone(),
                medulla_protocol_types_result_contract::support_03::CausalEstimateWire {
                    mean: est.mean,
                    variance: est.variance,
                    interval: est.interval,
                    level: est.level,
                },
            )
        })
        .collect();
    Ok(
        medulla_protocol_types_result_contract::support_03::CausalEstimateResult {
            estimates: ordered,
        },
    )
}

/// `Method::CausalVerify` (MEDULLA-FEDERATED-QUERY-R608.3) — build the
/// `medulla_epistemic::CausalGraph` from the request-carried `variables`, exactly as
/// `causal_estimate_wire` does, then fit it to the observed rows with
/// `medulla_epistemic::verify_fit` at `nrmse_max`. The kernel's typed failure maps to
/// its registered refusal code (`CAUSAL_OBSERVATIONS_INSUFFICIENT`,
/// `CAUSAL_MODEL_INVALID`); the code leads the message so `classify_refusal` keeps it.
#[cfg(feature = "epistemic-causal")]
pub fn causal_verify_wire(
    variables: &[medulla_protocol_types_result_contract::support_03::StructuralEquationWire],
    observations: &[std::collections::BTreeMap<String, f64>],
    nrmse_max: f64,
) -> Result<medulla_query_types::causal_wire::CausalVerdict, String> {
    let mut g = medulla_epistemic::CausalGraph::new();
    for v in variables {
        let parents: Vec<(&str, f64)> = v.parents.iter().map(|(p, w)| (p.as_str(), *w)).collect();
        g.add_variable(v.id.clone(), parents, v.bias, v.noise_var)
            .map_err(|why| format!("CAUSAL_MODEL_INVALID: {why}"))?;
    }
    medulla_epistemic::verify_fit(&g, observations, nrmse_max).map_err(|failure| match failure {
        medulla_epistemic::CausalFitError::ObservationsInsufficient { .. } => {
            format!("CAUSAL_OBSERVATIONS_INSUFFICIENT: {failure}")
        }
        medulla_epistemic::CausalFitError::ModelInvalid(_) => {
            format!("CAUSAL_MODEL_INVALID: {failure}")
        }
    })
}

/// `Method::CausalCounterfactual` (EPI-P3-6) — build an `medulla_epistemic::CausalGraph`
/// exactly as `causal_estimate_wire` does, then run Pearl's point-counterfactual
/// recipe (`CausalGraph::counterfactual`) over the request's fully-observed
/// `actual` unit and `do_values` intervention. Results (one point value per
/// variable) are re-ordered to match the request's `variables` order.
#[cfg(feature = "epistemic-causal")]
pub fn causal_counterfactual_wire(
    variables: &[medulla_protocol_types_result_contract::support_03::StructuralEquationWire],
    actual: &std::collections::BTreeMap<String, f64>,
    do_values: &std::collections::BTreeMap<String, f64>,
) -> Result<medulla_protocol_types_result_contract::support_03::CausalCounterfactualResult, String>
{
    let mut g = medulla_epistemic::CausalGraph::new();
    for v in variables {
        let parents: Vec<(&str, f64)> = v.parents.iter().map(|(p, w)| (p.as_str(), *w)).collect();
        g.add_variable(v.id.clone(), parents, v.bias, v.noise_var)?;
    }
    let actual: std::collections::HashMap<String, f64> =
        actual.iter().map(|(k, v)| (k.clone(), *v)).collect();
    let do_: std::collections::HashMap<String, f64> =
        do_values.iter().map(|(k, v)| (k.clone(), *v)).collect();
    let cf = g.counterfactual(&actual, &do_)?;

    let ordered = variables
        .iter()
        .map(|v| {
            let val = cf.get(&v.id).copied().unwrap_or_else(|| {
                unreachable!("counterfactual() returns a value for every declared variable")
            });
            (v.id.clone(), val)
        })
        .collect();
    Ok(
        medulla_protocol_types_result_contract::support_03::CausalCounterfactualResult {
            values: ordered,
        },
    )
}

/// `Method::RankByProvenance` (EPI-P3-3) — resolve each candidate's source through the
/// governed reliability read (`medulla_exec::exec::reliability::resolve`: the graph's
/// propagated belief is the prior, the caller's visible decision log the estimate), map the
/// request-carried `RetrievalCandidateWire`s onto `medulla_epistemic::RetrievalCandidate`
/// and run `medulla_epistemic::rank` under the request's `RankWeightsWire`. A source that
/// abstains (too little history) contributes no reliability; the result reports why.
#[cfg(feature = "epistemic-causal")]
pub fn rank_by_provenance_wire(
    candidates: &[medulla_protocol_types_result_contract::support_03::RetrievalCandidateWire],
    weights: medulla_protocol_types_result_contract::support_03::RankWeightsWire,
    view: &medulla_graph_core::graph::GraphView,
    decisions: Option<&dyn medulla_exec_incremental::exec::DecisionSource>,
) -> Result<medulla_protocol_types_result_contract::support_04::RankByProvenanceResult, String> {
    let graph = medulla_epistemic::BeliefGraph::from_graph_view(view);
    let policy = medulla_epistemic::AuthorityPolicy::default();
    let mut governed: std::collections::HashMap<
        &str,
        medulla_exec::exec::reliability::Reliability,
    > = std::collections::HashMap::new();
    for c in candidates {
        if !governed.contains_key(c.source_id.as_str()) {
            let resolved =
                medulla_exec::exec::reliability::resolve(&graph, &policy, decisions, &c.source_id)?;
            governed.insert(c.source_id.as_str(), resolved);
        }
    }
    let read_of = |source_id: &str| governed[source_id].learned;
    let by_id: std::collections::HashMap<&str, &str> = candidates
        .iter()
        .map(|c| (c.id.as_str(), c.source_id.as_str()))
        .collect();
    let candidates: Vec<medulla_epistemic::RetrievalCandidate> = candidates
        .iter()
        .map(|c| medulla_epistemic::RetrievalCandidate {
            id: c.id.clone(),
            similarity: c.similarity,
            source_reliability: governed[c.source_id.as_str()].mean,
            freshness: c.freshness,
            calibration: c.calibration.map(|cal| medulla_epistemic::Calibration {
                interval: cal.interval,
                level: cal.level,
                evidence_count: cal.evidence_count,
            }),
        })
        .collect();
    let weights = medulla_epistemic::RankWeights {
        similarity: weights.similarity,
        evidence_quality: weights.evidence_quality,
    };
    let ranked = medulla_epistemic::rank(&candidates, weights);
    Ok(
        medulla_protocol_types_result_contract::support_04::RankByProvenanceResult {
            ranked: ranked
                .into_iter()
                .map(
                    |r| medulla_protocol_types_result_contract::support_04::RankedResultWire {
                        source_reliability: read_of(by_id[r.id.as_str()]),
                        id: r.id,
                        score: r.score,
                        similarity: r.similarity,
                        evidence_quality: r.evidence_quality,
                    },
                )
                .collect(),
        },
    )
}

#[cfg(all(test, feature = "epistemic-causal"))]
mod tests {
    use super::*;
    use medulla_decision_policy_types::decision::reputation::SourceReliability;
    use medulla_exec_incremental::exec::DecisionSource;
    use medulla_graph_core::graph::GraphCore;
    use medulla_protocol_types_result_contract::support_03::RetrievalCandidateWire;
    use serde_json::{Map, Value};

    /// A decision log whose reputation view answers per source id.
    struct Governed;

    impl DecisionSource for Governed {
        fn decision_rows(&self) -> Result<Vec<Map<String, Value>>, String> {
            Ok(Vec::new())
        }

        fn learned_reliability(&self, subject: &str) -> Result<SourceReliability, String> {
            Ok(match subject {
                "dense" => SourceReliability::Estimated {
                    mean: 0.9,
                    lower: 0.8,
                    upper: 0.95,
                    trials: 40,
                },
                "sparse" => SourceReliability::InsufficientHistory {
                    trials: 2,
                    min_support: 5,
                },
                _ => SourceReliability::Absent,
            })
        }
    }

    fn candidate(id: &str, source: &str) -> RetrievalCandidateWire {
        RetrievalCandidateWire {
            id: id.to_string(),
            similarity: 0.6,
            source_id: source.to_string(),
            freshness: 0.5,
            calibration: None,
        }
    }

    // spec: MEDULLA-DECISION-ENGINE-R118.1.2.3
    #[test]
    fn caller_reliability_cannot_replace_the_governed_estimate() {
        // A caller-supplied reliability scalar is refused at decode: there is no field for it.
        let smuggled = serde_json::json!({
            "id": "a", "similarity": 0.6, "source_id": "dense",
            "source_reliability": 1.0, "freshness": 0.5
        });
        assert!(
            serde_json::from_value::<RetrievalCandidateWire>(smuggled).is_err(),
            "a caller scalar reliability must be refused"
        );

        // The governed estimate alone sets the reliability component.
        let core = GraphCore::new();
        let view = core.analysis_snapshot();
        let candidates = [
            candidate("from-dense", "dense"),
            candidate("from-sparse", "sparse"),
        ];
        let result =
            rank_by_provenance_wire(&candidates, Default::default(), &view, Some(&Governed))
                .expect("ranked");
        assert_eq!(result.ranked[0].id, "from-dense");
        assert_eq!(result.ranked[1].id, "from-sparse");
        assert!(matches!(
            result.ranked[0].source_reliability,
            SourceReliability::Estimated { mean, .. } if (mean - 0.9).abs() < 1e-12
        ));
        assert_eq!(
            result.ranked[1].source_reliability,
            SourceReliability::InsufficientHistory {
                trials: 2,
                min_support: 5
            },
            "a sparse source reports its abstention instead of a number"
        );
        // (0.9 + 0 + 0 + 0.5) / 4 and (0 + 0 + 0 + 0.5) / 4: the abstained source counts 0.0.
        assert!((result.ranked[0].evidence_quality - 0.35).abs() < 1e-9);
        assert!((result.ranked[1].evidence_quality - 0.125).abs() < 1e-9);

        // Without a decision log every source reads Absent and keeps the graph prior.
        let absent = rank_by_provenance_wire(&candidates, Default::default(), &view, None)
            .expect("ranked without a log");
        assert!(absent
            .ranked
            .iter()
            .all(|r| r.source_reliability == SourceReliability::Absent));
    }
}
