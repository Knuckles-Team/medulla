//! A line that is refused for its content does not stop the lines behind it.

use super::*;
use medulla_store::redb_store::read_audit_chain_scope;
use medulla_store_apply::redb_store::operation_audit_tests::event;
use medulla_types_contract::readiness_report::refused_audits_entry;
use std::time::Duration;

// spec: MEDULLA-IDENTITY-R610.5
#[tokio::test(flavor = "multi_thread")]
async fn a_line_refused_for_its_content_is_replaced_and_the_next_ones_follow() {
    let _env_read_lock = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let dir = tempfile::tempdir().expect("tempdir");
    let folder = dir.path().to_string_lossy().to_string();
    let backend: Arc<dyn PersistenceBackend> =
        Arc::new(RedbBackend::open_with_shards(folder, 64, 1).expect("open"));
    let chain = |tenant: &str| read_audit_chain_scope(tenant, "__commons__");
    let of = |tenant: &str, principal: &str, request: &str, status: &str| OperationAuditEvent {
        tenant: tenant.to_string(),
        principal: principal.to_string(),
        ..event(request, status)
    };

    // The store never takes this one: it has no reservation.
    let lost = of("a", "usr:a", "never-reserved", "ok");
    queue(&backend, chain("a"), vec![lost]).unwrap();
    // A mail address and a tenant that are no tokens are named by their digests.
    let odd = of("Müller & Co", "jo|o@example.org", "odd", "error");
    queue_audit(&backend, chain("Müller & Co"), &odd, AuditEvent::Succeed).unwrap();
    let good = of("b", "usr:b", "good", "ok");
    let open = OpenAudit::reserve(backend.clone(), chain("b"), good).unwrap();
    open.close(AuditEvent::Succeed).unwrap();
    assert!(medulla_server_api::read_audit::settle(Duration::from_secs(20)).await);

    let redb = backend.as_redb().unwrap();
    let lines = |tenant: &'static str| async move {
        let page = redb
            .audit_list(chain(tenant).as_str(), tenant, None, None, None, 10)
            .await
            .unwrap();
        let lines = page.records.into_iter().map(|record| record.event_line);
        lines.collect::<Vec<_>>()
    };
    let replaced = lines("a").await;
    assert_eq!(replaced.len(), 2, "{replaced:?}");
    for part in [
        "principal=usr:a",
        "reason=AUDIT_RESERVATION_REQUIRED",
        "status=ok",
        "at_unix_ms=",
    ] {
        assert!(replaced[1].contains(part), "{replaced:?}");
    }
    let named = lines("Müller & Co").await;
    assert_eq!(named.len(), 2, "{named:?}");
    assert!(
        named[1].contains("|principal=principal:sha256:"),
        "{named:?}"
    );
    assert!(!named[1].contains("example.org"), "{named:?}");
    assert_eq!(lines("b").await.len(), 2);

    let entry = refused_audits_entry().expect("the replaced line is counted");
    assert_eq!(entry.state_text, "ready");
    let reason = entry.reason.unwrap();
    assert!(
        reason.contains("replaced for their content since this start: 1,"),
        "{reason}"
    );
    redb.shutdown();
}
