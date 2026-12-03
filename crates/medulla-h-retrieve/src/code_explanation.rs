//! Code explanations read from stored graph records (MEDULLA-MEDIA-VOCAB-R001.103).
//!
//! An authorized writer commits `CodeExplanation` records, keyed by
//! `(query_digest, repository_revision)`, and `CodeExplanationNote` records through
//! `SourceIngest`; the engine generates nothing. This module answers over the records the caller
//! may see. A step whose file the caller may not read is returned with no span.

use medulla_types::code_explanation::{
    CodeExplanationAnswer, CodeExplanationKey, CodeExplanationNotesAnswer,
    CodeExplanationNotesRequest, DeniedMarker, ExplanationArtifact, ExplanationNote,
    ExplanationStep, NoteSequence, SourceSpan, StepSpan, NOTES_DEFAULT_LIMIT, NOT_FOUND,
    STALE_REVISION,
};

use crate::design_read::{refusal, string_list, Props};

fn field<'a>(record: &'a Props, key: &str) -> &'a str {
    record.get(key).map(String::as_str).unwrap_or_default()
}

/// The stored explanation of `digest` at `revision`. No explanation of the digest is
/// `NOT_FOUND`; one at another repository revision is `STALE_REVISION`.
fn explanation_of<'a>(
    digest: &str,
    revision: Option<&str>,
    explanations: &'a [Props],
) -> Result<&'a Props, String> {
    let held = explanations
        .iter()
        .find(|record| field(record, "explanationQueryDigest") == digest)
        .ok_or_else(|| refusal(NOT_FOUND, "no explanation is stored for this query"))?;
    if let Some(revision) = revision {
        if field(held, "explanationRepositoryRevision") != revision {
            return Err(refusal(
                STALE_REVISION,
                "the stored explanation is at another repository revision",
            ));
        }
    }
    Ok(held)
}

fn notes_of<'a>(digest: &str, notes: &'a [Props]) -> Vec<(u64, &'a Props)> {
    let mut found: Vec<(u64, &Props)> = notes
        .iter()
        .filter(|note| field(note, "noteQueryDigest") == digest)
        .filter_map(|note| {
            field(note, "noteSequence")
                .parse::<u64>()
                .ok()
                .map(|seq| (seq, note))
        })
        .collect();
    found.sort_by_key(|(sequence, _)| *sequence);
    found
}

#[derive(serde::Deserialize)]
struct StoredStep {
    step_index: u32,
    title: String,
    source_span: Option<StoredSpan>,
}

#[derive(serde::Deserialize)]
struct StoredSpan {
    file_ref: String,
    start_line: u32,
    end_line: u32,
    source_revision: String,
}

fn steps_of(
    record: &Props,
    file_visible: &dyn Fn(&str) -> bool,
) -> Result<Vec<ExplanationStep>, String> {
    let stored: Vec<StoredStep> = serde_json::from_str(field(record, "explanationSteps"))
        .map_err(|_| "ENGINE_INTERNAL: the stored steps are malformed".to_string())?;
    Ok(stored
        .into_iter()
        .map(|step| {
            // A span is returned only when the file node it names is one the caller can see.
            let source_span = match step.source_span.filter(|span| file_visible(&span.file_ref)) {
                Some(span) => StepSpan::Span(SourceSpan {
                    file_ref: span.file_ref,
                    start_line: span.start_line,
                    end_line: span.end_line,
                    source_revision: span.source_revision,
                }),
                None => StepSpan::Denied(DeniedMarker::Denied),
            };
            ExplanationStep {
                step_index: step.step_index,
                title: step.title,
                source_span,
            }
        })
        .collect())
}

/// Read one stored explanation. `explanations` and `notes` are the visible records of their
/// classes; `file_visible` says whether the caller may read a file node.
pub fn read_explanation(
    key: &CodeExplanationKey,
    explanations: &[Props],
    notes: &[Props],
    file_visible: &dyn Fn(&str) -> bool,
) -> Result<CodeExplanationAnswer, String> {
    key.validate()?;
    let record = explanation_of(
        &key.query_digest,
        Some(&key.repository_revision),
        explanations,
    )?;
    let held = notes_of(&key.query_digest, notes);
    Ok(CodeExplanationAnswer {
        query_digest: key.query_digest.clone(),
        repository_revision: key.repository_revision.clone(),
        steps: steps_of(record, file_visible)?,
        artifact: ExplanationArtifact {
            artifact_ref: field(record, "explanationArtifactRef").to_string(),
            digest: field(record, "explanationArtifactDigest").to_string(),
            manifest: string_list(
                field(record, "explanationArtifactManifest"),
                "artifact manifest",
            )?,
        },
        note_sequence: NoteSequence {
            first: held.first().map_or(0, |(sequence, _)| *sequence),
            last: held.last().map_or(0, |(sequence, _)| *sequence),
        },
    })
}

