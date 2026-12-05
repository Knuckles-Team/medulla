//! The attention-promotion sub-surface of the KV cache (MEDULLA-DURABLE-KERNEL-R083.9.5).
//!
//! `POST /kv/attention/<session>` takes one attention report and answers the promotion
//! plan; `DELETE /kv/attention/<session>` ends the session. Like [`super::fork`], this is
//! a route enum, a resolver and one `serve`; the bearer guard of `handle` covers it with
//! no auth code of its own.

use medulla_kvcache::{valid_session_token, AttentionReport, KvTierError};

use super::metrics::PromoteEvent;
use super::{tier_refusal, KvCacheStore, KvResponse, ReplyStatus};
use medulla_server_api_knob_config::http1::HttpMessage;

/// A route on the promotion surface.
pub(super) enum PromoteRoute<'a> {
    /// `POST /kv/attention/<session>` — one report in, one plan out.
    Report(&'a str),
    /// `DELETE /kv/attention/<session>` — end the session.
    End(&'a str),
    /// Any other method on a path under `/kv/attention/`.
    NotAllowed,
}

/// Resolve `rest` (the path under `/kv/`) against `method`. `None` means the path is not
/// under `attention/` and the caller falls through to the other routes.
pub(super) fn route<'a>(method: &str, rest: &'a str) -> Option<PromoteRoute<'a>> {
    let session = rest.strip_prefix("attention/")?;
    Some(match method {
        "POST" => PromoteRoute::Report(session),
        "DELETE" => PromoteRoute::End(session),
        _ => PromoteRoute::NotAllowed,
    })
}

impl PromoteRoute<'_> {
    /// Execute this route against the store.
    pub(super) fn serve(self, store: &KvCacheStore, req: &HttpMessage) -> KvResponse {
        match self {
            Self::Report(session) => report(store, session, &req.body),
            Self::End(session) => end(store, session),
            Self::NotAllowed => super::method_not_allowed(),
        }
    }
}

/// `POST /kv/attention/<session>`: parse the report, plan, answer.
fn report(store: &KvCacheStore, session: &str, body: &[u8]) -> KvResponse {
    if !valid_session_token(session) {
        return refuse(KvTierError::AttentionReportInvalid);
    }
    let Ok(report) = serde_json::from_slice::<AttentionReport>(body) else {
        return refuse(KvTierError::AttentionReportInvalid);
    };
    match store.plan_promotion(session, &report) {
        Ok(plan) => match serde_json::to_string(&plan) {
            Ok(json) => KvResponse::json(ReplyStatus::Ok, json),
            Err(_) => KvResponse::error(
                ReplyStatus::InternalServerError,
                "StoreError",
                "failed to encode the plan",
            ),
        },
        Err(refusal) => refuse(refusal),
    }
}

/// `DELETE /kv/attention/<session>`: end the session and clear its tally.
fn end(store: &KvCacheStore, session: &str) -> KvResponse {
    if !valid_session_token(session) {
        return refuse(KvTierError::AttentionReportInvalid);
    }
    store.end_session(session);
    KvResponse::empty(ReplyStatus::NoContent)
}

/// A refusal of the promotion surface, counted by its kind.
fn refuse(refusal: KvTierError) -> KvResponse {
    let event = if refusal == KvTierError::AttentionStepStale {
        PromoteEvent::Stale
    } else {
        PromoteEvent::Refused
    };
    super::metrics::global().promote_event(event, 1);
    tier_refusal(refusal)
}

#[cfg(test)]
mod tests {
    use super::super::tests::{req, store};
    use super::super::{handle_authorized, KvCacheStore};
    use super::*;
    use medulla_kvcache::PromoteKnobs;

    fn report_body(step: u64, capacity: u32, resident: &[&str], masses: &[(&str, f64)]) -> Vec<u8> {
        serde_json::json!({
            "model_id": "m",
            "model_version": "r1",
            "step": step,
            "capacity_blocks": capacity,
            "resident": resident,
            "blocks": masses
                .iter()
                .map(|(hash, mass)| serde_json::json!({ "hash": hash, "mass": mass }))
                .collect::<Vec<_>>(),
        })
        .to_string()
        .into_bytes()
    }

    // spec: MEDULLA-DURABLE-KERNEL-R083.9.5
    #[test]
    fn routes_resolve_and_other_methods_answer_405() {
        assert!(matches!(
            route("POST", "attention/s-1"),
            Some(PromoteRoute::Report("s-1"))
        ));
        assert!(matches!(
            route("DELETE", "attention/s-1"),
            Some(PromoteRoute::End("s-1"))
        ));
        assert!(
            route("POST", "attention").is_none(),
            "a bare name is a block"
        );
        assert!(route("POST", "stats").is_none());
        assert!(route("GET", "snapshot/1").is_none());

        let s = store();
        for method in ["GET", "PUT", "HEAD", "PATCH"] {
            let reply = handle_authorized(&s, &req(method, "/kv/attention/s-1", b"", &[]));
            assert_eq!(reply.status, "405 Method Not Allowed", "{method}");
        }
        // The report route answers the plan JSON.
        let body = report_body(1, 2, &[], &[("a", 1.0), ("b", 5.0), ("c", 0.0)]);
        let reply = handle_authorized(&s, &req("POST", "/kv/attention/s-1", &body, &[]));
        assert_eq!(reply.status, "200 OK");
        assert_eq!(reply.content_type, "application/json");
        let plan: serde_json::Value = serde_json::from_slice(&reply.body).unwrap();
        assert_eq!(plan["step"], 1);
        assert!(plan["promote"].is_array() && plan["demote"].is_array());
        // The end route answers 204, also for a session that is gone.
        for _ in 0..2 {
            let reply = handle_authorized(&s, &req("DELETE", "/kv/attention/s-1", b"", &[]));
            assert_eq!(reply.status, "204 No Content");
        }
    }

