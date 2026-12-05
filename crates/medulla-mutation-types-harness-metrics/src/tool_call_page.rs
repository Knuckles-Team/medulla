//! The `tool_call_page` statement (MEDULLA-ORCH-VOCAB-R818): the tenant's `:ToolCall`
//! nodes reached by `:hasToolCall` from a `:RunTrace`, newest first, one row each.
//!
//! A row carries the run, the step, the tool, its server, the outcome, the duration, the
//! sandbox flag and the observation time, each as text. It never carries an argument or a
//! result value: only the named properties are read, so the digests held on the node stay
//! on the node. The statement writes nothing.

use std::collections::BTreeMap;

use serde_json::{Map, Value};

/// The statement name.
pub const TOOL_CALL_PAGE: &str = "tool_call_page";
/// The result columns of a row, in order.
pub const TOOL_CALL_COLUMNS: [&str; 9] = [
    "cursor",
    "run",
    "step",
    "tool",
    "server",
    "outcome",
    "duration_ms",
    "sandboxed",
    "observed_at",
];
/// Most rows a page holds.
pub const TOOL_CALL_LIMIT_MAX: u64 = 200;
/// Rows a page holds when the request names no limit.
pub const TOOL_CALL_LIMIT_DEFAULT: u64 = 100;
/// The outcomes a tool call node may report.
pub const TOOL_CALL_OUTCOMES: [&str; 3] = ["ok", "refused", "error"];

const CURSOR_PREFIX: &str = "toolcallcursor:v1:";

fn invalid(detail: impl std::fmt::Display) -> String {
    format!("INVALID_ARGUMENT: {detail}")
}

/// Where a page resumes: after the call `(observed_at, node id)` in newest-first order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolCallCursor {
    observed_at: u64,
    call_id: String,
}

impl ToolCallCursor {
    fn encode(&self) -> String {
        format!("{CURSOR_PREFIX}{}:{}", self.observed_at, self.call_id)
    }

    fn decode(text: &str) -> Option<Self> {
        let rest = text.strip_prefix(CURSOR_PREFIX)?;
        let (observed_at, call_id) = rest.split_once(':')?;
        if call_id.is_empty() {
            return None;
        }
        Some(Self {
            observed_at: observed_at.parse().ok()?,
            call_id: call_id.to_string(),
        })
    }
}

/// One request of the statement.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolCallPageQuery {
    limit: usize,
    after: Option<ToolCallCursor>,
}

impl ToolCallPageQuery {
    /// Decode `after` and `limit`. A cursor that is not one of this statement, or a limit
    /// that is not a non-negative whole number, refuses `INVALID_ARGUMENT`; a whole limit
    /// is clamped to 1 to 200.
    pub fn from_params(
        text_param: impl Fn(&str) -> Option<String>,
        number_param: impl Fn(&str) -> Option<f64>,
    ) -> Result<Self, String> {
        // As the other paged harness reads: a whole number is clamped into range, anything
        // else (fractional, negative) refuses.
        let limit = match number_param("limit") {
            None => TOOL_CALL_LIMIT_DEFAULT,
            Some(value) if value.fract() == 0.0 && value >= 0.0 && value < u64::MAX as f64 => {
                (value as u64).clamp(1, TOOL_CALL_LIMIT_MAX)
            }
            Some(_) => return Err(invalid("$limit must be a non-negative integer")),
        };
        let after = match text_param("after") {
            None => None,
            Some(text) => Some(
                ToolCallCursor::decode(&text)
                    .ok_or_else(|| invalid("$after is not a tool_call_page cursor"))?,
            ),
        };
        Ok(Self {
            limit: limit as usize,
            after,
        })
    }
}

/// One tool call: the node id of its run, its own node id and its properties.
#[derive(Clone, Copy, Debug)]
pub struct ToolCallSource<'a> {
    /// The `:RunTrace` the call hangs from.
    pub run: &'a str,
    /// The `:ToolCall` node id.
    pub call: &'a str,
    /// The properties of the `:ToolCall` node.
    pub props: &'a Map<String, Value>,
}

/// One row of a page: the call node id and its columns as text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolCallRow {
    /// The `:ToolCall` node id.
    pub id: String,
    /// The columns by name; a property the node does not hold is an empty text.
    pub columns: BTreeMap<&'static str, String>,
}

fn whole(props: &Map<String, Value>, key: &str) -> Option<u64> {
    match props.get(key)? {
        Value::Number(number) => number.as_u64(),
        Value::String(text) => text.parse().ok(),
        _ => None,
    }
}

fn text(props: &Map<String, Value>, key: &str) -> String {
    match props.get(key) {
        Some(Value::String(text)) => text.clone(),
        _ => String::new(),
    }
}

fn flag(props: &Map<String, Value>, key: &str) -> String {
    match props.get(key) {
        Some(Value::Bool(value)) => value.to_string(),
        Some(Value::String(text)) if text == "true" || text == "false" => text.clone(),
        _ => String::new(),
    }
}

