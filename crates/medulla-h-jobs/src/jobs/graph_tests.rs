//! Private graph-ref cache tests for the analytics job handler.

use super::*;
use medulla_kernel::lock_recovery::WriteRecovery;

#[cfg(test)]
mod resolve_core_ref_tests {
    use super::*;
    use medulla_core::registry::GraphRegistry;
    use medulla_protocol_types_result_contract::support_04::GraphType;

    /// A unique-enough name per call so parallel `cargo test` threads sharing
    /// the ONE process-wide `opaque_graph_ref_index()` singleton never collide
    /// on the same digest.
    fn unique_name(label: &str) -> String {
        static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        format!("w1b-resolve-core-ref-test-{label}-{n}-{nanos}")
    }

    #[test]
    fn resolves_every_resident_graph_by_its_opaque_ref_after_a_cold_scan() {
        let mut registry = GraphRegistry::new();
        let a = unique_name("a");
        let b = unique_name("b");
        registry.create_graph(&a, GraphType::Agent, None).unwrap();
        registry.create_graph(&b, GraphType::Team, None).unwrap();

        let ref_a = native_opaque_ref("graph", &a);
        let ref_b = native_opaque_ref("graph", &b);

        let (name, kind, _core) = resolve_opaque_graph_ref(&registry, &ref_a).unwrap();
        assert_eq!(name, a);
        assert_eq!(kind, GraphType::Agent);

        let (name, kind, _core) = resolve_opaque_graph_ref(&registry, &ref_b).unwrap();
        assert_eq!(name, b);
        assert_eq!(kind, GraphType::Team);

        assert!(resolve_opaque_graph_ref(&registry, "eg:graph:not-a-real-digest").is_none());
    }

    #[test]
    fn a_warm_cache_hit_still_returns_the_live_registry_entry() {
        let mut registry = GraphRegistry::new();
        let name = unique_name("warm");
        registry
            .create_graph(&name, GraphType::Agent, None)
            .unwrap();
        let graph_ref = native_opaque_ref("graph", &name);

        // Cold lookup: falls back to the full scan and populates the index.
        let first = resolve_opaque_graph_ref(&registry, &graph_ref).unwrap();
        assert_eq!(first.0, name);

        // Warm lookup: same digest, same registry -- must take the cache-hit
        // path and still resolve to the live entry.
        let second = resolve_opaque_graph_ref(&registry, &graph_ref).unwrap();
        assert_eq!(second.0, name);
        assert_eq!(second.1, GraphType::Agent);
    }

    #[test]
    fn a_poisoned_cache_entry_can_only_waste_a_rescan_never_resolve_the_wrong_graph() {
        let mut registry = GraphRegistry::new();
        let real_name = unique_name("real");
        registry
            .create_graph(&real_name, GraphType::Agent, None)
            .unwrap();
        let real_ref = native_opaque_ref("graph", &real_name);

        // Directly poison the shared process-wide index with a WRONG name for
        // this exact digest, simulating a stale or corrupted cache entry --
        // e.g. left over from a deleted graph whose name got reused for a
        // digest collision class this test forces by hand.
        opaque_graph_ref_index()
            .write_recovering("opaque graph-ref cache")
            .insert(real_ref.clone(), "not-the-real-graph-name".to_string());

        // The live registry has no graph by that poisoned name, so the digest
        // re-verification must reject the cache hit and fall back to a fresh
        // scan -- resolving to the REAL graph, never the poisoned name and
        // never `None`.
        let resolved = resolve_opaque_graph_ref(&registry, &real_ref);
        assert_eq!(resolved.map(|(name, _, _)| name), Some(real_name));
    }

    #[test]
    fn a_deleted_graphs_stale_cache_entry_resolves_to_none_not_a_wrong_graph() {
        let mut registry = GraphRegistry::new();
        let name = unique_name("deleted");
        registry
            .create_graph(&name, GraphType::Agent, None)
            .unwrap();
        let graph_ref = native_opaque_ref("graph", &name);

        // Populate the cache while the graph is still live.
        assert!(resolve_opaque_graph_ref(&registry, &graph_ref).is_some());

        registry.delete_graph(&name).unwrap();

        // The index may still hold `graph_ref -> name`, but the live registry
        // no longer backs it -- must resolve to `None`, never a stale core.
        assert!(resolve_opaque_graph_ref(&registry, &graph_ref).is_none());
    }
}

// MEDULLA-DURABLE-KERNEL-R082.2: exercise the same typed governor used by Submit.
#[cfg(test)]
mod mine_associate_submission_tests {
    use super::*;
    use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;

    fn authority() -> CarrierAuthority {
        CarrierAuthority::from_verified(&VerifiedRequestContext::from_verified_claims(
            medulla_identity_core_types::acl::RequestContextClaims {
                principal: "analytics-test".into(),
                agent_id: "analytics-test".into(),
                tenant: "analytics-test-tenant".into(),
                audience: "medulla".into(),
                policy_version: "test".into(),
                ..Default::default()
            },
            "analytics-test-key".into(),
        ))
        .unwrap()
    }

    fn govern(
        kind: JobKind,
    ) -> Result<(JobKind, String, String, serde_json::Value), Box<Response>> {
        govern_job_kind(
            &authority(),
            82,
            kind,
            JobGovernance {
                policy_fingerprint: "policy:test",
                purpose: "",
                score_rows: None,
                required_capabilities: &mut Vec::new(),
            },
        )
    }

    fn mining_kind(support: f64, confidence: f64, algorithm: &str) -> JobKind {
        JobKind::MineAssociate {
            transactions: vec![vec!["eg:item:a".into(), "eg:item:b".into()]],
            min_support: support,
            min_confidence: confidence,
            algorithm: algorithm.into(),
        }
    }

    // spec: MEDULLA-DURABLE-KERNEL-R082.2
    #[test]
    fn mine_associate_invalid_parameters_have_typed_bounded_refusals() {
        for invalid in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -0.01, 1.01] {
            for (support, confidence) in [(invalid, 0.5), (0.1, invalid)] {
                let response = govern(mining_kind(support, confidence, "fpgrowth")).unwrap_err();
                assert_eq!(response.id, 82);
                assert_eq!(response.error.as_deref(), Some("INVALID_ARGUMENT"));
                assert_eq!(
                    response.error_detail.as_deref(),
                    Some("association job thresholds are invalid")
                );
                assert!(response.result.is_none());
            }
        }
        for algorithm in ["", "unknown", "fpgrowth\nprivate-input", "private-input"] {
            let response = govern(mining_kind(0.1, 0.5, algorithm)).unwrap_err();
            assert_eq!(response.error.as_deref(), Some("INVALID_ARGUMENT"));
            assert_eq!(
                response.error_detail.as_deref(),
                Some("unsupported association job algorithm")
            );
        }
    }

    // spec: MEDULLA-PLACEMENT-R003.3
    #[test]
    fn mine_associate_accepts_thirty_one_distinct_items_and_refuses_thirty_two() {
        for count in [31, 32] {
            let transactions = vec![(0..count).map(|i| format!("item:{i}")).collect()];
            let outcome = govern(JobKind::MineAssociate {
                transactions,
                min_support: 0.1,
                min_confidence: 0.5,
                algorithm: "fpgrowth".into(),
            });
            if count == 31 {
                let (kind, _, _, _) = outcome.expect("the distinct-item cap is inclusive");
                match kind {
                    JobKind::MineAssociate { transactions, .. } => {
                        assert_eq!(transactions[0].len(), 31);
                        assert!(transactions[0]
                            .iter()
                            .all(|item| item.starts_with("eg:analytics_item:")));
                        assert_eq!(
                            transactions
                                .iter()
                                .flatten()
                                .collect::<std::collections::BTreeSet<_>>()
                                .len(),
                            31
                        );
                    }
                    _ => panic!("expected association job"),
                }
            } else {
                let response = outcome.expect_err("one item above the cap must be refused");
                assert_eq!(response.id, 82);
                assert_eq!(response.error.as_deref(), Some("INVALID_ARGUMENT"));
                assert_eq!(
                    response.error_detail.as_deref(),
                    Some("association job exceeds the distinct-item limit")
                );
                assert!(response.result.is_none());
            }
        }
    }

    // spec: MEDULLA-PLACEMENT-R003.5
    #[test]
    fn mine_associate_accepts_plain_item_references_and_stores_opaque_refs() {
        let (kind, _, _, _) = govern(JobKind::MineAssociate {
            transactions: vec![vec!["raw-label".into()]],
            min_support: 0.1,
            min_confidence: 0.5,
            algorithm: "fpgrowth".into(),
        })
        .expect("plain item labels are mapped before durable submission");
        match kind {
            JobKind::MineAssociate { transactions, .. } => {
                assert_eq!(transactions.len(), 1);
                assert_eq!(transactions[0].len(), 1);
                assert!(transactions[0][0].starts_with("eg:analytics_item:"));
                assert_ne!(transactions[0][0], "raw-label");
            }
            _ => panic!("expected association job"),
        }
    }

    // spec: MEDULLA-PLACEMENT-R790.2
    #[test]
    fn a_dispatch_kind_is_refused_by_the_served_submit_path() {
        let response = govern(JobKind::Dispatch {
            graph: "any-graph".into(),
            method_msgpack: Vec::new(),
        })
        .expect_err("the served Submit refuses the engine-internal dispatch kind");
        assert_eq!(response.id, 82);
        assert_eq!(response.error.as_deref(), Some("INVALID_ARGUMENT"));
        assert_eq!(
            response.error_detail.as_deref(),
            Some("dispatch jobs are engine-internal and cannot be submitted")
        );
        assert!(response.result.is_none());
    }
}

