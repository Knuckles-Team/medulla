//! Stored decisions of release 3.3.5 in the form of this release (MEDULLA-DECISION-ENGINE-R829.5).
//!
//! A decision is stored as it was made and never written again. A reader that cannot decode a
//! stored decision asks here for its current form. Each step changes one field whose earlier
//! meaning is the same or follows from the row itself; everything else stays as it is, so a row
//! that is damaged still fails to decode.

use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

/// Decode the JSON body of a stored decision record.
pub fn decode_decision_body<T: DeserializeOwned>(body: &[u8]) -> Result<T, serde_json::Error> {
    serde_json::from_slice(body).or_else(|error| {
        serde_json::from_slice(body)
            .ok()
            .and_then(decode_previous)
            .ok_or(error)
    })
}

/// Decode `stored` after bringing it to the current form.
pub(crate) fn decode_previous<T: DeserializeOwned>(mut stored: Value) -> Option<T> {
    current_form(&mut stored);
    serde_json::from_value(stored).ok()
}

fn current_form(value: &mut Value) {
    match value {
        Value::Array(items) => items.iter_mut().for_each(current_form),
        Value::Object(row) => {
            advisory_total(row);
            uncovered_capability(row);
            harness_part(row);
            fanout_entry(row);
            step_verdict(row);
            harness_adoption(row);
            row.values_mut().for_each(current_form);
        }
        _ => {}
    }
}

fn is(row: &Map<String, Value>, field: &str, word: &str) -> bool {
    row.get(field).and_then(Value::as_str) == Some(word)
}

fn rename(row: &mut Map<String, Value>, from: &str, to: &str) {
    if row.contains_key(to) {
        return;
    }
    if let Some(value) = row.remove(from) {
        row.insert(to.to_string(), value);
    }
}

/// An advisory held a score for every ranked candidate.
fn advisory_total(row: &mut Map<String, Value>) {
    if !is(row, "outcome", "advisory") || row.contains_key("ranked_total") {
        return;
    }
    if let Some(total) = row.get("scores").and_then(Value::as_array).map(Vec::len) {
        row.insert("ranked_total".to_string(), Value::from(total));
    }
}

fn uncovered_capability(row: &mut Map<String, Value>) {
    if is(row, "reason", "uncovered_capability") {
        rename(row, "iri", "capability");
    }
}

fn harness_part(row: &mut Map<String, Value>) {
    let decided = is(row, "status", "decided") && row.contains_key("value");
    let abstained = is(row, "status", "abstained") && row.contains_key("conservative_default");
    if decided || abstained {
        rename(row, "status", "decision");
    }
}

fn fanout_entry(row: &mut Map<String, Value>) {
    let ended = is(row, "status", "ok") || is(row, "status", "failed");
    let entry = row.contains_key("value") || row.contains_key("receipt_id");
    if ended && entry && row.contains_key("task_id") {
        rename(row, "status", "outcome");
    }
}

/// A check either passed or failed; an uncertain one did not exist.
fn step_verdict(row: &mut Map<String, Value>) {
    if !row.contains_key("trace_digest") || !row.contains_key("check_digests") {
        return;
    }
    if let Some(passed) = row.get("passed").and_then(Value::as_bool) {
        row.remove("passed");
        let outcome = if passed { "verified" } else { "failed" };
        row.insert("outcome".to_string(), Value::from(outcome));
    }
}

/// The answer of a harness adoption also named the adoption it superseded.
fn harness_adoption(row: &mut Map<String, Value>) {
    if row.contains_key("adopted_harness_ref") && row.contains_key("lesson_ref") {
        row.remove("supersedes_ref");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decision_jobs::{decode_artifact, encode_artifact};
    use medulla_decision_run_types::decision::statistical::log::HarnessAdoptionStored;
    use medulla_decision_statistical_types::decision::trajectory_verdict::{
        StepOutcome, StepVerdict,
    };
    use medulla_decision_types::decision::record::AbstainReason;
    use medulla_decision_types::decision::statistical::harness_config::HarnessPart;
    use medulla_decision_types::decision::statistical::StatisticalOutcome;
    use serde_json::json;

    fn stored<T: DeserializeOwned>(row: &Value) -> Result<T, String> {
        decode_artifact(&encode_artifact(row).unwrap(), "row")
    }

    // spec: MEDULLA-DECISION-ENGINE-R829.5
    #[test]
    fn a_stored_decision_of_the_previous_release_reads_in_the_current_form() {
        let score = json!({ "option_id": "a", "score": { "scale": "q32", "value": 1 } });
        let row = json!({ "outcome": "advisory", "scores": [score], "calibrated": false });
        let StatisticalOutcome::Advisory { ranked_total, .. } = stored(&row).unwrap() else {
            panic!("an advisory stays an advisory");
        };
        assert_eq!(ranked_total, 1);
        assert_eq!(
            decode_decision_body::<StatisticalOutcome>(row.to_string().as_bytes()).unwrap(),
            stored(&row).unwrap()
        );

        assert_eq!(
            stored::<AbstainReason>(&json!({ "reason": "uncovered_capability", "iri": "c" })),
            Ok(AbstainReason::UncoveredCapability {
                capability: "c".into()
            })
        );
        assert_eq!(
            stored::<HarnessPart<u32>>(&json!({ "status": "decided", "value": 3 })),
            Ok(HarnessPart::Decided { value: 3 })
        );
        let adoption = json!({
            "adopted_harness_ref": "h", "contrast_ref": "c", "lesson_ref": "l",
            "supersedes_ref": null, "replayed": false,
        });
        let adoption: HarnessAdoptionStored = stored(&adoption).unwrap();
        assert_eq!(adoption.adopted_harness_ref, "h");
        for (passed, outcome) in [(true, StepOutcome::Verified), (false, StepOutcome::Failed)] {
            let row = json!({
                "step_id": "s", "passed": passed, "trace_digest": "a".repeat(64),
                "check_digests": [],
            });
            assert_eq!(stored::<StepVerdict>(&row).unwrap().outcome, outcome);
        }
    }

    // spec: MEDULLA-DECISION-ENGINE-R829.5
    #[test]
    fn a_damaged_decision_is_refused() {
        let refused = Err("CORRUPT_DECISION_ARTIFACT: invalid row".to_string());
        for row in [
            json!({ "outcome": "advisory", "calibrated": false }),
            json!({ "outcome": "advisory", "scores": [], "calibrated": false, "more": 1 }),
        ] {
            assert_eq!(stored::<StatisticalOutcome>(&row), refused);
        }
    }
}
