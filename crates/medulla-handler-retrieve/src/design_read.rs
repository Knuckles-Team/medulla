//! Design skill sequences and design artifacts read from stored graph records
//! (MEDULLA-MEDIA-VOCAB-R001.104).
//!
//! The design agent commits `SkillSequence` records, keyed by `(executor_id, revision)`, and
//! `DesignArtifact` records through `SourceIngest`. This module answers over the records the
//! caller may see; it selects, runs and writes nothing. The router handler reads the caller's
//! projected graph and passes the visible records in; this module never does.

use std::collections::BTreeMap;

use medulla_types::design_read::{
    DesignArtifactAnswer, DesignArtifactManifest, DesignArtifactReadRequest,
    DesignSkillSequenceAnswer, DesignSkillSequenceReadRequest, DESIGN_ARTIFACT_EXTERNAL_DEPENDENCY,
    NOT_FOUND,
};

/// The properties of one visible record, every value as text. Numbers keep their decimal form
/// and lists their JSON form.
pub type Props = BTreeMap<String, String>;

/// The refusal text `<CODE>: <reason>`.
pub fn refusal(code: medulla_method_contract::refusal_code::RefusalCode, reason: &str) -> String {
    format!("{}: {reason}", code.as_str())
}

/// A stored list: a JSON array of strings.
pub fn string_list(text: &str, what: &str) -> Result<Vec<String>, String> {
    serde_json::from_str::<Vec<String>>(text)
        .map_err(|_| format!("ENGINE_INTERNAL: the stored {what} is not a list of strings"))
}

fn field<'a>(record: &'a Props, key: &str) -> &'a str {
    record.get(key).map(String::as_str).unwrap_or_default()
}

/// The latest stored sequence of the executor of the request. An executor with no visible
/// record refuses `NOT_FOUND`: a record the caller cannot see reads alike.
pub fn read_sequence(
    request: &DesignSkillSequenceReadRequest,
    records: &[Props],
) -> Result<DesignSkillSequenceAnswer, String> {
    request.validate()?;
    let latest = records
        .iter()
        .filter(|record| field(record, "sequenceExecutorId") == request.executor_id)
        .filter_map(|record| {
            field(record, "sequenceRevision")
                .parse::<u64>()
                .ok()
                .map(|revision| (revision, record))
        })
        .max_by_key(|(revision, _)| *revision);
    let Some((revision, record)) = latest else {
        return Err(refusal(
            NOT_FOUND,
            &format!(
                "no skill sequence is stored for executor {}",
                request.executor_id
            ),
        ));
    };
    Ok(DesignSkillSequenceAnswer {
        admitted_skill_sequence: string_list(field(record, "sequenceSkillIds"), "skill_ids")?,
        revision,
        admission_verdict_ref: field(record, "sequenceAdmissionRef").to_string(),
    })
}