// MEDULLA-DURABLE-KERNEL-R082.1: a submitted MineAssociate job completes on the
// colocated executor with no external worker connected.
#[cfg(test)]
mod colocated_executor_tests {
    use medulla_persistence::redb_backend::RedbBackend;
    use medulla_protocol_types::protocol::Method;
    use medulla_protocol_types_result_contract::support_04::{GraphType, Response, ResultPayload};
    use medulla_server_api::state::ServerState;
    use medulla_server_auth::auth::{
        dispatch_test_on_heap, scoped_test_request_on, ScopedTestCaller,
    };
    use medulla_work_types::jobs::{JobKind, JobOp, SubmitJobSpec};
    use std::sync::Arc;
    use std::time::Duration;
    use tokio::sync::RwLock;

    const SECRET: &str = "colocated-executor-test-secret";
    const ISSUER: &str = "colocated-executor-test-issuer";
    const TENANT: &str = "tenant-shared";
    const GRAPH: &str = "colocated-executor-test";

    fn next_nonce() -> u64 {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    }

    async fn call(state: &Arc<RwLock<ServerState>>, id: u64, method: Method) -> Response {
        let request = scoped_test_request_on(
            SECRET,
            id,
            GRAPH,
            method,
            ScopedTestCaller {
                principal: ISSUER,
                tenant: TENANT,
                scopes: &["*"],
                nonce: &format!("colocated-executor-nonce-{id}-{}", next_nonce()),
                idempotency_key: &format!("colocated-executor-key-{id}-{}", next_nonce()),
            },
        );
        dispatch_test_on_heap(state, request).await
    }

    fn json_of(response: Response) -> serde_json::Value {
        assert!(response.error.is_none(), "{:?}", response.error);
        match response.result.expect("a result payload") {
            ResultPayload::Json(value) => value,
            ResultPayload::Raw(bytes) => rmp_serde::from_slice(&bytes).unwrap(),
            other => panic!("unexpected payload {other:?}"),
        }
    }

    fn submit_spec() -> SubmitJobSpec {
        SubmitJobSpec {
            graph: GRAPH.to_string(),
            tenant: String::new(),
            actor: String::new(),
            purpose: "colocated-executor".to_string(),
            priority: 0,
            deadline_unix_ms: None,
            quota_cpu_ms: None,
            memory_bytes: None,
            io_bytes: None,
            output_bytes: None,
            worker_pool: String::new(),
            worker_region: String::new(),
            required_capabilities: Vec::new(),
            max_attempts: 1,
            backoff_ms: 0,
            kind: JobKind::MineAssociate {
                transactions: vec![
                    vec!["item-a".to_string(), "item-b".to_string()],
                    vec!["item-a".to_string(), "item-b".to_string()],
                    vec!["item-a".to_string(), "item-c".to_string()],
                ],
                min_support: 0.3,
                min_confidence: 0.5,
                algorithm: "fpgrowth".to_string(),
            },
        }
    }

    // spec: MEDULLA-DURABLE-KERNEL-R082.1
    #[tokio::test]
    async fn mine_associate_job_succeeds_on_the_colocated_executor() {
        let dir = tempfile::tempdir().unwrap();
        let mut server = medulla_server::seams_install::new_state_for_test(
            SECRET,
            ServerState::test_isolation(ISSUER),
        );
        server.persist_dir = Some(dir.path().to_string_lossy().into_owned());
        let backend =
            RedbBackend::open(dir.path().join("graphs").to_string_lossy().into_owned(), 64)
                .unwrap();
        server.persistence = Some(Arc::new(backend));
        let state = Arc::new(RwLock::new(server));

        let created = call(
            &state,
            1,
            Method::CreateGraph {
                graph_name: GRAPH.into(),
                graph_type: GraphType::Global,
            },
        )
        .await;
        assert!(created.error.is_none(), "{:?}", created.error);

        let submitted = json_of(
            call(
                &state,
                2,
                Method::AnalyticsJob {
                    op: JobOp::Submit(submit_spec()),
                },
            )
            .await,
        );
        let job_id = submitted
            .get("job_id")
            .and_then(serde_json::Value::as_str)
            .expect("submitted job id")
            .to_string();

        let mut succeeded = false;
        for id in 10..210 {
            let status = json_of(
                call(
                    &state,
                    id,
                    Method::AnalyticsJob {
                        op: JobOp::Status {
                            job_id: job_id.clone(),
                        },
                    },
                )
                .await,
            );
            let job_state = status.get("state").expect("job state");
            if job_state.get("Succeeded").is_some() {
                assert!(status.get("output").is_some_and(|value| !value.is_null()));
                succeeded = true;
                break;
            }
            assert!(
                job_state.get("Failed").is_none() && job_state.get("Cancelled").is_none(),
                "the colocated executor terminated the job unsuccessfully: {status}"
            );
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(succeeded, "the colocated executor did not finish the job");
    }

    /// A kernel that runs far longer than any test waits: every subset of 20 items is
    /// frequent, so the rule enumeration is exponential. Only a stop signal ends it.
    fn long_kernel() -> JobKind {
        let items: Vec<String> = (0..20).map(|i| format!("item-{i:02}")).collect();
        JobKind::MineAssociate {
            transactions: vec![items.clone(), items.clone(), items],
            min_support: 0.1,
            min_confidence: 0.0,
            algorithm: "fpgrowth".to_string(),
        }
    }

    fn unix_now_ms() -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64
    }

    async fn prepared_state() -> Arc<RwLock<ServerState>> {
        let dir = tempfile::tempdir().unwrap();
        let mut server = medulla_server::seams_install::new_state_for_test(
            SECRET,
            ServerState::test_isolation(ISSUER),
        );
        server.persist_dir = Some(dir.path().to_string_lossy().into_owned());
        let backend =
            RedbBackend::open(dir.path().join("graphs").to_string_lossy().into_owned(), 64)
                .unwrap();
        server.persistence = Some(Arc::new(backend));
        // The job store and the pool live for the process; keep the directory with them.
        std::mem::forget(dir);
        let state = Arc::new(RwLock::new(server));
        let created = call(
            &state,
            1,
            Method::CreateGraph {
                graph_name: GRAPH.into(),
                graph_type: GraphType::Global,
            },
        )
        .await;
        assert!(created.error.is_none(), "{:?}", created.error);
        state
    }

    async fn status_of(state: &Arc<RwLock<ServerState>>, job_id: &str) -> serde_json::Value {
        json_of(
            call(
                state,
                next_nonce() + 1_000,
                Method::AnalyticsJob {
                    op: JobOp::Status {
                        job_id: job_id.to_string(),
                    },
                },
            )
            .await,
        )
    }

    async fn submit_long(state: &Arc<RwLock<ServerState>>, spec: SubmitJobSpec) -> String {
        let submitted = json_of(
            call(
                state,
                next_nonce() + 1_000,
                Method::AnalyticsJob {
                    op: JobOp::Submit(spec),
                },
            )
            .await,
        );
        submitted
            .get("job_id")
            .and_then(serde_json::Value::as_str)
            .expect("submitted job id")
            .to_string()
    }

