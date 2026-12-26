// The served design proofs (MEDULLA-MEDIA-VOCAB-R001.104): `SkillSequence` and `DesignArtifact`
// records are committed through `SourceIngest`, then read back by a reader that holds `source:read` and `kg:read`.

use medulla_protocol_types::protocol::Method;
use medulla_types::design_read::{
    DesignArtifactAnswer, DesignArtifactReadRequest, DesignSkillSequenceAnswer,
    DesignSkillSequenceReadRequest,
};
use serde_json::json;

use medulla_served_test_harness::connector_pack_harness::{ok, Served, OTHER_TENANT, TENANT};

const CONNECTOR: &str = "design-source";

fn sequence(executor: &str, revision: u32, skills: &[&str]) -> (String, serde_json::Value) {
    let id = format!("sequence-{executor}-{revision}");
    (
        id.clone(),
        json!({
            "id": id, "title": id, "body": id,
            "sequenceExecutorId": executor, "sequenceRevision": revision,
            "sequenceSkillIds": skills,
            "sequenceAdmissionRef": format!("verdict:{executor}:{revision}"),
        }),
    )
}

async fn journey() -> Served {
    let served = Served::provisioned_with_fields(
        "design",
        CONNECTOR,
        &[
            ("sequences", "SkillSequence"),
            ("artifacts", "DesignArtifact"),
        ],
        &[
            (
                "sequences",
                &[
                    "sequenceExecutorId",
                    "sequenceRevision",
                    "sequenceSkillIds",
                    "sequenceAdmissionRef",
                ],
            ),
            (
                "artifacts",
                &[
                    "artifactRef",
                    "artifactManifest",
                    "artifactDigest",
                    "artifactExecutionRef",
                    "artifactSkillRevision",
                    "artifactSourceRevision",
                ],
            ),
        ],
    )
    .await;
    let rows = [
        sequence("exec-a", 1, &["s1"]),
        sequence("exec-a", 2, &["s2", "s1"]),
        sequence("exec-b", 1, &["s4"]),
    ];
    let records: Vec<(&str, serde_json::Value)> = rows
        .iter()
        .map(|(id, payload)| (id.as_str(), payload.clone()))
        .collect();
    served.ingest("sequences", &records).await;
    served
        .ingest(
            "artifacts",
            &[(
                "artifact-1",
                json!({
                    "id": "artifact-1", "title": "artifact", "body": "artifact",
                    "artifactRef": "blob:art-1", "artifactManifest": {"dependencies": ["lib-a", "lib-b"], "external_dependencies": []},
                    "artifactDigest": "sha256:aa", "artifactExecutionRef": "run:1",
                    "artifactSkillRevision": "4", "artifactSourceRevision": "abc",
                }),
            )],
        )
        .await;
    served
}

// spec: MEDULLA-MEDIA-VOCAB-R001.104
#[tokio::test]
async fn sequence_and_artifact_reads_are_tenant_scoped() {
    let served = journey().await;
    let sequences = |id: &str, tenant: &'static str| {
        let served = &served;
        let request = DesignSkillSequenceReadRequest {
            executor_id: id.to_string(),
        };
        async move {
            served
                .verified_for_tenant(
                    tenant,
                    &["source:read", "kg:read"],
                    Method::DesignSkillSequenceRead {
                        request: Box::new(request),
                    },
                )
                .await
        }
    };
    let artifact = |reference: &str, tenant: &'static str| {
        let served = &served;
        let request = DesignArtifactReadRequest {
            artifact_ref: reference.to_string(),
        };
        async move {
            served
                .verified_for_tenant(
                    tenant,
                    &["source:read", "kg:read"],
                    Method::DesignArtifactRead {
                        request: Box::new(request),
                    },
                )
                .await
        }
    };

    let answer: DesignSkillSequenceAnswer =
        ok("DesignSkillSequenceRead", sequences("exec-a", TENANT).await);
    assert_eq!(answer.revision, 2);
    assert_eq!(answer.admitted_skill_sequence, ["s2", "s1"]);

    let missing = sequences("exec-z", TENANT).await;
    assert!(missing.error.expect("refused").contains("NOT_FOUND"));
    let foreign = sequences("exec-a", OTHER_TENANT).await;
    assert!(
        foreign.error.is_some() && foreign.result.is_none(),
        "{foreign:?}"
    );

    let held: DesignArtifactAnswer = ok("DesignArtifactRead", artifact("blob:art-1", TENANT).await);
    assert_eq!(held.manifest.dependencies, ["lib-a", "lib-b"]);
    assert_eq!(held.execution_ref, "run:1");
    let absent = artifact("blob:other", TENANT).await;
    assert!(absent.error.expect("refused").contains("NOT_FOUND"));
    let foreign = artifact("blob:art-1", OTHER_TENANT).await;
    assert!(
        foreign.error.is_some() && foreign.result.is_none(),
        "{foreign:?}"
    );
}