/// The stored design artifact named by the request; any other reference reads as absent.
pub fn read_artifact(
    request: &DesignArtifactReadRequest,
    records: &[Props],
) -> Result<DesignArtifactAnswer, String> {
    request.validate()?;
    let record = records
        .iter()
        .find(|record| field(record, "artifactRef") == request.artifact_ref)
        .ok_or_else(|| refusal(NOT_FOUND, "no such design artifact"))?;
    let manifest: DesignArtifactManifest = serde_json::from_str(field(record, "artifactManifest"))
        .map_err(|_| "ENGINE_INTERNAL: the stored manifest is malformed".to_string())?;
    if !manifest.external_dependencies.is_empty() {
        return Err(refusal(
            DESIGN_ARTIFACT_EXTERNAL_DEPENDENCY,
            "the artifact manifest lists an external dependency",
        ));
    }
    Ok(DesignArtifactAnswer {
        artifact_ref: request.artifact_ref.clone(),
        manifest,
        digest: field(record, "artifactDigest").to_string(),
        execution_ref: field(record, "artifactExecutionRef").to_string(),
        skill_revision: field(record, "artifactSkillRevision").to_string(),
        source_revision: field(record, "artifactSourceRevision").to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(pairs: &[(&str, &str)]) -> Props {
        pairs
            .iter()
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect()
    }

    fn sequence(executor: &str, revision: u32, skills: &str) -> Props {
        record(&[
            ("sequenceExecutorId", executor),
            ("sequenceRevision", &revision.to_string()),
            ("sequenceSkillIds", skills),
            (
                "sequenceAdmissionRef",
                &format!("verdict:{executor}:{revision}"),
            ),
        ])
    }

    fn ask(id: &str) -> DesignSkillSequenceReadRequest {
        DesignSkillSequenceReadRequest {
            executor_id: id.to_string(),
        }
    }

    // spec: MEDULLA-MEDIA-VOCAB-R001.104
    #[test]
    fn the_latest_revision_of_the_executor_answers() {
        let records = vec![
            sequence("exec-a", 1, r#"["s1"]"#),
            sequence("exec-a", 3, r#"["s2","s1"]"#),
            sequence("exec-a", 2, r#"["s9"]"#),
            sequence("exec-b", 1, r#"["s4"]"#),
        ];
        let answer = read_sequence(&ask("exec-a"), &records).unwrap();
        assert_eq!(answer.revision, 3);
        assert_eq!(answer.admitted_skill_sequence, ["s2", "s1"]);
        assert_eq!(answer.admission_verdict_ref, "verdict:exec-a:3");
    }

    // spec: MEDULLA-MEDIA-VOCAB-R001.104
    #[test]
    fn an_executor_with_no_record_and_a_bad_request_refuse() {
        let records = vec![sequence("exec-a", 1, r#"["s1"]"#)];
        let missing = read_sequence(&ask("exec-z"), &records).unwrap_err();
        assert!(missing.starts_with("NOT_FOUND"), "{missing}");
        assert!(read_sequence(&ask(""), &records)
            .unwrap_err()
            .starts_with("INVALID_ARGUMENT"));
        let malformed = vec![sequence("exec-a", 1, "not-a-list")];
        assert!(read_sequence(&ask("exec-a"), &malformed)
            .unwrap_err()
            .starts_with("ENGINE_INTERNAL"));
    }

    // spec: MEDULLA-MEDIA-VOCAB-R001.104
    #[test]
    fn an_artifact_reads_by_reference_and_any_other_reference_is_absent() {
        let records = vec![record(&[
            ("artifactRef", "blob:art-1"),
            (
                "artifactManifest",
                r#"{"dependencies":["lib-a","lib-b"],"external_dependencies":[]}"#,
            ),
            ("artifactDigest", "sha256:aa"),
            ("artifactExecutionRef", "run:1"),
            ("artifactSkillRevision", "4"),
            ("artifactSourceRevision", "abc"),
        ])];
        let read = |reference: &str| {
            read_artifact(
                &DesignArtifactReadRequest {
                    artifact_ref: reference.to_string(),
                },
                &records,
            )
        };
        let answer = read("blob:art-1").unwrap();
        assert_eq!(answer.manifest.dependencies, ["lib-a", "lib-b"]);
        assert_eq!(answer.execution_ref, "run:1");
        assert!(read("blob:other").unwrap_err().starts_with("NOT_FOUND"));
        let external = vec![record(&[
            ("artifactRef", "blob:ext"),
            (
                "artifactManifest",
                r#"{"dependencies":[],"external_dependencies":["net"]}"#,
            ),
        ])];
        let refused = read_artifact(
            &DesignArtifactReadRequest {
                artifact_ref: "blob:ext".to_string(),
            },
            &external,
        )
        .unwrap_err();
        assert!(
            refused.starts_with("DESIGN_ARTIFACT_EXTERNAL_DEPENDENCY"),
            "{refused}"
        );
    }
}