    /// Poll until `done` holds of the job state, within `limit`.
    async fn wait_for(
        state: &Arc<RwLock<ServerState>>,
        job_id: &str,
        limit: Duration,
        done: impl Fn(&serde_json::Value) -> bool,
    ) -> serde_json::Value {
        let began = std::time::Instant::now();
        loop {
            let status = status_of(state, job_id).await;
            if done(status.get("state").expect("job state")) {
                return status;
            }
            assert!(
                began.elapsed() < limit,
                "the job did not reach the expected state in time: {status}"
            );
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    async fn call_scoped(
        state: &Arc<RwLock<ServerState>>,
        method: Method,
        scopes: &[&str],
    ) -> Response {
        let id = next_nonce() + 5_000;
        let request = scoped_test_request_on(
            SECRET,
            id,
            GRAPH,
            method,
            ScopedTestCaller {
                principal: ISSUER,
                tenant: TENANT,
                scopes,
                nonce: &format!("remote-worker-nonce-{id}-{}", next_nonce()),
                idempotency_key: &format!("remote-worker-key-{id}-{}", next_nonce()),
            },
        );
        dispatch_test_on_heap(state, request).await
    }

    async fn job_op(state: &Arc<RwLock<ServerState>>, op: JobOp) -> serde_json::Value {
        json_of(call_scoped(state, Method::AnalyticsJob { op }, &["*"]).await)
    }

    fn state_name(job: &serde_json::Value) -> String {
        match job
            .get("state")
            .unwrap_or_else(|| panic!("job state in {job}"))
        {
            serde_json::Value::String(name) => name.clone(),
            other => other
                .as_object()
                .and_then(|object| object.keys().next().cloned())
                .expect("a tagged job state"),
        }
    }

    // spec: MEDULLA-DURABLE-KERNEL-R082.10
    #[tokio::test]
    async fn remote_worker_drives_the_full_sequence_and_scope_is_enforced() {
        let state = prepared_state().await;
        // A capability no colocated executor serves, so only the remote worker claims the jobs.
        let capability = format!("remote-worker-{}", next_nonce());
        let spec = || SubmitJobSpec {
            required_capabilities: vec![capability.clone()],
            ..submit_spec()
        };
        let claim_op = |capabilities: Vec<String>| JobOp::WorkerClaim {
            worker_instance: "remote-slot".to_string(),
            capabilities,
            lease_ms: 60_000,
        };

        // The claim bound: 64 capabilities of at most 128 characters, no control characters.
        let too_many: Vec<String> = (0..65).map(|index| format!("cap-{index}")).collect();
        let refused = call_scoped(
            &state,
            Method::AnalyticsJob {
                op: claim_op(too_many),
            },
            &["*"],
        )
        .await;
        assert_eq!(refused.error.as_deref(), Some("INVALID_ARGUMENT"));
        assert!(
            refused
                .error_detail
                .as_deref()
                .is_some_and(|detail| detail.contains("capabilities are invalid")),
            "{:?}",
            refused.error_detail
        );
        for invalid in [
            "x".repeat(129),
            "bad\ncapability".to_string(),
            String::new(),
        ] {
            let refused = call_scoped(
                &state,
                Method::AnalyticsJob {
                    op: claim_op(vec![invalid]),
                },
                &["*"],
            )
            .await;
            assert!(refused.error.is_some(), "an invalid capability is refused");
        }

        // The service principal needs `analytics:worker`: a caller without it is denied.
        let denied = call_scoped(
            &state,
            Method::AnalyticsJob {
                op: claim_op(vec![capability.clone()]),
            },
            &["kg:read", "kg:write"],
        )
        .await;
        assert!(
            denied
                .error
                .as_deref()
                .is_some_and(|error| error.contains("ACCESS_DENIED")),
            "{:?}",
            denied.error
        );

        // A cancelled run: claim, renew, checkpoint, cancel, then the worker confirms.
        let submitted = job_op(&state, JobOp::Submit(spec())).await;
        let job_id = submitted["job_id"].as_str().expect("job id").to_string();
        let claimed = job_op(&state, claim_op(vec![capability.clone()])).await;
        assert_eq!(claimed["job"]["job_id"], job_id);
        assert_eq!(state_name(&claimed["job"]), "Running");
        let epoch = claimed["lease"]["epoch"].as_u64().expect("lease epoch");
        let renewed = job_op(
            &state,
            JobOp::WorkerRenew {
                job_id: job_id.clone(),
                worker_instance: "remote-slot".to_string(),
                lease_epoch: epoch,
                lease_ms: 60_000,
            },
        )
        .await;
        // A renewal answers the typed lease, not the job: the same epoch with a later expiry,
        // and the job read back is still running.
        assert_eq!(renewed["epoch"].as_u64(), Some(epoch), "{renewed}");
        let renewed_job = job_op(
            &state,
            JobOp::Status {
                job_id: job_id.clone(),
            },
        )
        .await;
        assert_eq!(state_name(&renewed_job), "Running");
        let checkpointed = job_op(
            &state,
            JobOp::WorkerCheckpoint {
                job_id: job_id.clone(),
                worker_instance: "remote-slot".to_string(),
                lease_epoch: epoch,
                progress: 0.5,
                label: "half".to_string(),
                state_ref: None,
            },
        )
        .await;
        assert_eq!(state_name(&checkpointed), "Running");
        let requested = job_op(
            &state,
            JobOp::Cancel {
                job_id: job_id.clone(),
            },
        )
        .await;
        assert_eq!(state_name(&requested), "CancelRequested");
        let cancelled = job_op(
            &state,
            JobOp::WorkerCancel {
                job_id: job_id.clone(),
                worker_instance: "remote-slot".to_string(),
                lease_epoch: epoch,
            },
        )
        .await;
        assert_eq!(state_name(&cancelled), "Cancelled");

        // A failed run with one attempt ends Failed through the server-owned retry policy.
        let failing = job_op(&state, JobOp::Submit(spec())).await;
        let failing_id = failing["job_id"].as_str().expect("job id").to_string();
        let claim = job_op(&state, claim_op(vec![capability.clone()])).await;
        assert_eq!(claim["job"]["job_id"], failing_id);
        let failed = job_op(
            &state,
            JobOp::WorkerFail {
                job_id: failing_id.clone(),
                worker_instance: "remote-slot".to_string(),
                lease_epoch: claim["lease"]["epoch"].as_u64().expect("lease epoch"),
                reason_code: "kernel_failure".to_string(),
            },
        )
        .await;
        assert_eq!(state_name(&failed), "Failed");
    }

    // spec: MEDULLA-DURABLE-KERNEL-R082.7
    #[tokio::test]
    async fn cancel_deadline_and_cpu_budget_each_stop_the_kernel_with_their_reason() {
        let state = prepared_state().await;
        let limit = Duration::from_secs(60);

        // The status tick follows the claim's lease: a third of it, never above 5 s.
        assert_eq!(
            medulla_h_jobs_executor_quality::jobs::executor_claim::status_tick_ms(60_000),
            5_000
        );
        assert_eq!(
            medulla_h_jobs_executor_quality::jobs::executor_claim::status_tick_ms(9_000),
            3_000
        );
        assert_eq!(
            medulla_h_jobs_executor_quality::jobs::executor_claim::status_tick_ms(1),
            1
        );

        // A cancel request stops the running kernel and the job ends `Cancelled`.
        let job_id = submit_long(
            &state,
            SubmitJobSpec {
                kind: long_kernel(),
                ..submit_spec()
            },
        )
        .await;
        wait_for(&state, &job_id, limit, |job| job.get("Running").is_some()).await;
        let _cancel_reply = json_of(
            call(
                &state,
                next_nonce() + 1_000,
                Method::AnalyticsJob {
                    op: JobOp::Cancel {
                        job_id: job_id.clone(),
                    },
                },
            )
            .await,
        );
        let status = wait_for(&state, &job_id, limit, |job| job.get("Cancelled").is_some()).await;
        assert!(
            status["lease"].is_null(),
            "no lease outlives the stop: {status}"
        );

        // A passed deadline ends the job `Failed` with `deadline_exceeded`.
        let job_id = submit_long(
            &state,
            SubmitJobSpec {
                kind: long_kernel(),
                deadline_unix_ms: Some(unix_now_ms() + 1_000),
                ..submit_spec()
            },
        )
        .await;
        let status = wait_for(&state, &job_id, limit, |job| job.get("Failed").is_some()).await;
        assert_eq!(status["state"]["Failed"]["reason"], "deadline_exceeded");
        assert!(
            status["lease"].is_null(),
            "no lease outlives the stop: {status}"
        );

        // An exhausted CPU budget ends it `Failed` with `cpu_budget_exceeded`.
        let job_id = submit_long(
            &state,
            SubmitJobSpec {
                kind: long_kernel(),
                quota_cpu_ms: Some(200),
                ..submit_spec()
            },
        )
        .await;
        let status = wait_for(&state, &job_id, limit, |job| job.get("Failed").is_some()).await;
        assert_eq!(status["state"]["Failed"]["reason"], "cpu_budget_exceeded");
        assert!(
            status["lease"].is_null(),
            "no lease outlives the stop: {status}"
        );
    }

    // spec: MEDULLA-DURABLE-KERNEL-R082.8
    #[test]
    fn kernel_failed_twice_obeys_backoff_attempt_count_and_leaks_no_payload() {
        use medulla_h_jobs_executor_quality::jobs::executor_claim::{fail_attempt, FAILURE_CODES};
        use medulla_jobs::model::{AlgoVersion, InputSnapshotHandle, JobPolicy};
        use medulla_jobs::store::{SubmitSpec, TenantJobQuota};

        assert_eq!(
            FAILURE_CODES,
            [
                "invalid_payload",
                "kernel_failure",
                "deadline_exceeded",
                "cpu_budget_exceeded",
                "worker_execution_failed",
                "downtime_budget_exhausted",
                "downtime_body_missing",
                "publication_conflict",
                // MEDULLA-FEDERATED-QUERY-R770.1: a mining job over its room.
                "work_limit_exceeded",
                // MEDULLA-IDENTITY-R761.1: the typed codes of an authority verdict.
                "JOB_AUTHORITY_REVOKED",
                "JOB_AUTHORITY_NARROWED",
            ]
        );

        let dir = tempfile::tempdir().unwrap();
        let store = super::super::core::open_job_store(dir.path()).expect("job store opens");
        let secret_label = "secret-payload-label"; // sanitizer:ignore - synthetic test label
        let payload = rmp_serde::to_vec_named(&JobKind::MineAssociate {
            transactions: vec![vec![secret_label.to_string(), "other".to_string()]],
            min_support: 0.5,
            min_confidence: 0.5,
            algorithm: "fpgrowth".to_string(),
        })
        .unwrap();
        let job = store
            .submit(SubmitSpec {
                input_snapshot: InputSnapshotHandle::new("eg:graph:r082-8", 1).with_dataset(
                    "eg:job_input:cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc",
                    "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc",
                ),
                policy: JobPolicy {
                    tenant: "tenant-r082-8".into(),
                    actor: "actor".into(),
                    purpose: "retry".into(),
                    ..JobPolicy::default()
                },
                algo: AlgoVersion {
                    family: "mining.association".into(),
                    algorithm: "fpgrowth".into(),
                    params_digest: "params".into(),
                    code_version: "test".into(),
                    env_version: "test".into(),
                },
                input_payload: Some(payload),
                max_attempts: 3,
                backoff_ms: 1_000,
            })
            .unwrap();
        let claim_at = |at: i64| {
            store
                .claim_next("worker-ref", &[], at, 60_000, TenantJobQuota::default())
                .unwrap()
        };

        // Attempt 1 fails at t0: the job is claimable again only after `backoff_ms`.
        let t0 = 1_000_000_i64;
        let first = claim_at(t0).expect("attempt 1 is claimed");
        assert_eq!(first.job.job_id, job.job_id);
        assert!(fail_attempt(
            &store,
            &job.job_id,
            &first.lease.worker_ref,
            first.lease.epoch,
            "kernel_failure",
            t0
        )
        .is_ok());
        assert!(claim_at(t0 + 999).is_none(), "backoff holds the retry back");

        // Attempt 2 fails at t1.
        let t1 = t0 + 1_000;
        let second = claim_at(t1).expect("attempt 2 is claimed after the backoff");
        let failed_again = fail_attempt(
            &store,
            &job.job_id,
            &second.lease.worker_ref,
            second.lease.epoch,
            "kernel_failure",
            t1,
        )
        .unwrap();
        let medulla_jobs::model::JobState::Backoff { not_before_ms, .. } = failed_again.state
        else {
            panic!(
                "two failures of three attempts leave the job retryable in backoff, got {:?}",
                failed_again.state
            );
        };
        assert_eq!(not_before_ms, t1 + 1_000);
        assert!(claim_at(t1 + 999).is_none());

        // Attempt 3 is the last: its failure ends the job with the code only.
        let t2 = t1 + 1_000;
        let third = claim_at(t2).expect("attempt 3 is claimed after the backoff");
        let ended = fail_attempt(
            &store,
            &job.job_id,
            &third.lease.worker_ref,
            third.lease.epoch,
            "kernel_failure",
            t2,
        )
        .unwrap();
        let medulla_jobs::model::JobState::Failed { reason, .. } = &ended.state else {
            panic!("attempts stop at max_attempts: {:?}", ended.state)
        };
        assert_eq!(reason, "kernel_failure");
        assert!(FAILURE_CODES.contains(&reason.as_str()));
        assert!(!reason.contains(secret_label));
        assert!(
            claim_at(t2 + 10_000).is_none(),
            "a failed job is never claimed again"
        );

        // A code outside the closed set is refused before any write.
        assert!(fail_attempt(&store, &job.job_id, "worker-ref", 1, "lease_lost", t2).is_err());
        assert!(fail_attempt(&store, &job.job_id, "worker-ref", 1, secret_label, t2).is_err());
    }

    /// A job submitted straight to the store with one authority record (or none, for a
    /// housekeeping job): the served Submit path records exactly this shape (the submitter's
    /// opaque persistence id as the originator). The job carries `max_attempts` attempts, so
    /// any retryable failure would show.
    fn submitted_job(
        store: &medulla_jobs::store::JobStore,
        kind: JobKind,
        authority: Option<medulla_jobs::JobAuthority>,
        housekeeping: bool,
        graph_ref: &str,
        max_attempts: u32,
    ) -> medulla_jobs::AnalyticsJob {
        let payload = rmp_serde::to_vec_named(&kind).unwrap();
        let digest = "e".repeat(64);
        // Every job carries the scheduler's tenant and actor scalars (the tenant index, the
        // quota and fairness key on them). A housekeeping job carries no originator record:
        // its scalars name the tenant it runs in and the maintenance principal it runs as.
        let (tenant, actor) = authority.as_ref().map_or_else(
            || {
                (
                    TENANT.to_string(),
                    medulla_isolation::isolation::maintenance::MAINTENANCE_AGENT.to_string(),
                )
            },
            |authority| (authority.tenant.clone(), authority.originator.clone()),
        );
        store
            .submit(medulla_jobs::store::SubmitSpec {
                input_snapshot: medulla_jobs::model::InputSnapshotHandle::new(graph_ref, 1)
                    .with_dataset(format!("eg:job_input:{digest}"), digest.clone()),
                policy: medulla_jobs::model::JobPolicy {
                    tenant,
                    actor,
                    purpose: "runner-authority".to_string(),
                    authority,
                    housekeeping,
                    ..medulla_jobs::model::JobPolicy::default()
                },
                algo: medulla_jobs::model::AlgoVersion {
                    family: "mining.association".to_string(),
                    algorithm: "fpgrowth".to_string(),
                    params_digest: "params".to_string(),
                    code_version: "test".to_string(),
                    env_version: "test".to_string(),
                },
                input_payload: Some(payload),
                max_attempts,
                backoff_ms: 1_000,
            })
            .unwrap()
    }

    /// One dispatch job's kind: a single engine-internal method writing `node_id`.
    fn dispatch_kind(node_id: &str) -> JobKind {
        let properties = rmp_serde::to_vec_named(&serde_json::json!({
            "name": format!("dispatched:{node_id}")
        }))
        .unwrap();
        JobKind::Dispatch {
            graph: GRAPH.to_string(),
            method_msgpack: rmp_serde::to_vec_named(&Method::AddNode {
                node_id: node_id.to_string(),
                properties_msgpack: properties,
            })
            .unwrap(),
        }
    }

    /// The full colocated harness: a state with the graph resident and a persistence
    /// backend (the job's publication commits through it), and a fresh job store the test
    /// claims from by hand.
    async fn harness_state_with_graph() -> (
        tempfile::TempDir,
        Arc<RwLock<ServerState>>,
        std::sync::Arc<medulla_jobs::store::JobStore>,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let mut server = medulla_server::seams_install::new_state_for_test(
            SECRET,
            ServerState::test_isolation(ISSUER),
        );
        server.persist_dir = Some(dir.path().to_string_lossy().into_owned());
        let backend =
            RedbBackend::open(dir.path().join("graphs").to_string_lossy().into_owned(), 64)
                .unwrap();
        server.persistence = Some(Arc::new(backend));
        let state = Arc::new(RwLock::new(server));
        let created = call(
            &state,
            1,
            Method::CreateGraph {
                graph_name: GRAPH.into(),
                graph_type: GraphType::Global,
            },
        )
        .await;
        assert!(created.error.is_none(), "{:?}", created.error);
        let store = super::super::core::open_job_store(dir.path()).expect("job store opens");
        (dir, state, store)
    }

    // spec: MEDULLA-IDENTITY-R761.1.1
    #[cfg(feature = "security")]
    #[tokio::test]
    async fn an_unresolvable_originator_never_runs_and_fails_with_a_typed_code() {
        use medulla_h_jobs_executor_quality::jobs::executor_claim::execute_claim;
        use medulla_h_jobs_executor_quality::jobs::job_authority::{gate, JobAuthorityGate};
        use medulla_jobs::model::JobState;
        use medulla_jobs::store::TenantJobQuota;

        let (_dir, state, store) = harness_state_with_graph().await;

        // A principal persistence id names no identity whose grants can be read now: the
        // record does not resolve, so the job never runs under it, and never as System or
        // the maintenance principal instead.
        let originator = format!("principal:sha256:{}", "ab".repeat(32));
        let job = submitted_job(
            &store,
            JobKind::MineAssociate {
                transactions: vec![vec!["item-a".to_string(), "item-b".to_string()]],
                min_support: 0.5,
                min_confidence: 0.5,
                algorithm: "fpgrowth".to_string(),
            },
            Some(medulla_jobs::JobAuthority {
                originator,
                tenant: TENANT.to_string(),
                scopes: vec!["work:submit".to_string()],
                delegation: vec![],
                run: None,
            }),
            false,
            &medulla_h_jobs_executor_quality::jobs::helpers::native_opaque_ref("graph", GRAPH),
            3,
        );

        let claim = store
            .claim_next(
                "worker-ref",
                &[],
                medulla_h_jobs_executor_quality::jobs::helpers::unix_ms(),
                60_000,
                TenantJobQuota::default(),
            )
            .unwrap()
            .expect("the job is claimed");
        assert_eq!(claim.job.job_id, job.job_id);
        assert!(matches!(
            gate(&state, &claim.job).await,
            JobAuthorityGate::Fail("JOB_AUTHORITY_REVOKED")
        ));
        execute_claim(&state, &store, claim).await.unwrap();
        let ended = store.get(&job.job_id).unwrap();
        let JobState::Failed { reason, .. } = &ended.state else {
            panic!(
                "an unresolvable originator ends the job failed: {:?}",
                ended.state
            );
        };
        assert_eq!(reason, "JOB_AUTHORITY_REVOKED");
    }

    // spec: MEDULLA-IDENTITY-R761.1.4
    #[cfg(feature = "security")]
    #[tokio::test]
    async fn an_originator_whose_hold_cannot_be_evaluated_never_runs() {
        use medulla_h_jobs_executor_quality::jobs::job_authority::{gate, JobAuthorityGate};
        use medulla_identity_core_types::acl::{AgentIdentity, AgentRole};
        use medulla_jobs::store::TenantJobQuota;

        let (_dir, state, store) = harness_state_with_graph().await;
        // A registered agent resolves, but its roles are no store role: no plane confers it a
        // scope, so its record is not evidence of a hold and the job never runs.
        let agent = "agent:held-by-nothing";
        state.write().await.isolation.register_agent(AgentIdentity {
            agent_id: agent.to_string(),
            role: AgentRole::Agent,
            teams: Vec::new(),
            roles: vec!["not-a-store-role".to_string()],
        });
        submitted_job(
            &store,
            dispatch_kind("never-written"),
            Some(medulla_jobs::JobAuthority {
                originator: agent.to_string(),
                tenant: TENANT.to_string(),
                scopes: vec!["node:write".to_string()],
                delegation: vec![],
                run: None,
            }),
            false,
            &medulla_h_jobs_executor_quality::jobs::helpers::native_opaque_ref("graph", GRAPH),
            1,
        );
        let claim = store
            .claim_next(
                "worker-ref",
                &[],
                medulla_h_jobs_executor_quality::jobs::helpers::unix_ms(),
                60_000,
                TenantJobQuota::default(),
            )
            .unwrap()
            .expect("the job is claimed");
        assert!(matches!(
            gate(&state, &claim.job).await,
            JobAuthorityGate::Fail("JOB_AUTHORITY_REVOKED")
        ));
    }

    // spec: MEDULLA-IDENTITY-R761.1
    #[cfg(feature = "security")]
    #[tokio::test]
    async fn a_revoked_originator_fails_the_job_with_a_typed_code() {
        use medulla_h_jobs_executor_quality::jobs::executor_claim::execute_claim;
        use medulla_jobs::model::JobState;
        use medulla_jobs::store::TenantJobQuota;

        let dir = tempfile::tempdir().unwrap();
        let mut server = medulla_server::seams_install::new_state_for_test(
            SECRET,
            ServerState::test_isolation(ISSUER),
        );
        server.persist_dir = Some(dir.path().to_string_lossy().into_owned());
        let state = Arc::new(RwLock::new(server));
        let store = super::super::core::open_job_store(dir.path()).expect("job store opens");

        // A concrete engine identity the isolation plane never registered: the re-check
        // reads the agent registry and finds no standing identity behind the record. The
        // snapshot's graph ref is never resolved: the gate ends the job before any execution.
        let job = submitted_job(
            &store,
            JobKind::MineAssociate {
                transactions: vec![vec!["item-a".to_string(), "item-b".to_string()]],
                min_support: 0.5,
                min_confidence: 0.5,
                algorithm: "fpgrowth".to_string(),
            },
            Some(medulla_jobs::JobAuthority {
                originator: "service:ghost".to_string(),
                tenant: "tenant-r761-revoked".to_string(),
                scopes: vec!["work:submit".to_string()],
                delegation: vec![],
                run: None,
            }),
            false,
            "eg:graph:r761-1",
            3,
        );

        let claim = store
            .claim_next(
                "worker-ref",
                &[],
                medulla_h_jobs_executor_quality::jobs::helpers::unix_ms(),
                60_000,
                TenantJobQuota::default(),
            )
            .unwrap()
            .expect("the job is claimed");
        assert_eq!(claim.job.job_id, job.job_id);
        execute_claim(&state, &store, claim).await.unwrap();

        let ended = store.get(&job.job_id).unwrap();
        let JobState::Failed { reason, .. } = &ended.state else {
            panic!(
                "a revoked originator ends the job failed: {:?}",
                ended.state
            );
        };
        assert_eq!(reason, "JOB_AUTHORITY_REVOKED");
        // The verdict is terminal: the job never enters backoff, however many attempts it
        // had left (the record left three).
        assert!(
            store
                .claim_next(
                    "worker-ref",
                    &[],
                    medulla_h_jobs_executor_quality::jobs::helpers::unix_ms() + 10_000,
                    60_000,
                    TenantJobQuota::default(),
                )
                .unwrap()
                .is_none(),
            "a revoked job is never claimed again"
        );
    }

    /// MEDULLA-IDENTITY-R765.5: a job reads its tenant's graphs with its
    /// originator's rights and no grant of its own. The job's recorded
    /// authority mints the run context as the originator (the executor's own
    /// shape), and the chokepoint's tenant-role leg of MEDULLA-IDENTITY-R765.3
    /// admits the read because the originator holds the engine's tenant role
    /// of the graph's recorded owning tenant. No per-graph grant, service
    /// grant or provisioning step is minted for the run — and an originator
    /// without the tenant role is refused ACCESS_DENIED, exactly as it would
    /// be refused in person.
    // spec: MEDULLA-IDENTITY-R765.5
    #[cfg(feature = "security")]
    #[tokio::test]
    async fn a_members_job_reads_its_tenants_graphs_with_no_grant() {
        use medulla_identity_core_types::acl::{AgentIdentity, AgentRole};
        use medulla_server_api::api::reentry::dispatch_verified_request;
        use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;

        let (_dir, state, store) = harness_state_with_graph().await;

        // The tenant's graph: the harness caller holds the verified tenant, so
        // the create records that tenant as the owning tenant
        // (MEDULLA-IDENTITY-R765.1) and provisions no grant for anyone
        // (MEDULLA-IDENTITY-R765.4).
        let owner_scope = medulla_types::tenant_identity::tenant_scope_of(TENANT);
        let tenant_graph = "tenant__tenant-2dshared__default";
        let created = call(
            &state,
            2,
            Method::CreateGraph {
                graph_name: tenant_graph.to_string(),
                graph_type: GraphType::Tenant,
            },
        )
        .await;
        assert!(created.error.is_none(), "{:?}", created.error);

        // The member and the outsider: registered ordinary principals. The
        // member holds the engine's tenant role of the graph's recorded
        // owning tenant and nothing else; the outsider holds no role in it.
        // Neither is granted anything on any graph.
        let member = "agent:job-member";
        state
            .write()
            .await
            .isolation
            .try_register_agent(AgentIdentity {
                agent_id: member.to_string(),
                role: AgentRole::Agent,
                teams: Vec::new(),
                roles: vec![format!("tenant:{owner_scope}")],
            })
            .unwrap();
        let outsider = "agent:job-outsider";
        state
            .write()
            .await
            .isolation
            .try_register_agent(AgentIdentity {
                agent_id: outsider.to_string(),
                role: AgentRole::Agent,
                teams: Vec::new(),
                roles: Vec::new(),
            })
            .unwrap();

        // The jobs: recorded in the job store for each originator with the
        // one scope the read needs. Nothing mints a grant for the run.
        let graph_ref = medulla_h_jobs_executor_quality::jobs::helpers::native_opaque_ref(
            "graph",
            tenant_graph,
        );
        let recorded_job = |originator: &str| {
            submitted_job(
                &store,
                JobKind::Dispatch {
                    graph: tenant_graph.to_string(),
                    method_msgpack: rmp_serde::to_vec_named(&Method::GetNodes).unwrap(),
                },
                Some(medulla_jobs::JobAuthority {
                    originator: originator.to_string(),
                    tenant: TENANT.to_string(),
                    scopes: vec!["node:read".to_string()],
                    delegation: vec![],
                    run: None,
                }),
                false,
                &graph_ref,
                1,
            )
        };
        let member_job = recorded_job(member);
        let outsider_job = recorded_job(outsider);

        // The member's job: the runner mints the context from the recorded
        // authority and dispatches the read through the real entrypoint. The
        // read stands on the originator's tenant role alone.
        let context = VerifiedRequestContext::acting_for_job(
            member_job
                .policy
                .authority
                .as_ref()
                .expect("the member's job records its authority"),
            "engine:job-runner",
        );
        let response = dispatch_verified_request(
            &state,
            medulla_protocol_types::protocol::Request {
                id: 1,
                graph: tenant_graph.to_string(),
                auth_token: String::new(),
                agent_id: Some(context.agent_id().to_string()),
                method: Method::GetNodes,
                trace_id: None,
            },
            context,
        )
        .await;
        assert!(
            response.error.is_none(),
            "the member's job reads the tenant's graph with no grant of its own: {:?}",
            response.error
        );

        // The same job under an originator without the tenant role: refused
        // ACCESS_DENIED at the same chokepoint — the job never runs on a
        // service identity or a minted grant.
        let outsider_context = VerifiedRequestContext::acting_for_job(
            outsider_job
                .policy
                .authority
                .as_ref()
                .expect("the outsider's job records its authority"),
            "engine:job-runner",
        );
        let refused = dispatch_verified_request(
            &state,
            medulla_protocol_types::protocol::Request {
                id: 2,
                graph: tenant_graph.to_string(),
                auth_token: String::new(),
                agent_id: Some(outsider_context.agent_id().to_string()),
                method: Method::GetNodes,
                trace_id: None,
            },
            outsider_context,
        )
        .await;
        assert!(
            refused
                .error
                .as_deref()
                .is_some_and(|error| error.contains("ACCESS_DENIED")),
            "an originator without the tenant role is refused ACCESS_DENIED: {:?}",
            refused.error
        );
    }

    // spec: MEDULLA-PLACEMENT-R790.2
    #[tokio::test]
    async fn a_job_runs_as_its_originator_and_a_housekeeping_job_as_the_maintenance_principal() {
        use medulla_h_jobs_executor_quality::jobs::executor_claim::execute_claim;
        use medulla_jobs::model::JobState;
        use medulla_jobs::store::TenantJobQuota;

        let (_dir, state, store) = harness_state_with_graph().await;
        let graph_ref =
            medulla_h_jobs_executor_quality::jobs::helpers::native_opaque_ref("graph", GRAPH);

        // The originator: a registered identity holding the one scope the method needs. The
        // dispatch runs under the record and nothing else.
        let dispatched_node = "dispatched-under-originator";
        let originator_job = submitted_job(
            &store,
            dispatch_kind(dispatched_node),
            Some(medulla_jobs::JobAuthority {
                originator: ISSUER.to_string(),
                tenant: TENANT.to_string(),
                scopes: vec!["node:write".to_string()],
                delegation: vec![],
                run: None,
            }),
            false,
            &graph_ref,
            3,
        );
        let claim = store
            .claim_next(
                "worker-ref",
                &[],
                medulla_h_jobs_executor_quality::jobs::helpers::unix_ms(),
                60_000,
                TenantJobQuota::default(),
            )
            .unwrap()
            .expect("the originator job is claimed");
        assert_eq!(claim.job.job_id, originator_job.job_id);
        execute_claim(&state, &store, claim).await.unwrap();
        let ended = store.get(&originator_job.job_id).unwrap();
        assert!(
            matches!(ended.state, JobState::Succeeded { .. }),
            "the dispatch job succeeded under its recorded authority: {:?}",
            ended.state
        );
        // The dispatched method ran under the originator's authority: its write landed.
        let s = state.read().await;
        let entry = s.registry.get(GRAPH).expect("the graph is resident");
        assert!(
            entry.core.get_node_properties(dispatched_node).is_some(),
            "the dispatched method wrote the node under the originator's authority"
        );
        drop(s);

        // The housekeeping job: no originator record, the marker instead. It runs as the
        // engine maintenance principal (MEDULLA-IDENTITY-R760.3) carrying the maintenance
        // grant catalogue (MEDULLA-PLACEMENT-R790.3) — the coarse KG pair and nothing else.
        // The principal holds no RBAC grant on the user graph and the row rule refuses its
        // writes outside its own rows, so the dispatch still refuses fail-closed and the
        // attempt ends under the runner's execution code, never as an identity verdict.
        let housekeeping_node = "housekeeping-node";
        let housekeeping_job = submitted_job(
            &store,
            dispatch_kind(housekeeping_node),
            None,
            true,
            &graph_ref,
            1,
        );
        let claim = store
            .claim_next(
                "worker-ref",
                &[],
                medulla_h_jobs_executor_quality::jobs::helpers::unix_ms(),
                60_000,
                TenantJobQuota::default(),
            )
            .unwrap()
            .expect("the housekeeping job is claimed");
        assert_eq!(claim.job.job_id, housekeeping_job.job_id);
        execute_claim(&state, &store, claim).await.unwrap();
        let ended = store.get(&housekeeping_job.job_id).unwrap();
        let JobState::Failed { reason, .. } = &ended.state else {
            panic!(
                "the housekeeping job ends failed under the runner's execution code: {:?}",
                ended.state
            );
        };
        assert_eq!(reason, "worker_execution_failed");
        let s = state.read().await;
        let entry = s.registry.get(GRAPH).expect("the graph is resident");
        assert!(
            entry.core.get_node_properties(housekeeping_node).is_none(),
            "the maintenance principal's refused dispatch wrote nothing"
        );
    }

    fn published_job(store: &medulla_jobs::store::JobStore) -> medulla_jobs::AnalyticsJob {
        let authority = medulla_jobs::JobAuthority {
            originator: ISSUER.to_string(),
            tenant: TENANT.to_string(),
            scopes: vec!["node:write".to_string()],
            delegation: vec![],
            run: None,
        };
        submitted_job(
            store,
            dispatch_kind("published-node"),
            Some(authority),
            false,
            &medulla_h_jobs_executor_quality::jobs::helpers::native_opaque_ref("graph", GRAPH),
            3,
        )
    }

    fn publication_key(job: &medulla_jobs::AnalyticsJob) -> String {
        medulla_server_api::batch_compile::opaque_coordinator_key(
            "job-result",
            GRAPH,
            &format!("{}\0{}", job.result_ref(), job.job_id),
        )
    }

    /// Commit `methods` under `key` for `actor`, as the engine's own graph write.
    async fn commit_as(
        state: &Arc<RwLock<ServerState>>,
        actor: &str,
        key: &str,
        methods: Vec<Method>,
        result: &ResultPayload,
    ) {
        use medulla_server_mutation::mutation_batch as batch;
        let (persistence, core) = {
            let current = state.read().await;
            let entry = current.registry.get(GRAPH).expect("the graph is resident");
            (current.persistence.clone(), entry.core.clone())
        };
        batch::commit_internal_graph_methods(batch::InternalGraphCommitRequest::new(
            persistence.as_ref(),
            &core,
            batch::CommitOrigin {
                request_id: 0,
                principal: Some(actor),
            },
            batch::CommitScope {
                tenant: medulla_mutation_types::mutation_scope::RESERVED_SYSTEM_TENANT,
                graph: GRAPH,
            },
            key,
            methods,
            result,
        ))
        .await
        .expect("the batch commits");
    }

    /// Another operation than any publication.
    fn earlier_form() -> Method {
        Method::AddNode {
            node_id: "earlier-form".to_string(),
            properties_msgpack: rmp_serde::to_vec_named(&serde_json::json!({"type": "Claim"}))
                .unwrap(),
        }
    }

    /// Commit another operation with `result` under the publication key of `job`.
    async fn take_publication_key(
        state: &Arc<RwLock<ServerState>>,
        job: &medulla_jobs::AnalyticsJob,
        result: &ResultPayload,
    ) {
        let key = publication_key(job);
        commit_as(state, &job.policy.actor, &key, vec![earlier_form()], result).await;
    }

    /// What the graph holds of the earlier publication of a job.
    #[derive(Clone, Copy, PartialEq)]
    enum Earlier {
        Whole,
        SameForm,
        AnotherActor,
        AnotherJob,
        AnotherTenant,
        AnotherOwner,
        RowDeleted,
    }

    /// Stage a job whose earlier publication, in another form, left `earlier` in the graph, and
    /// publish it as the colocated worker or as a remote one. Answers the job afterwards.
    async fn publish_again(earlier: Earlier, remote: bool) -> medulla_jobs::AnalyticsJob {
        use medulla_h_jobs_executor_quality::jobs::{helpers, publication};
        use medulla_jobs::model::JobState;
        let (_dir, state, store) = harness_state_with_graph().await;
        let first = published_job(&store);
        let done = work_once(&state, &store).await;
        assert!(matches!(done.state, JobState::Succeeded { .. }));
        let persistence = state.read().await.persistence.clone().unwrap();
        let receipt = persistence
            .read_mutation_batch(
                &medulla_kernel::persist::sanitize(GRAPH),
                &publication_key(&first),
            )
            .await
            .unwrap()
            .expect("the first publication has a receipt");
        let result: ResultPayload =
            rmp_serde::from_slice(&receipt.result_msgpack.unwrap()).unwrap();

        // The second job stages the same output, so it publishes the same result.
        published_job(&store);
        let now = helpers::unix_ms();
        let quota = medulla_jobs::store::TenantJobQuota::default();
        let claim = store
            .claim_next("worker-ref", &[], now, 60_000, quota)
            .unwrap()
            .expect("the second job is claimed");
        let (job_id, lease) = (claim.job.job_id.clone(), claim.lease.clone());
        let mut output = done.output.expect("the first job keeps its output");
        if earlier == Earlier::AnotherOwner {
            output = output.with_owner_agent(Some("agent:owner".to_string()));
        }
        let staged = store
            .stage_result_fenced(&job_id, &lease.worker_ref, lease.epoch, output, now)
            .unwrap();

        let (confidence, calibration) = helpers::result_quality(&staged);
        let mut written = staged.clone();
        if earlier == Earlier::AnotherJob {
            written.job_id = first.job_id.clone();
        }
        if earlier == Earlier::AnotherTenant {
            // The evidence keeps the id of this job and names the other tenant.
            written.policy.tenant = "another-tenant".to_string();
        }
        let mut methods = medulla_jobs::plan_result_claim(&written, confidence, calibration)
            .unwrap()
            .methods;
        if earlier != Earlier::SameForm {
            methods.push(earlier_form());
        }
        let actor = match earlier {
            Earlier::AnotherActor => "agent:another",
            _ => &staged.policy.actor,
        };
        commit_as(&state, actor, &publication_key(&staged), methods, &result).await;
        if earlier == Earlier::RowDeleted {
            let node_id = medulla_jobs::claim::dataset_node_id(&staged.result_ref());
            let removal = vec![Method::RemoveNode { node_id }];
            commit_as(
                &state,
                actor,
                "removal",
                removal,
                &ResultPayload::Bool(true),
            )
            .await;
        }

        let (worker, epoch) = (lease.worker_ref.as_str(), lease.epoch);
        if remote {
            super::super::worker_publish::finalize_local_publish(
                &state, &store, staged, worker, epoch, &job_id, 1,
            )
            .await;
        } else if let Err(error) =
            publication::publish_staged_result(&state, &store, staged, worker, epoch).await
        {
            super::super::executor_loop::settle_failed_claim(&store, &job_id, &lease, &error);
        }
        store.get(&job_id).unwrap()
    }

    /// Both publication paths end the job as `publication_conflict` for `earlier`.
    async fn assert_conflict(earlier: Earlier) {
        for remote in [false, true] {
            let ended = publish_again(earlier, remote).await;
            let medulla_jobs::model::JobState::Failed { reason, .. } = &ended.state else {
                panic!("remote {remote}: {:?}", ended.state);
            };
            assert_eq!(reason, "publication_conflict", "remote {remote}");
        }
    }

    /// Claim the next job and run it to the end of its attempt, as the worker loop does.
    async fn work_once(
        state: &Arc<RwLock<ServerState>>,
        store: &Arc<medulla_jobs::store::JobStore>,
    ) -> medulla_jobs::AnalyticsJob {
        use medulla_h_jobs_executor_quality::jobs::executor_claim::execute_claim;
        let now = medulla_h_jobs_executor_quality::jobs::helpers::unix_ms();
        let quota = medulla_jobs::store::TenantJobQuota::default();
        let claim = store
            .claim_next("worker-ref", &[], now, 60_000, quota)
            .unwrap()
            .expect("a job is claimed");
        let (job_id, lease) = (claim.job.job_id.clone(), claim.lease.clone());
        if let Err(error) = execute_claim(state, store, claim).await {
            super::super::executor_loop::settle_failed_claim(store, &job_id, &lease, &error);
        }
        store.get(&job_id).unwrap()
    }

    // spec: MEDULLA-DURABLE-KERNEL-R082.8
    /// A job whose publication key holds another result ends failed with its reason and is not
    /// claimed again.
    #[tokio::test]
    async fn a_publication_whose_key_is_taken_fails_the_job_once() {
        use medulla_jobs::model::JobState;
        let (_dir, state, store) = harness_state_with_graph().await;
        let job = published_job(&store);
        take_publication_key(&state, &job, &ResultPayload::Bool(true)).await;
        let ended = work_once(&state, &store).await;
        assert_eq!(ended.job_id, job.job_id);
        let JobState::Failed { reason, .. } = &ended.state else {
            panic!("{:?}", ended.state);
        };
        assert_eq!(reason, "publication_conflict");
        let later = medulla_h_jobs_executor_quality::jobs::helpers::unix_ms() + 3_600_000;
        let quota = medulla_jobs::store::TenantJobQuota::default();
        let again = store.claim_next("worker-ref", &[], later, 60_000, quota);
        assert!(again.unwrap().is_none());
    }

    // spec: MEDULLA-DURABLE-KERNEL-R082.8
    /// A job whose own result is already in the graph succeeds, whatever form the earlier
    /// publication had.
    #[tokio::test]
    async fn a_publication_that_already_holds_the_result_completes_the_job() {
        for (earlier, remote) in [
            (Earlier::Whole, false),
            (Earlier::Whole, true),
            (Earlier::SameForm, false),
            (Earlier::SameForm, true),
        ] {
            let ended = publish_again(earlier, remote).await;
            assert!(
                matches!(ended.state, medulla_jobs::model::JobState::Succeeded { .. }),
                "remote {remote}: {:?}",
                ended.state
            );
        }
    }

    // spec: MEDULLA-DURABLE-KERNEL-R082.8
    /// The same result under the key of the job does not complete it when another actor
    /// committed it or its rows name another job or owner.
    #[tokio::test]
    async fn a_receipt_of_another_actor_or_job_does_not_complete_the_job() {
        assert_conflict(Earlier::AnotherActor).await;
        assert_conflict(Earlier::AnotherJob).await;
        assert_conflict(Earlier::AnotherOwner).await;
    }

    // spec: MEDULLA-DURABLE-KERNEL-R082.8
    /// The result of the same job under another tenant does not complete it.
    #[tokio::test]
    async fn a_receipt_of_another_tenant_does_not_complete_the_job() {
        assert_conflict(Earlier::AnotherTenant).await;
    }

    // spec: MEDULLA-DURABLE-KERNEL-R082.8
    /// A receipt whose rows were deleted since does not complete the job.
    #[tokio::test]
    async fn a_receipt_whose_rows_are_gone_does_not_complete_the_job() {
        assert_conflict(Earlier::RowDeleted).await;
    }

    // spec: MEDULLA-PLACEMENT-R790.3
    #[test]
    fn every_background_actor_runs_as_a_job_with_its_originator() {
        use medulla_jobs::actor_authority::{
            actor_authority, BUNDLE_IMPORT_RECOVERY_SCOPES, PAPER_INTAKE_SCOPES,
            PLANNER_PROMOTION_SCOPES, SCHEDULE_TICK_SCOPES,
        };
        use medulla_jobs::model::InputSnapshotHandle;
        use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;
        use medulla_server_api_knob_config::carrier::CarrierAuthority;

        // ---- The Schedule-tick row ----
        //
        // The tick submits the fired window under the scheduler service's own context with
        // the owner named on the spec (`schedule_tick.rs`); the served Submit path
        // substitutes the schedule owner's captured record for the scheduler's: the
        // originator is the owner and the scope set is exactly the tick's row, with no
        // delegation. The substitution is the scheduler's alone — every other submitter's
        // record still captures the submitter's own held set.
        // The tick names the owner by the schedule's resolvable originator (its agent id,
        // MEDULLA-IDENTITY-R761.1.3); the owner scope is that principal's persistence id.
        let owner = "agent:schedule-owner".to_string();
        let owner_scope =
            medulla_server_api_knob_config::mutation_batch::identity_metadata::principal_persistence_id(&owner);
        let scheduler_context = VerifiedRequestContext::verified_for_test(
            super::super::submit::SCHEDULER_SERVICE_ACTOR,
        );
        let scheduler = CarrierAuthority::from_verified(&scheduler_context)
            .expect("the scheduler service holds a verified carrier");
        assert_eq!(
            scheduler.agent_id(),
            super::super::submit::SCHEDULER_SERVICE_ACTOR
        );
        let build_for = |spec: SubmitJobSpec| super::super::submit::SubmitBuild {
            spec,
            input_snapshot: InputSnapshotHandle::new(GRAPH, 1),
            algorithm_family: "mining.association".to_string(),
            algorithm: "fpgrowth".to_string(),
            params_digest: "params".to_string(),
            input_payload: Vec::new(),
            policy_fingerprint: "policy-fingerprint".to_string(),
        };
        let tick_spec = SubmitJobSpec {
            graph: GRAPH.to_string(),
            tenant: "tenant-tick".to_string(),
            actor: owner.clone(),
            purpose: "schedule:paper_intake".to_string(),
            priority: 0,
            deadline_unix_ms: None,
            quota_cpu_ms: None,
            memory_bytes: None,
            io_bytes: None,
            output_bytes: None,
            worker_pool: String::new(),
            worker_region: String::new(),
            required_capabilities: Vec::new(),
            max_attempts: 1,
            backoff_ms: 0,
            kind: JobKind::MineAssociate {
                transactions: Vec::new(),
                min_support: 0.01,
                min_confidence: 0.5,
                algorithm: "fpgrowth".to_string(),
            },
        };
        let submitted = super::super::submit::build_submit_spec(&scheduler, build_for(tick_spec));
        let record = submitted
            .policy
            .authority
            .expect("the tick's job records the schedule owner's authority");
        assert_eq!(
            record.originator, owner,
            "the record names the schedule owner"
        );
        assert_eq!(
            record.tenant,
            medulla_types::tenant_identity::tenant_scope_of("tenant-tick")
        );
        let mut tick_scopes: Vec<String> = SCHEDULE_TICK_SCOPES
            .iter()
            .map(|scope| (*scope).to_string())
            .collect();
        tick_scopes.sort();
        assert_eq!(
            record.scopes, tick_scopes,
            "the record holds the tick's row set"
        );
        assert!(record.delegation.is_empty(), "the owner is not delegated");
        assert_eq!(
            submitted.policy.actor, owner_scope,
            "the owner's scope owns the fired job"
        );

        // The substitution does not leak: a plain submitter naming someone else in the
        // spec still records its own held set.
        let plain_context = VerifiedRequestContext::verified_for_test("agent:plain");
        let plain = CarrierAuthority::from_verified(&plain_context)
            .expect("the plain submitter holds a carrier");
        let plain_spec = SubmitJobSpec {
            graph: GRAPH.to_string(),
            tenant: "tenant-tick".to_string(),
            actor: "agent:other".to_string(),
            purpose: "manual".to_string(),
            priority: 0,
            deadline_unix_ms: None,
            quota_cpu_ms: None,
            memory_bytes: None,
            io_bytes: None,
            output_bytes: None,
            worker_pool: String::new(),
            worker_region: String::new(),
            required_capabilities: Vec::new(),
            max_attempts: 1,
            backoff_ms: 0,
            kind: JobKind::MineAssociate {
                transactions: Vec::new(),
                min_support: 0.01,
                min_confidence: 0.5,
                algorithm: "fpgrowth".to_string(),
            },
        };
        let plain_submitted =
            super::super::submit::build_submit_spec(&plain, build_for(plain_spec));
        let plain_record = plain_submitted
            .policy
            .authority
            .expect("the plain submitter's job records its own authority");
        assert_eq!(
            plain_record.originator,
            plain.agent_id(),
            "a plain submitter records its own verified agent, never the spec's actor"
        );
        let mut held = plain.scopes().to_vec();
        held.sort();
        assert_eq!(
            plain_record.scopes, held,
            "the plain record holds the full held set"
        );

        // ---- The Paper-intake row ----
        //
        // The registration (medulla-server) acts under the registered identity the
        // recorded owner persists to: the originator is that identity and the scope set is
        // exactly the two scopes its two calls need. The record captures and the runner's
        // mint gives the identity its own context — principal and agent id the originator,
        // the runner kept as the acting host.
        let intake = actor_authority(
            medulla_server::paper_intake_schedule::PAPER_INTAKE_ACTOR,
            "tenant-intake",
            PAPER_INTAKE_SCOPES,
        )
        .expect("the paper intake row captures");
        assert_eq!(intake.scopes.len(), 2, "the row holds its two scopes");
        let intake_context = VerifiedRequestContext::acting_for_job(
            &intake,
            medulla_server::paper_intake_schedule::PAPER_INTAKE_ACTOR,
        );
        assert_eq!(
            intake_context.principal(),
            medulla_server::paper_intake_schedule::PAPER_INTAKE_ACTOR
        );
        assert_eq!(intake_context.agent_id(), intake_context.principal());
        assert_eq!(intake_context.tenant(), "tenant-intake");
        assert_eq!(intake_context.claims().scopes, intake.scopes);
        assert_eq!(
            intake_context.claims().delegation,
            vec![
                medulla_server::paper_intake_schedule::PAPER_INTAKE_ACTOR.to_string(),
                medulla_server::paper_intake_schedule::PAPER_INTAKE_ACTOR.to_string()
            ]
        );
        assert_eq!(
            intake_context
                .acting_host()
                .map(|host| host.principal.as_str()),
            Some(medulla_server::paper_intake_schedule::PAPER_INTAKE_ACTOR)
        );

        // ---- The Planner-promotion row ----
        //
        // The promotion runs as the principal that enabled the planner policy evolution —
        // the downtime job's own originator — under the record captured for it: the served
        // calls carry the originator as principal and agent id, the policy-evolution scopes
        // of the shared registry (the one source the actor's own constant reads), and the
        // planner actor as the acting host. No fixed service actor is minted.
        let evolution_originator = "agent:evolution-enabler";
        let planner_authority = actor_authority(
            evolution_originator,
            "tenant-planner",
            PLANNER_PROMOTION_SCOPES,
        )
        .expect("the planner row captures");
        let mut registry_scopes: Vec<String> = PLANNER_PROMOTION_SCOPES
            .iter()
            .map(|scope| (*scope).to_string())
            .collect();
        registry_scopes.sort();
        assert_eq!(
            planner_authority.scopes, registry_scopes,
            "the record holds the sorted row set"
        );
        let mut actor_scopes: Vec<String> = medulla_server::planner_promotion::PLANNER_SCOPES
            .iter()
            .map(|scope| (*scope).to_string())
            .collect();
        actor_scopes.sort();
        assert_eq!(
            planner_authority.scopes, actor_scopes,
            "the actor's own constant reads the one registry source"
        );
        let planner_context = VerifiedRequestContext::acting_for_job(
            &planner_authority,
            medulla_server::planner_promotion::PLANNER_ACTOR,
        );
        assert_eq!(
            planner_context.principal(),
            evolution_originator,
            "the served calls run as the originator, never as the planner actor"
        );
        assert_eq!(planner_context.agent_id(), evolution_originator);
        assert_eq!(planner_context.tenant(), "tenant-planner");
        assert_eq!(planner_context.claims().scopes, planner_authority.scopes);
        assert_eq!(
            planner_context.claims().delegation,
            vec![
                medulla_server::planner_promotion::PLANNER_ACTOR.to_string(),
                evolution_originator.to_string()
            ]
        );
        assert_eq!(
            planner_context
                .acting_host()
                .map(|host| host.principal.as_str()),
            Some(medulla_server::planner_promotion::PLANNER_ACTOR)
        );

        // ---- The Bundle-import-recovery row ----
        //
        // The recovery acts as the importer whose import never finished: the principal the
        // production writer records on the BundleImport record is the originator, and a
        // record written before the field landed names no originator — the pass leaves it
        // alone. The captured record holds the row's scope set and the mint gives the
        // importer its own context with the recovery runner as acting host.
        let importer = "agent:importer";
        let import = medulla_types::knowledge_bundle::ImportRecord::begin(
            "tenant-bundle",
            importer,
            "cas:sha256:aa",
            "copy-",
            "k",
            vec!["copy-g".to_string()],
            1_000,
        );
        let node = import.node_operation("agent:importer");
        let stored =
            medulla_types::knowledge_bundle::ImportRecord::from_properties(&node["properties"])
                .expect("the stored record holds the principal");
        assert_eq!(
            stored.principal, importer,
            "the record carries the originator"
        );
        let mut legacy = serde_json::to_value(&import).unwrap();
        legacy
            .as_object_mut()
            .expect("the record is an object")
            .remove("principal");
        let legacy: medulla_types::knowledge_bundle::ImportRecord =
            serde_json::from_value(legacy).unwrap();
        assert!(
            legacy.principal.is_empty(),
            "a record written before the field landed names no originator"
        );
        let recovery_authority = actor_authority(
            &stored.principal,
            &stored.tenant_id,
            BUNDLE_IMPORT_RECOVERY_SCOPES,
        )
        .expect("the bundle row captures");
        let recovery_context =
            VerifiedRequestContext::acting_for_job(&recovery_authority, "engine:bundle-recovery");
        assert_eq!(recovery_context.principal(), importer);
        assert_eq!(recovery_context.agent_id(), importer);
        assert_eq!(recovery_context.tenant(), "tenant-bundle");
        assert_eq!(recovery_context.claims().scopes, recovery_authority.scopes);
        assert!(recovery_authority.scopes.contains(&"kg:write".to_string()));
        assert_eq!(
            recovery_context.claims().delegation,
            vec!["engine:bundle-recovery".to_string(), importer.to_string()]
        );
        assert_eq!(
            recovery_context
                .acting_host()
                .map(|host| host.principal.as_str()),
            Some("engine:bundle-recovery")
        );
    }
}

/// The staged association result of the job plane (MEDULLA-DURABLE-KERNEL-R082.5).
#[cfg(test)]
mod association_result_tests {
    use super::*;
    use medulla_h_jobs_executor_quality::jobs::results_association::typed_association_result;
    use sha2::{Digest, Sha256};

    // spec: MEDULLA-DURABLE-KERNEL-R082.5
    #[test]
    fn association_result_has_the_eleven_column_shape_and_recomputed_digest() {
        let dataset_ref = native_opaque_ref("dataset", "association-result-input");
        let input_digest = hex::encode(Sha256::digest(b"association-input"));
        let job = medulla_jobs::AnalyticsJob {
            job_id: "association-result-job".to_string(),
            input_snapshot: medulla_jobs::model::InputSnapshotHandle::new(
                native_opaque_ref("graph", "association-result"),
                7,
            )
            .with_dataset(dataset_ref.clone(), input_digest.clone()),
            policy: medulla_jobs::model::JobPolicy {
                policy_fingerprint: "policy-fingerprint-1".to_string(),
                ..medulla_jobs::model::JobPolicy::default()
            },
            algo: medulla_jobs::model::AlgoVersion {
                family: "mining.association".to_string(),
                algorithm: "fpgrowth".to_string(),
                params_digest: "params-digest-1".to_string(),
                code_version: "code-version-1".to_string(),
                env_version: "env-version-1".to_string(),
            },
            input_payload: None,
            retry: medulla_jobs::model::RetryPolicy::default(),
            state: medulla_jobs::model::JobState::Submitted { checkpoint: None },
            lease_epoch: 0,
            last_worker_ref: String::new(),
            routing: Vec::new(),
            output: None,
            created_at_ms: 0,
            updated_at_ms: 0,
        };
        let rules = vec![
            medulla_mining::mining::association::LabeledRule {
                antecedent: vec!["a".to_string()],
                consequent: vec!["b".to_string()],
                support: 0.5,
                confidence: 0.8,
                lift: 1.6,
            },
            medulla_mining::mining::association::LabeledRule {
                antecedent: vec!["b".to_string(), "c".to_string()],
                consequent: vec!["d".to_string()],
                support: 0.25,
                confidence: 0.5,
                lift: 2.0,
            },
        ];

        let result = typed_association_result(&job, &rules).expect("the staged result builds");

        // The eleven columns, in order.
        let columns: Vec<&str> = result
            .schema
            .iter()
            .map(|column| column.name.as_str())
            .collect();
        assert_eq!(
            columns,
            [
                "id",
                "kind",
                "confidence",
                "evidence_refs",
                "source_refs",
                "proof_ids",
                "contradiction_ids",
                "antecedent",
                "consequent",
                "support",
                "lift",
            ]
        );
        assert_eq!(result.rows.len(), 2);

        // Evidence and source refs are the input dataset ref.
        assert_eq!(result.evidence_refs, vec![dataset_ref.clone()]);
        for row in &result.rows {
            assert_eq!(row["evidence_refs"], serde_json::json!([dataset_ref]));
            assert_eq!(row["source_refs"], serde_json::json!([dataset_ref]));
            assert_eq!(row["kind"], serde_json::json!("association_rule"));
            assert_eq!(row["proof_ids"], serde_json::json!([]));
            assert_eq!(row["contradiction_ids"], serde_json::json!([]));
        }

        // The result ref is `eg:knowledge_batch:` plus the SHA-256 over the schema and the rows,
        // recomputed here independently of the producer.
        let mut hasher = Sha256::new();
        hasher.update(b"eg-jobs.knowledge-batch.v1\0");
        hasher.update(rmp_serde::to_vec_named(&result.schema).unwrap());
        hasher.update([0]);
        hasher.update(rmp_serde::to_vec_named(&result.rows).unwrap());
        let digest = hex::encode(hasher.finalize());
        assert_eq!(digest.len(), 64);
        assert!(digest
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f')));
        assert_eq!(result.content_digest, digest);
        assert_eq!(result.dataset_ref, format!("eg:knowledge_batch:{digest}"));
        result.validate().expect("the content identity holds");

        // Uncertainty is the mean of one minus confidence; calibration is the min and max
        // of support times confidence.
        let uncertainty = result.uncertainty.expect("uncertainty is set");
        assert!((uncertainty - 0.35).abs() < 1e-12, "{uncertainty}");
        let (low, high) = result.calibration.expect("calibration is set");
        assert!((low - 0.125).abs() < 1e-12, "{low}");
        assert!((high - 0.4).abs() < 1e-12, "{high}");

        // The reproducibility block.
        let reproducibility = &result.reproducibility;
        assert_eq!(reproducibility.input_dataset_ref, dataset_ref);
        assert_eq!(reproducibility.input_content_digest, input_digest);
        assert_eq!(reproducibility.input_snapshot_version, 7);
        assert_eq!(reproducibility.algorithm_ref, "mining.association:fpgrowth");
        assert_eq!(reproducibility.params_digest, "params-digest-1");
        assert_eq!(reproducibility.implementation_version, "code-version-1");
        assert_eq!(reproducibility.environment_version, "env-version-1");
        assert_eq!(reproducibility.policy_fingerprint, "policy-fingerprint-1");
    }
}