    // spec: MEDULLA-DURABLE-KERNEL-R083.9.6
    #[test]
    fn each_refusal_answers_its_code_and_changes_no_state() {
        let knobs = PromoteKnobs {
            report_max_blocks: 3,
            ..PromoteKnobs::default()
        };
        let s = KvCacheStore::new().with_promote_knobs(knobs);
        let post = |path: &str, body: &[u8]| handle_authorized(&s, &req("POST", path, body, &[]));
        let code = |reply: &KvResponse| {
            serde_json::from_slice::<serde_json::Value>(&reply.body).unwrap()["error"]
                .as_str()
                .unwrap()
                .to_string()
        };

        // A report that does not parse, a bad token, an oversize report, a capacity over
        // the cap, a negative mass and a resident block it does not list: 400 each.
        let ok = report_body(5, 2, &[], &[("a", 1.0), ("b", 2.0)]);
        let invalid: Vec<(String, Vec<u8>)> = vec![
            ("/kv/attention/s".into(), b"not json".to_vec()),
            ("/kv/attention/bad token".into(), ok.clone()),
            ("/kv/attention/".into(), ok.clone()),
            (
                "/kv/attention/s".into(),
                report_body(5, 2, &[], &[("a", 1.0), ("b", 1.0), ("c", 1.0), ("d", 1.0)]),
            ),
            (
                "/kv/attention/s".into(),
                report_body(5, 4, &[], &[("a", 1.0)]),
            ),
            (
                "/kv/attention/s".into(),
                report_body(5, 1, &[], &[("a", -1.0)]),
            ),
            (
                "/kv/attention/s".into(),
                report_body(5, 1, &["zz"], &[("a", 1.0)]),
            ),
        ];
        for (path, body) in &invalid {
            let reply = post(path, body);
            assert_eq!(reply.status, "400 Bad Request", "{path}");
            assert_eq!(code(&reply), "KV_ATTENTION_REPORT_INVALID");
        }
        assert_eq!(s.session_count(), 0, "a refused report keeps no session");

        // A stale step is a 409 and keeps the session where it was.
        assert_eq!(post("/kv/attention/s", &ok).status, "200 OK");
        let stale = post("/kv/attention/s", &report_body(4, 2, &[], &[("a", 1.0)]));
        assert_eq!(stale.status, "409 Conflict");
        assert_eq!(code(&stale), "KV_ATTENTION_STEP_STALE");
        // Another model revision is a 409 too.
        let mut other: serde_json::Value = serde_json::from_slice(&ok).unwrap();
        other["step"] = 9.into();
        other["model_version"] = "r2".into();
        let mismatch = post("/kv/attention/s", other.to_string().as_bytes());
        assert_eq!(mismatch.status, "409 Conflict");
        assert_eq!(code(&mismatch), "KV_MODEL_VERSION_MISMATCH");
        assert_eq!(s.session_count(), 1);
        // The same step still replays the plan: neither refusal moved it.
        assert_eq!(post("/kv/attention/s", &ok).status, "200 OK");

        // The precision and budget refusals.
        let put = |path: &str, headers: &[(&str, &str)], body: &[u8]| {
            handle_authorized(&s, &req("PUT", path, body, headers))
        };
        let unsupported = put("/kv/blk", &[("x-medulla-kv-precision", "q4")], b"x");
        assert_eq!(unsupported.status, "400 Bad Request");
        assert_eq!(code(&unsupported), "KV_PRECISION_UNSUPPORTED");
        let base = put("/kv/blk", &[("x-medulla-kv-precision", "k2v1-g128")], b"x");
        assert_eq!(base.status, "409 Conflict");
        assert_eq!(code(&base), "KV_PRECISION_BASE_MISSING");
        let missing = handle_authorized(
            &s,
            &req("GET", "/kv/blk", b"", &[("x-medulla-kv-precision", "q8")]),
        );
        assert_eq!(missing.status, "404 Not Found");
        assert_eq!(code(&missing), "KV_PRECISION_UNAVAILABLE");
        let bad_token = put(
            "/kv/blk",
            &[
                ("x-medulla-kv-precision", "q8"),
                ("x-medulla-kv-session", "a/b"),
            ],
            b"x",
        );
        assert_eq!(bad_token.status, "400 Bad Request");
        // Nothing was stored by any refusal.
        for precision in ["raw", "q8", "k2v1-g128"] {
            let exists = handle_authorized(
                &s,
                &req(
                    "GET",
                    "/kv/blk/exists",
                    b"",
                    &[("x-medulla-kv-precision", precision)],
                ),
            );
            assert!(String::from_utf8_lossy(&exists.body).contains("\"exists\":false"));
        }
    }
}
