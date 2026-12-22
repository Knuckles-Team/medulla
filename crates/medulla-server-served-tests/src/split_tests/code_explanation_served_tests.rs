// The served explanation proofs (MEDULLA-MEDIA-VOCAB-R001.103): `CodeExplanation` and
// `CodeExplanationNote` records are committed through `SourceIngest`, then read back as a
// reader holding `source:read` and `kg:read` by repository, path, symbol and revision.

use medulla_protocol_types::protocol::Method;
use medulla_types::code_explanation::{
    CodeExplanationAnswer, CodeExplanationKey, CodeExplanationNotesAnswer,
    CodeExplanationNotesRequest, StepSpan,
};
use serde_json::json;

use medulla_served_test_harness::connector_pack_harness::{ok, Served, OTHER_TENANT, TENANT};

const CONNECTOR: &str = "explanation-source";

fn key(revision: &str, digest: &str) -> CodeExplanationKey {
    CodeExplanationKey {
        query_digest: digest.into(),
        repository_revision: revision.into(),
    }
}

async fn journey() -> Served {
    let served = Served::provisioned_with_fields(
        "explanations",
        CONNECTOR,
        &[
            ("explanations", "CodeExplanation"),
            ("notes", "CodeExplanationNote"),
        ],
        &[
            (
                "explanations",
                &[
                    "explanationRepositoryRevision",
                    "explanationQueryDigest",
                    "explanationText",
                    "explanationAuthor",
                    "explanationModel",
                    "explanationCreatedAt",
                    "explanationSteps",
                    "explanationArtifactRef",
                    "explanationArtifactDigest",
                    "explanationArtifactManifest",
                ],
            ),
            (
                "notes",
                &[
                    "noteQueryDigest",
                    "noteSequence",
                    "noteText",
                    "noteProvenanceRef",
                ],
            ),
        ],
    )
    .await;
    served
        .ingest(
            "explanations",
            &[(
                "explanation-1",
                json!({
                    "id": "explanation-1", "title": "parse", "body": "parse reads tokens",
                    "explanationRepositoryRevision": "r2",
                    "explanationQueryDigest": "d1",
                    "explanationText": "parse reads tokens",
                    "explanationAuthor": "principal:writer", "explanationModel": "model-x",
                    "explanationCreatedAt": "2026-12-01T00:00:00Z",
                    "explanationSteps": [
                        {"step_index": 0, "title": "open",
                         "source_span": {"file_ref": "file:absent", "start_line": 1,
                                         "end_line": 9, "source_revision": "r2"}}
                    ],
                    "explanationArtifactRef": "blob:expl-1",
                    "explanationArtifactDigest": "sha256:aa",
                    "explanationArtifactManifest": ["lib-a"],
                }),
            )],
        )
        .await;
    let notes: Vec<(String, serde_json::Value)> = (1..=3)
        .map(|n| {
            (
                format!("note-{n}"),
                json!({
                    "id": format!("note-{n}"), "title": format!("note {n}"),
                    "body": format!("note {n}"),
                    "noteQueryDigest": "d1", "noteSequence": n, "noteText": format!("note {n}"),
                    "noteProvenanceRef": "run:1",
                }),
            )
        })
        .collect();
    let records: Vec<(&str, serde_json::Value)> = notes
        .iter()
        .map(|(id, payload)| (id.as_str(), payload.clone()))
        .collect();
    served.ingest("notes", &records).await;
    served
}

// spec: MEDULLA-MEDIA-VOCAB-R001.103
#[tokio::test]
async fn explanation_and_notes_read_back_by_revision_and_refuse_stale() {
    let served = journey().await;
    let read = |request: CodeExplanationKey, tenant: &'static str| {
        let served = &served;
        async move {
            served
                .verified_for_tenant(
                    tenant,
                    &["source:read", "kg:read"],
                    Method::CodeExplanationRead {
                        request: Box::new(request),
                    },
                )
                .await
        }
    };

    let answer: CodeExplanationAnswer =
        ok("CodeExplanationRead", read(key("r2", "d1"), TENANT).await);
    assert_eq!(answer.artifact.manifest, ["lib-a"]);
    assert_eq!(answer.note_sequence.first, 1);
    assert_eq!(answer.note_sequence.last, 3);
    // The span names a file the reader cannot see: the step is denied and carries no span.
    assert!(matches!(answer.steps[0].source_span, StepSpan::Denied(_)));

    for stale in [key("r1", "d1")] {
        let response = read(stale, TENANT).await;
        let error = response.error.expect("a stale read is refused");
        assert!(error.contains("STALE_REVISION"), "{error}");
    }
    let error = read(key("r2", "d0"), TENANT).await.error.expect("refused");
    assert!(error.contains("NOT_FOUND"), "{error}");
    let foreign = read(key("r2", "d1"), OTHER_TENANT).await;
    assert!(
        foreign.error.is_some() && foreign.result.is_none(),
        "{foreign:?}"
    );

    let page = |after: u64, limit: Option<u32>| CodeExplanationNotesRequest {
        query_digest: "d1".into(),
        after_sequence: after,
        limit,
    };
    let first: CodeExplanationNotesAnswer = ok(
        "CodeExplanationNotes",
        served
            .verified(
                TENANT,
                &["source:read", "kg:read"],
                Method::CodeExplanationNotes {
                    request: Box::new(page(0, Some(2))),
                },
            )
            .await,
    );
    assert_eq!(first.notes.len(), 2);
    assert_eq!(first.next_sequence, Some(2));
    let rest: CodeExplanationNotesAnswer = ok(
        "CodeExplanationNotes",
        served
            .verified(
                TENANT,
                &["source:read", "kg:read"],
                Method::CodeExplanationNotes {
                    request: Box::new(page(2, None)),
                },
            )
            .await,
    );
    assert_eq!(rest.notes.len(), 1);
    assert_eq!(rest.next_sequence, None);
}