/// Answer one page over the visible calls: newest first by `observedAtMs`, then by node id,
/// resumed after the cursor and cut at the limit.
#[must_use]
pub fn tool_call_page(query: &ToolCallPageQuery, calls: &[ToolCallSource<'_>]) -> Vec<ToolCallRow> {
    let mut ordered: Vec<(u64, &ToolCallSource<'_>)> = calls
        .iter()
        .map(|call| (whole(call.props, "observedAtMs").unwrap_or(0), call))
        .collect();
    ordered.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.call.cmp(b.1.call)));
    ordered
        .into_iter()
        .filter(|(observed, call)| {
            query.after.as_ref().is_none_or(|after| {
                *observed < after.observed_at
                    || (*observed == after.observed_at && call.call > after.call_id.as_str())
            })
        })
        .take(query.limit)
        .map(|(observed, call)| {
            let props = call.props;
            let outcome = text(props, "toolOutcome");
            let outcome = if TOOL_CALL_OUTCOMES.contains(&outcome.as_str()) {
                outcome
            } else {
                String::new()
            };
            let cell = |value: Option<u64>| value.map(|v| v.to_string()).unwrap_or_default();
            let mut columns = BTreeMap::new();
            columns.insert(
                "cursor",
                ToolCallCursor {
                    observed_at: observed,
                    call_id: call.call.to_string(),
                }
                .encode(),
            );
            columns.insert("run", call.run.to_string());
            columns.insert("step", cell(whole(props, "stepIndex")));
            columns.insert("tool", text(props, "toolName"));
            columns.insert("server", text(props, "toolServer"));
            columns.insert("outcome", outcome);
            columns.insert("duration_ms", cell(whole(props, "durationMs")));
            columns.insert("sandboxed", flag(props, "sandboxed"));
            columns.insert("observed_at", cell(whole(props, "observedAtMs")));
            ToolCallRow {
                id: call.call.to_string(),
                columns,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn props(value: Value) -> Map<String, Value> {
        value.as_object().cloned().unwrap_or_default()
    }

    fn query(after: Option<&str>, limit: Option<f64>) -> Result<ToolCallPageQuery, String> {
        ToolCallPageQuery::from_params(
            |name| {
                (name == "after")
                    .then(|| after.map(str::to_string))
                    .flatten()
            },
            |name| (name == "limit").then_some(limit).flatten(),
        )
    }

    #[test]
    fn a_page_is_newest_first_resumes_after_its_cursor_and_holds_no_value() {
        let old = props(serde_json::json!({
            "toolName": "a", "toolServer": "s", "toolOutcome": "ok", "durationMs": 5,
            "sandboxed": true, "observedAtMs": 10, "stepIndex": 0, "argumentsDigest": "sha256:x"
        }));
        let new = props(serde_json::json!({
            "toolName": "b", "toolOutcome": "refused", "observedAtMs": 30, "stepIndex": 1
        }));
        let tie =
            props(serde_json::json!({"toolName": "c", "toolOutcome": "weird", "observedAtMs": 30}));
        let calls = [
            ToolCallSource {
                run: "r1",
                call: "call:2",
                props: &old,
            },
            ToolCallSource {
                run: "r1",
                call: "call:3",
                props: &new,
            },
            ToolCallSource {
                run: "r2",
                call: "call:4",
                props: &tie,
            },
        ];
        let first = tool_call_page(&query(None, Some(2.0)).unwrap(), &calls);
        let ids: Vec<&str> = first.iter().map(|row| row.id.as_str()).collect();
        assert_eq!(ids, ["call:3", "call:4"]);
        assert_eq!(first[0].columns["outcome"], "refused");
        assert_eq!(
            first[1].columns["outcome"], "",
            "an unknown outcome is not reported"
        );
        assert!(first
            .iter()
            .all(|row| row.columns.keys().copied().eq(TOOL_CALL_COLUMNS
                .iter()
                .copied()
                .collect::<std::collections::BTreeSet<_>>(
            ))));
        let cursor = first[1].columns["cursor"].clone();
        let rest = tool_call_page(&query(Some(&cursor), None).unwrap(), &calls);
        assert_eq!(rest.len(), 1);
        assert_eq!(rest[0].id, "call:2");
        assert_eq!(rest[0].columns["duration_ms"], "5");
        assert_eq!(rest[0].columns["sandboxed"], "true");
        let joined = format!("{rest:?}");
        assert!(!joined.contains("sha256"), "a digest never leaves the node");
    }

    #[test]
    fn an_unknown_cursor_and_a_bad_limit_refuse_invalid_argument() {
        for bad in [
            query(Some("nope"), None),
            query(Some("toolcallcursor:v1:x:y"), None),
        ] {
            assert!(bad.unwrap_err().starts_with("INVALID_ARGUMENT: "));
        }
        for limit in [-1.0, 1.5] {
            assert!(query(None, Some(limit))
                .unwrap_err()
                .starts_with("INVALID_ARGUMENT: "));
        }
        assert_eq!(query(None, Some(0.0)).unwrap().limit, 1);
        assert_eq!(query(None, Some(900.0)).unwrap().limit, 200);
        assert!(tool_call_page(&query(None, None).unwrap(), &[]).is_empty());
    }
}
