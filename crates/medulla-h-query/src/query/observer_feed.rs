//! The query observer event (MEDULLA-FEDERATED-QUERY-R745): every served UQL, SQL, unified or
//! natural-language query appends one `query` event to the caller tenant's observer feed. The
//! event holds the language, the duration, the row count and a digest of the query text; it
//! never holds the query text, a parameter value or a row value. The emit never blocks the
//! answer and never changes it.

use std::collections::BTreeMap;
use std::time::Instant;

use medulla_protocol_types::protocol::Method;
use medulla_protocol_types_result_contract::result_contract::observer::{
    ObserverDraft, ObserverKind,
};
use medulla_protocol_types_result_contract::support_04::{Response, ResultPayload};
use medulla_store::redb_store::observer_log::ObserverFeed;
use sha2::{Digest, Sha256};

/// One served query as the emit sees it: its language and the digest of its text.
pub struct QueryCall {
    language: &'static str,
    digest: String,
    started: Instant,
}

/// The first 16 hex digits of the SHA-256 of `text` with every run of whitespace collapsed to
/// one space and the ends trimmed.
pub fn query_digest(text: &str) -> String {
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let digest = Sha256::digest(collapsed.as_bytes());
    hex::encode(digest)[..16].to_string()
}

impl QueryCall {
    /// The call of a served query method, or `None` for any other method.
    pub fn of(method: &Method) -> Option<Self> {
        let (language, text) = match method {
            Method::Uql { text, .. } => ("uql", text.clone()),
            Method::Sql { query, .. } => ("sql", query.clone()),
            Method::UnifiedQuery { plan, .. } => ("unified", serde_json::to_string(plan).ok()?),
            Method::NlQuery { text, .. } => ("nl", text.clone()),
            _ => return None,
        };
        Some(Self {
            language,
            digest: query_digest(&text),
            started: Instant::now(),
        })
    }
}

/// How many rows a result payload holds: an array's length, or the `rows` array of an object.
fn rows_of(payload: &ResultPayload) -> usize {
    let ResultPayload::Raw(bytes) = payload else {
        return 0;
    };
    match rmp_serde::from_slice::<serde_json::Value>(bytes) {
        Ok(serde_json::Value::Array(rows)) => rows.len(),
        Ok(serde_json::Value::Object(fields)) => fields
            .get("rows")
            .and_then(serde_json::Value::as_array)
            .map_or(0, Vec::len),
        _ => 0,
    }
}

/// Whether an error is a declared refusal code (`ACCESS_DENIED`, `INVALID_ARGUMENT: ...`) and
/// not an engine failure. The wire answers an uncoded failure with `INTERNAL`, which is the
/// engine failing, not a refusal.
fn is_refusal(error: &str) -> bool {
    let code = error.split(':').next().unwrap_or("");
    code != "INTERNAL"
        && !code.is_empty()
        && code
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
}

/// Send one `query` event for `call` and its `response` through `feed`, under `tenant`.
pub fn emit_query_event(feed: &ObserverFeed, tenant: &str, call: &QueryCall, response: &Response) {
    let state = match &response.error {
        None => "ok",
        Some(error) if is_refusal(error) => "refused",
        Some(_) => "error",
    };
    let rows = response.result.as_ref().map_or(0, rows_of);
    let attrs: BTreeMap<String, String> = [
        ("language".to_string(), call.language.to_string()),
        (
            "duration_ms".to_string(),
            call.started.elapsed().as_millis().to_string(),
        ),
        ("rows".to_string(), rows.to_string()),
        ("query_digest".to_string(), call.digest.clone()),
    ]
    .into_iter()
    .collect();
    feed.try_send(
        tenant,
        ObserverDraft {
            kind: ObserverKind::Query,
            subject: None,
            outcome: Some(state.to_string()),
            refusal: None,
            attrs,
        },
    );
}
