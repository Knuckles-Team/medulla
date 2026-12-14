use super::*;

#[tokio::test]
async fn typed_quantum_rank_handler_returns_a_quantum_result() {
    let response = handle(
        41,
        QuantumOp::Rank {
            candidates: vec![
                QuantumRankCandidate {
                    id: "alpha".to_owned(),
                    weight: 0.25,
                },
                QuantumRankCandidate {
                    id: "beta".to_owned(),
                    weight: 0.75,
                },
            ],
            shots: Some(128),
            seed: Some(7),
            backend_id: None,
        },
    )
    .await;

    assert_eq!(response.id, 41);
    assert_eq!(response.error, None);
    let Some(ResultPayload::Json(value)) = response.result else {
        panic!("the Medulla quantum handler must return its typed result");
    };
    let result: QuantumRankResult = serde_json::from_value(value).unwrap();
    assert_eq!(result.operation, QuantumOperationKind::Rank);
    assert!(result.run.proposal);
    assert_eq!(result.ranked_candidates.len(), 2);
    assert!(result
        .ranked_candidates
        .iter()
        .any(|candidate| candidate.id == "alpha"));
    assert!(result
        .ranked_candidates
        .iter()
        .any(|candidate| candidate.id == "beta"));
}

// spec: MEDULLA-QUANTUM-WISDOM-R004
#[tokio::test]
async fn an_unregistered_backend_override_is_refused_as_invalid_argument() {
    // R004: a run may target a hardware backend ONLY through its registered id.
    // `hardware-ibm` registers only when the IBM credential environment set is
    // complete; on a build/test host without it, naming the id is refused as a
    // caller-side INVALID_ARGUMENT naming the id — never an uncoded INTERNAL.
    let response = handle(
        42,
        QuantumOp::Rank {
            candidates: vec![QuantumRankCandidate {
                id: "alpha".to_owned(),
                weight: 1.0,
            }],
            shots: Some(8),
            seed: Some(1),
            backend_id: Some("hardware-ibm".to_owned()),
        },
    )
    .await;

    assert_eq!(response.error.as_deref(), Some("INVALID_ARGUMENT"));
    let detail = response.error_detail.unwrap_or_default();
    assert!(
        detail.contains("hardware-ibm"),
        "the refusal names the unregistered backend id: {detail}"
    );
    assert!(response.result.is_none());
}

// spec: MEDULLA-QUANTUM-WISDOM-R011
#[tokio::test]
async fn list_backends_lists_the_registered_backends() {
    // R011: the served read answers with every registered backend — the two
    // local simulators first — each with id, family, provider, exactness and
    // remaining quota (null for the simulators, which declare no budget). A
    // pure local read of the cached registry: no run, no planner decision.
    let response = handle(43, QuantumOp::ListBackends {}).await;

    assert_eq!(response.id, 43);
    assert_eq!(
        response.error, None,
        "a listing never fails on a clean host"
    );
    let Some(ResultPayload::Json(value)) = response.result else {
        panic!("the listing must return its typed result");
    };
    let listing: QuantumBackendListResult = serde_json::from_value(value).unwrap();

    assert_eq!(listing.operation, QuantumOperationKind::ListBackends);
    let ids: Vec<&str> = listing
        .backends
        .iter()
        .map(|b| b.backend_id.as_str())
        .collect();
    assert!(
        ids.starts_with(&["sv-cpu", "stabilizer"]),
        "the local simulators lead the listing: {ids:?}"
    );
    for entry in &listing.backends {
        assert!(!entry.backend_id.is_empty());
        assert!(!entry.family.is_empty());
        assert!(!entry.provider.is_empty());
    }
    for simulator in &listing.backends[..2] {
        assert_eq!(simulator.provider, "local");
        assert_eq!(
            simulator.remaining_quota, None,
            "the simulators declare no budget: {:?}",
            simulator
        );
    }
    // Hardware entries (when a provider feature is compiled in AND its
    // credential set is complete) carry their provider name and a quota
    // snapshot or null; no entry ever carries a credential value — the wire
    // shape has no field one could hide a secret in.
    for hardware in &listing.backends[2..] {
        assert_ne!(hardware.provider, "local");
        assert!(
            !hardware.exact_capable,
            "the Hardware family is never exact"
        );
    }
}
