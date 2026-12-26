use super::*;

fn row(value: serde_json::Value) -> serde_json::Map<String, serde_json::Value> {
    value.as_object().cloned().unwrap()
}

fn snapshot(sealed_at: u64) -> serde_json::Map<String, serde_json::Value> {
    row(serde_json::json!({
        "type": "AnalysisSnapshot", "analysisDigest": "sha256:ab", "record": "{}",
        "sealedAtMs": sealed_at,
    }))
}

#[test]
fn a_policy_names_retirable_classes_with_positive_retentions() {
    let policy = parse_policy(" AnalysisSnapshot=1000 ,").unwrap();
    assert_eq!(policy.len(), 1);
    assert_eq!(policy[0].class.name, "AnalysisSnapshot");
    assert_eq!(policy[0].retention_ms, 1_000);
    assert!(parse_policy("").unwrap().is_empty());
    for bad in [
        "Doc=1000",
        "SealedRecordTombstone=1000",
        "AnalysisSnapshot",
        "AnalysisSnapshot=soon",
        "AnalysisSnapshot=0",
    ] {
        assert!(parse_policy(bad).is_err(), "{bad}");
    }
}

#[test]
fn an_expired_record_owes_a_deterministic_retirement() {
    let policy = parse_policy("AnalysisSnapshot=1000").unwrap();
    let retired_by = medulla_server_batch_compile::batch_compile::digest::principal_fingerprint(
        "operator:install",
    )
    .unwrap();
    let due = due_retirement(
        "t",
        "g",
        "snap",
        &snapshot(500),
        &policy,
        1_500,
        &retired_by,
    )
    .unwrap();
    assert_eq!(due.digest, "sha256:ab");
    assert_eq!(
        due.retired_at_ms, 1_500,
        "retired at its expiry instant, not the sweep's clock"
    );
    assert_eq!(
        due.retired_by, retired_by,
        "the request carries the originator's stamp, never a service actor"
    );
    assert_eq!(due.idempotency_key, "sealed-retention:g:snap:sha256:ab");
    assert!(due.reason.starts_with("expired: AnalysisSnapshot"));
    due.validate().unwrap();
    let later = due_retirement(
        "t",
        "g",
        "snap",
        &snapshot(500),
        &policy,
        9_999,
        &retired_by,
    )
    .unwrap();
    assert_eq!(later, due, "a later sweep replays the same request");
}

#[test]
fn nothing_else_is_due() {
    let policy = parse_policy("AnalysisSnapshot=1000").unwrap();
    let mut unstamped = snapshot(0);
    unstamped.remove("sealedAtMs");
    let tombstone = row(serde_json::json!({
        "type": "SealedRecordTombstone", "digest": "sha256:ab", "retired_at_ms": 1,
    }));
    let doc = row(serde_json::json!({"type": "Doc", "sealedAtMs": 1}));
    for (label, stored, now) in [
        ("young", snapshot(500), 1_499),
        ("unstamped", unstamped, 9_999),
        ("tombstone", tombstone, 9_999),
        ("ordinary", doc, 9_999),
    ] {
        assert!(
            due_retirement("t", "g", "n", &stored, &policy, now, "stamp").is_none(),
            "{label}"
        );
    }
    assert!(due_retirement("t", "g", "snap", &snapshot(1), &[], 9_999, "stamp").is_none());
}

// spec: MEDULLA-PLACEMENT-R790.3
#[test]
fn the_sweep_runs_as_the_installing_operator_or_the_local_owner_and_never_as_a_service_actor() {
    // The anonymous engine runs the sweep under its own local identity.
    assert_eq!(sweep_originator(true, None).unwrap(), "anonymous");
    assert_eq!(
        sweep_originator(true, Some("operator:install")).unwrap(),
        "anonymous",
        "the anonymous engine runs under its own identity, never the installer"
    );
    // A secured engine runs under the operator that installed the policy.
    assert_eq!(
        sweep_originator(false, Some("operator:install")).unwrap(),
        "operator:install"
    );
    // A secured engine whose install names no operator refuses with the typed
    // code; it never falls back to a standing service identity.
    let refusal = sweep_originator(false, None).unwrap_err();
    assert!(
        refusal.contains("SEALED_RETENTION_NO_ORIGINATOR"),
        "{refusal}"
    );
    assert!(sweep_originator(false, Some("   ")).is_err());
    // The retired-by stamp is the originator's fingerprint — the same stamp the
    // dispatch path derives from the verified caller — and it is deterministic,
    // so a replayed sweep carries the same request.
    let stamp = medulla_server_batch_compile::batch_compile::digest::principal_fingerprint(
        "operator:install",
    )
    .expect("a named operator fingerprints");
    assert!(stamp.starts_with("principal:sha256:"), "{stamp}");
    assert_eq!(
        stamp,
        medulla_server_batch_compile::batch_compile::digest::principal_fingerprint(
            "operator:install"
        )
        .expect("the stamp is deterministic")
    );
}

// spec: MEDULLA-PLACEMENT-R790.3
#[cfg(feature = "jobs")]
#[test]
fn the_registry_set_is_the_retire_scope_and_nothing_else() {
    // The Sealed-record-expiry row of the classification table: the served
    // `RetireSealedRecord` method's own scope, and nothing else.
    assert_eq!(
        medulla_jobs::actor_authority::SEALED_RETENTION_SCOPES,
        &["record:retire"]
    );
}
