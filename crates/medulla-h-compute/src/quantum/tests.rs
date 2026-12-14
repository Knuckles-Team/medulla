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