/// One page of the execution notes of a stored explanation, ascending by sequence.
pub fn read_notes(
    request: &CodeExplanationNotesRequest,
    explanations: &[Props],
    notes: &[Props],
) -> Result<CodeExplanationNotesAnswer, String> {
    request.validate()?;
    explanation_of(&request.query_digest, None, explanations)?;
    let limit = request.limit.unwrap_or(NOTES_DEFAULT_LIMIT) as usize;
    let mut page: Vec<ExplanationNote> = notes_of(&request.query_digest, notes)
        .into_iter()
        .filter(|(sequence, _)| *sequence > request.after_sequence)
        .take(limit + 1)
        .map(|(sequence, note)| ExplanationNote {
            sequence,
            correction_of: field(note, "noteCorrectionOf").parse().ok(),
            text: field(note, "noteText").to_string(),
            provenance_ref: field(note, "noteProvenanceRef").to_string(),
        })
        .collect();
    let more = page.len() > limit;
    page.truncate(limit);
    let next_sequence = more
        .then(|| page.last().map(|note| note.sequence))
        .flatten();
    Ok(CodeExplanationNotesAnswer {
        notes: page,
        next_sequence,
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

    fn key(revision: &str, digest: &str) -> CodeExplanationKey {
        CodeExplanationKey {
            query_digest: digest.into(),
            repository_revision: revision.into(),
        }
    }

    fn explanation() -> Props {
        record(&[
            ("explanationQueryDigest", "d1"),
            ("explanationRepositoryRevision", "r2"),
            ("explanationText", "parse reads tokens"),
            ("explanationAuthor", "principal:writer"),
            ("explanationModel", "model-x"),
            ("explanationCreatedAt", "2026-12-01T00:00:00Z"),
            (
                "explanationSteps",
                r#"[{"step_index":0,"title":"open","source_span":{"file_ref":"file:ok","start_line":1,"end_line":9,"source_revision":"r2"}},
                    {"step_index":1,"title":"hidden","source_span":{"file_ref":"file:secret","start_line":3,"end_line":4,"source_revision":"r2"}}]"#,
            ),
            ("explanationArtifactRef", "blob:expl-1"),
            ("explanationArtifactDigest", "sha256:aa"),
            ("explanationArtifactManifest", r#"["lib-a"]"#),
        ])
    }

    fn note(sequence: u32, text: &str) -> Props {
        record(&[
            ("noteQueryDigest", "d1"),
            ("noteSequence", &sequence.to_string()),
            ("noteText", text),
            ("noteProvenanceRef", "run:1"),
        ])
    }

    // spec: MEDULLA-MEDIA-VOCAB-R001.103
    #[test]
    fn an_explanation_reads_back_by_revision_and_denies_unreadable_spans() {
        let notes = vec![note(2, "two"), note(1, "one")];
        let answer = read_explanation(&key("r2", "d1"), &[explanation()], &notes, &|file| {
            file == "file:ok"
        })
        .unwrap();
        assert_eq!(answer.artifact.manifest, ["lib-a"]);
        assert_eq!(answer.note_sequence, NoteSequence { first: 1, last: 2 });
        assert!(matches!(answer.steps[0].source_span, StepSpan::Span(_)));
        assert_eq!(
            serde_json::to_value(&answer.steps[1].source_span).unwrap(),
            serde_json::json!("denied")
        );
    }

    // spec: MEDULLA-MEDIA-VOCAB-R001.103
    #[test]
    fn another_revision_is_stale_and_an_unknown_query_is_not_found() {
        let stored = [explanation()];
        let stale = read_explanation(&key("r1", "d1"), &stored, &[], &|_| true);
        assert!(stale.unwrap_err().starts_with("STALE_REVISION"));
        let none = read_explanation(&key("r2", "d0"), &stored, &[], &|_| true);
        assert!(none.unwrap_err().starts_with("NOT_FOUND"));
    }

    // spec: MEDULLA-MEDIA-VOCAB-R001.103
    #[test]
    fn notes_page_in_ascending_sequence_with_a_next_sequence_and_a_bounded_limit() {
        let stored = [explanation()];
        let notes: Vec<Props> = (1..=5).map(|n| note(n, &format!("n{n}"))).collect();
        let ask = |after: u64, limit: Option<u32>| CodeExplanationNotesRequest {
            query_digest: "d1".into(),
            after_sequence: after,
            limit,
        };
        let first = read_notes(&ask(0, Some(2)), &stored, &notes).unwrap();
        assert_eq!(
            first.notes.iter().map(|n| n.sequence).collect::<Vec<_>>(),
            [1, 2]
        );
        assert_eq!(first.next_sequence, Some(2));
        let last = read_notes(&ask(4, None), &stored, &notes).unwrap();
        assert_eq!(last.notes.len(), 1);
        assert_eq!(last.next_sequence, None);
        for bad in [Some(0), Some(201)] {
            assert!(read_notes(&ask(0, bad), &stored, &notes)
                .unwrap_err()
                .starts_with("INVALID_ARGUMENT"));
        }
    }
}
