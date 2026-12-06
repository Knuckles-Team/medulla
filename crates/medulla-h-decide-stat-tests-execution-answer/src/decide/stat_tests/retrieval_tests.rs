//! Retrieval outcomes on the decision log (EH-394, EH-395, EH-398), served:
//! outcomes join only their committer's executed retrieval-plan records,
//! nothing is learned before an independent verdict, and what was learned is
//! read only through the decision views' reserved SQL relations.

#[cfg(test)]
use super::consumer_tests::declared;
use super::consumer_tests::declared_abstention;
#[cfg(test)]
use super::consumer_tests::declared_request;
#[cfg(test)]
use super::consumer_tests::score_schema;
use super::log_tests::log_op;
use super::*;
#[cfg(test)]
use medulla_decision_statistical_types::decision::record::premise::PremiseClass;
#[cfg(test)]
use medulla_decision_statistical_types::decision::record::premise::PremiseProvenance;
use medulla_decision_types_decision_fixtures::{
    decision::statistical::retrieval::LearningRecorded,
    decision::statistical::retrieval::LearningWrite, decision::statistical::retrieval::PathEdge,
    decision::statistical::retrieval::PathRank, decision::statistical::retrieval::RetrievalOutcome,
    decision::statistical::retrieval::RetrievalPathTemplate,
    decision::statistical::retrieval::ReturnedEvidence,
};
#[cfg(test)]
use serde_json::json;
use serde_json::Value;

pub async fn learn(
    h: &Harness,
    who: &str,
    write: LearningWrite,
) -> Result<LearningRecorded, String> {
    let op = DecisionLogOp::Learn {
        tenant_id: TENANT.to_string(),
        write,
    };
    decode(log_op(h, who, op).await)
}

pub fn attest(outcome: RetrievalOutcome) -> LearningWrite {
    LearningWrite::RecordOutcome {
        outcome: Box::new(outcome),
    }
}

/// One SQL statement over `who`'s authorized projection (the decision views
/// included), as every served SQL surface reads it.
pub async fn sql(h: &Harness, who: &str, query: &str) -> Vec<Vec<Value>> {
    use medulla_server_api_knob_config::carrier::CarrierAuthority;
    use medulla_server_auth::sql_catalog_acl::authorized_read_store_for_query;
    let verified = VerifiedRequestContext::verified_for_test_in_tenant(who, TENANT);
    let authority = CarrierAuthority::from_verified(&verified).unwrap();
    let persist_dir = std::path::PathBuf::from(h.state.read().await.persist_dir.clone().unwrap());
    let views = medulla_h_decide_learning::decide::stat_view::DecisionViews::of(
        h.store.clone(),
        &authority,
    );
    let graph = medulla_graph_core::graph::GraphCore::new().analysis_snapshot();
    let request_graph = medulla_server_auth::sql_catalog_acl::RequestGraph {
        name: "retrieval-sql-graph".to_string(),
        core: std::sync::Arc::new(medulla_graph_core::graph::GraphCore::new()),
    };
    // The SQL leg drives its own runtime (as on the blocking pool in
    // production), so it runs on a plain thread outside the test's runtime.
    std::thread::scope(|scope| {
        scope
            .spawn(|| {
                let projection = authorized_read_store_for_query(
                    &authority,
                    &persist_dir,
                    query,
                    Some(&views),
                    &request_graph,
                    None,
                )
                .unwrap();
                medulla_sql::sql::exec_sql_typed_with_tables(&graph, projection.store(), query)
                    .unwrap()
                    .rows
            })
            .join()
            .unwrap()
    })
}

/// A committed retrieval-plan record that EXECUTED `plan-hyde`, cloned under
/// `record_id`: the logged declared abstention with its outcome set to an
/// exploration (the log join reads the stored entry; it does not replay).
pub async fn executed_template(h: &Harness) -> DecisionLogEntry {
    let record = declared_abstention(h).await;
    let commit = DecisionLogOp::Commit {
        record: Box::new(record),
        evaluator: None,
        approval: None,
    };
    let logged: DecisionLogCommitted = decode(log_op(h, "decider", commit).await).unwrap();
    let key = medulla_persistence_records::decision_jobs::record_key(&logged.record_id);
    let bytes = h.store.decision_artifact(TENANT, &key).unwrap().unwrap();
    medulla_persistence_records::decision_jobs::decode_artifact(&bytes, "entry").unwrap()
}

/// The persistence id of test principal `who`.
pub fn principal_of(who: &str) -> String {
    VerifiedRequestContext::verified_for_test_in_tenant(who, TENANT).principal_persistence_id()
}

/// The template record, EXECUTED, under `record_id`, keeping its
/// committer-only visibility, with a live grant naming `evaluator` (EH-395).
pub fn clone_executed(h: &Harness, template: &DecisionLogEntry, record_id: &str) {
    clone_record(h, template, record_id);
    let now = medulla_kernel::kernel::dispatch_support::authoritative_now_ms();
    grant(h, record_id, "evaluator", (now, now + 3_600_000));
}

/// Write the committer's named-evaluator grant for `record_id`, issued and
/// expiring at `span` (as `DecisionLog.commit` writes it).
pub fn grant(h: &Harness, record_id: &str, evaluator: &str, span: (u64, u64)) {
    let ctx = medulla_h_decide_base::decide::stat_executor::ExecutionContext {
        store: &h.store,
        tenant_id: TENANT,
        now_ms: span.0,
        server_secret: b"",
        matched: &[],
        designation: None,
        reader: None,
        assistant_profile: None,
        observation_windows: None,
        type_digest: None,
        recommend_catalog: None,
        defect_triage: None,
    };
    let named =
        medulla_decision_types_decision_fixtures::decision::statistical::log::NamedEvaluator {
            principal: Some(principal_of(evaluator)),
            role: None,
            expires_at_ms: span.1,
        };
    let committer = principal_of("decider");
    let rows = medulla_h_decide_base::decide::stat_evaluator::grant_rows(
        &ctx,
        record_id,
        &committer,
        Some(&named),
    )
    .unwrap();
    h.store.put_decision_artifacts(TENANT, &rows).unwrap();
}

/// The template record, EXECUTED, under `record_id`, with no grant.
pub fn clone_record(h: &Harness, template: &DecisionLogEntry, record_id: &str) {
    let mut entry = template.clone();
    entry.record.record_id = record_id.to_string();
    entry.record.outcome = StatisticalOutcome::Explored {
        option_id: "plan-hyde".to_string(),
        propensity: rational(1, 1),
    };
    let key = medulla_persistence_records::decision_jobs::record_key(record_id);
    let bytes = medulla_persistence_records::decision_jobs::encode_artifact(&entry).unwrap();
    h.store
        .put_decision_artifacts(TENANT, &[(key, bytes)])
        .unwrap();
}

#[cfg(test)]
fn returned_unclassed(ids: &[&str]) -> BoundedVec<ReturnedEvidence, 256> {
    BoundedVec::new(
        ids.iter()
            .map(|id| ReturnedEvidence {
                evidence_id: id.to_string(),
                content_class: None,
                raw_score_ppm: None,
                source: None,
            })
            .collect(),
    )
    .unwrap()
}

fn returned(ids: &[&str], class: &str) -> BoundedVec<ReturnedEvidence, 256> {
    BoundedVec::new(
        ids.iter()
            .map(|id| ReturnedEvidence {
                evidence_id: id.to_string(),
                content_class: Some(class.to_string()),
                raw_score_ppm: None,
                source: None,
            })
            .collect(),
    )
    .unwrap()
}

pub fn outcome(record_id: &str, ids: &[&str], cited: &[&str]) -> RetrievalOutcome {
    RetrievalOutcome {
        record_id: record_id.to_string(),
        returned: returned(ids, "doc"),
        cited: BoundedVec::new(cited.iter().map(|c| c.to_string()).collect()).unwrap(),
        query: None,
        path: None,
        scorer_version: None,
    }
}

pub async fn evaluate_by(h: &Harness, who: &str, record_id: &str, success: bool) {
    let evaluation = DecisionLogOp::Evaluate {
        tenant_id: TENANT.to_string(),
        evaluation: DecisionOutcomeEvaluation {
            record_id: record_id.to_string(),
            evaluation_id: format!("eval-{who}"),
            class: EvidenceClass::Observation,
            selected_agent: "retriever-agent".to_string(),
            lease_holder: "retriever-worker".to_string(),
            fidelity: OutcomeFidelity::ToolCalls,
            success: Some(success),
            backbone: None,
        },
    };
    let _: StoredEvaluation = decode(log_op(h, who, evaluation).await).unwrap();
}

pub fn template(composed_digest: &str) -> RetrievalPathTemplate {
    RetrievalPathTemplate {
        task_class: "urn:task:incident-triage".to_string(),
        composed_digest: composed_digest.to_string(),
        policy_version: "1".to_string(),
        anchor_class: "Incident".to_string(),
        edges: BoundedVec::new(vec![PathEdge {
            relationship: "AFFECTS".to_string(),
            min_hops: 1,
            max_hops: 2,
        }])
        .unwrap(),
        rank: PathRank::Vector,
        slots: BoundedVec::default(),
        skill_ref: Some("skill.incident-triage".to_string()),
    }
}

/// A record only its committer may see, attested: nothing learned from it
/// reaches anyone else.
#[cfg(test)]
async fn attest_private(h: &Harness, template_entry: &DecisionLogEntry) {
    clone_record(h, template_entry, "rec-private");
    let mut private = outcome("rec-private", &["x"], &[]);
    private.returned = returned_unclassed(&["x"]);
    assert!(learn(h, "decider", attest(private)).await.is_ok());
}

// spec: MEDULLA-DECISION-ENGINE-R100
#[tokio::test]
async fn outcomes_teach_nothing_until_an_independent_verdict_joins_them() {
    let h = Harness::new().await;
    let template_entry = executed_template(&h).await;
    clone_executed(&h, &template_entry, "rec-1");
    let units: Vec<String> = (0..12).map(|i| format!("e{i}")).collect();
    let ids: Vec<&str> = units.iter().map(String::as_str).collect();
    let mut attested = outcome("rec-1", &ids, &["e5"]);
    attested.path = Some(template("sha256:schema-a"));

    let foreign = learn(&h, "stranger", attest(attested.clone())).await;
    assert!(
        foreign.unwrap_err().starts_with("PARAMETER_INVALID"),
        "a stranger cannot even see the record"
    );
    attest_private(&h, &template_entry).await;
    let mut bogus = attested.clone();
    bogus.cited = BoundedVec::new(vec!["zz".to_string()]).unwrap();
    assert!(learn(&h, "decider", attest(bogus)).await.is_err());
    let recorded = learn(&h, "decider", attest(attested.clone()))
        .await
        .unwrap();
    assert!(matches!(recorded, LearningRecorded::Outcome(_)));
    let mut conflicting = attested.clone();
    conflicting.cited = BoundedVec::new(vec!["e6".to_string()]).unwrap();
    let conflict = learn(&h, "decider", attest(conflicting)).await;
    assert!(conflict.unwrap_err().starts_with("IDEMPOTENCY_CONFLICT"));

    let negatives = "SELECT evidence_id, rank FROM decision_hard_negatives ORDER BY rank";
    let verdicts =
        "SELECT DISTINCT verdict FROM decision_retrieval_outcomes WHERE record_id = 'rec-1'";
    assert_eq!(
        sql(&h, "decider", verdicts).await,
        vec![vec![json!("unjudged")]]
    );
    assert!(sql(&h, "decider", negatives).await.is_empty());

    evaluate_by(&h, "decider", "rec-1", true).await;
    assert!(
        sql(&h, "decider", negatives).await.is_empty(),
        "the attester's own verdict is never a label"
    );
    evaluate_by(&h, "evaluator", "rec-1", true).await;
    let rows = sql(&h, "decider", negatives).await;
    let expected: Vec<Vec<Value>> = (0..5)
        .map(|i| vec![json!(format!("e{i}")), json!(i + 1)])
        .collect();
    assert_eq!(rows, expected);
    let private =
        "SELECT count(*) FROM decision_retrieval_outcomes WHERE record_id = 'rec-private'";
    assert_eq!(sql(&h, "decider", private).await, vec![vec![json!(1)]]);
    assert_eq!(
        sql(&h, "stranger", private).await,
        vec![vec![json!(0)]],
        "another principal's record is not even counted"
    );
    paths_and_usage_follow_the_verdict(&h).await;
}

/// After the independent success: the path is proven under its schema identity,
/// and the per-class usage is k-anonymised below `min_support`.
#[cfg(test)]
async fn paths_and_usage_follow_the_verdict(h: &Harness) {
    let proven = sql(
        h,
        "decider",
        "SELECT composed_digest, successes, failures, skill_ref FROM decision_proven_paths",
    )
    .await;
    assert_eq!(
        proven,
        vec![vec![
            json!("sha256:schema-a"),
            json!(1),
            json!(0),
            json!("skill.incident-triage")
        ]]
    );
    let usage = sql(
        h,
        "decider",
        "SELECT content_class, returned, cited FROM decision_class_usage",
    )
    .await;
    assert_eq!(
        usage,
        vec![vec![json!("doc"), json!(12), json!(1)]],
        "12 returned units clear the default min_support of 10"
    );
    let cited = sql(
        h,
        "decider",
        "SELECT evidence_id FROM decision_retrieval_outcomes WHERE cited",
    )
    .await;
    assert_eq!(cited, vec![vec![json!("e5")]]);
}

/// Publish a component for `tenant` straight into the library.
#[cfg(test)]
fn publish_for(
    h: &Harness,
    tenant: &str,
    id: &str,
    kind: AgentComponentKind,
) -> ComponentDependency {
    let mut draft = medulla_persistence_records::agent_component::test_component_draft(tenant, id);
    draft.kind = kind;
    // Every publish is its own attempt: take the harness's next nonce so the
    // replay ledger never sees one attempt nonce twice.
    let nonce = h.nonce.get();
    h.nonce.set(nonce + 1);
    let request = medulla_agent_types::agent_component::AgentComponentPublishRequest {
        context: medulla_persistence_records::agent_fixtures::mutation_context(
            &h.store,
            tenant,
            &format!("publish-{tenant}-{id}"),
            nonce,
            0,
            "agent-component:publish",
        ),
        component: draft,
        evaluation_receipt_digest: None,
        body: None,
    };
    let committed = h.store.publish_component(request, None).unwrap();
    ComponentDependency {
        component_id: id.to_string(),
        kind,
        definition_digest: committed.result.component.definition_digest,
    }
}

#[cfg(test)]
fn pin_text(pin: &ComponentDependency) -> String {
    serde_json::to_string(pin).unwrap()
}

#[cfg(test)]
fn bound_request(
    schema: &ComponentDependency,
    provider: Option<&ComponentDependency>,
    model: Option<&ComponentDependency>,
) -> DecideRequest {
    let mut asked = declared_request(
        schema,
        vec![
            declared("plan-deep", 1 << 31),
            declared("plan-hyde", 1 << 32),
        ],
    );
    let mut params = Vec::new();
    for (name, pin) in [
        ("retrieval.provider", provider),
        ("retrieval.reasoning_model", model),
    ] {
        if let Some(pin) = pin {
            params.push(TypedParam {
                name: name.to_string(),
                value: TypedValue::Text(pin_text(pin)),
            });
        }
    }
    asked.params = BoundedVec::new(params).unwrap();
    asked
}

// spec: MEDULLA-DECISION-ENGINE-R029.1
#[tokio::test]
async fn provider_binding_is_independent_and_never_substituted() {
    let h = Harness::new().await;
    let schema = h
        .publish_test_component(
            "schema-declared",
            AgentComponentKind::FeatureSchema,
            "declared-option features",
            Some(&score_schema()),
            None,
        )
        .unwrap();
    let provider = publish_for(&h, TENANT, "provider-a", AgentComponentKind::McpServer);
    let spare = publish_for(&h, TENANT, "provider-b", AgentComponentKind::McpServer);
    let model = publish_for(&h, TENANT, "model-a", AgentComponentKind::ModelProfile);
    let retired = publish_for(
        &h,
        TENANT,
        "provider-retired",
        AgentComponentKind::McpServer,
    );
    h.store
        .retire_component(
            medulla_agent_types::agent_component::AgentComponentRetireRequest {
                context: medulla_persistence_records::agent_fixtures::mutation_context(
                    &h.store,
                    TENANT,
                    "retire-provider",
                    201,
                    1,
                    "agent-component:retire",
                ),
                component_id: "provider-retired".to_string(),
            },
        )
        .unwrap();
    let foreign = publish_for(
        &h,
        "tenant-b",
        "provider-foreign",
        AgentComponentKind::McpServer,
    );

    // Both bound: the record commits exactly the named pins and digests.
    let batch = decide(&h, bound_request(&schema, Some(&provider), Some(&model)))
        .await
        .unwrap();
    let record = batch.records.as_slice()[0].clone();
    let binding = record
        .retrieval_binding
        .clone()
        .expect("a binding is sealed");
    assert_eq!(binding.provider, provider);
    assert_eq!(binding.reasoning_model, Some(model.clone()));
    assert_eq!(binding.tenant_id, TENANT);
    let entry = h
        .store
        .current_component(TENANT, "provider-a")
        .unwrap()
        .unwrap();
    assert_eq!(binding.config_digest, entry.content_digest);
    assert!(binding.request_digest.starts_with("sha256:"));
    for (fact, subject) in [
        ("retrieval_provider", "provider-a"),
        ("reasoning_model", "model-a"),
    ] {
        let premise = record
            .premises
            .iter()
            .find(|p| p.fact == fact)
            .unwrap_or_else(|| panic!("premise {fact}"));
        assert_eq!(premise.subject, subject);
        assert_eq!(premise.class, PremiseClass::Claim);
        assert!(matches!(
            premise.provenance,
            PremiseProvenance::Publisher { .. }
        ));
    }

    // The provider alone binds with no model; the model is independent.
    let alone = decide(&h, bound_request(&schema, Some(&provider), None))
        .await
        .unwrap();
    assert_eq!(
        alone.records.as_slice()[0]
            .retrieval_binding
            .as_ref()
            .unwrap()
            .reasoning_model,
        None
    );
    // A different provider pin binds that provider, never the first.
    let other = decide(&h, bound_request(&schema, Some(&spare), Some(&model)))
        .await
        .unwrap();
    assert_eq!(
        other.records.as_slice()[0]
            .retrieval_binding
            .as_ref()
            .unwrap()
            .provider,
        spare
    );
    // No provider named: no binding, the plan decision runs as before.
    let none = decide(&h, bound_request(&schema, None, None))
        .await
        .unwrap();
    assert!(none.records.as_slice()[0].retrieval_binding.is_none());

    // A retired provider is unavailable; the spare is never substituted.
    let error = decide(&h, bound_request(&schema, Some(&retired), None))
        .await
        .unwrap_err();
    assert!(
        error.starts_with("RETRIEVAL_PROVIDER_UNAVAILABLE"),
        "{error}"
    );
    // Another tenant's provider is invisible, so unavailable.
    let error = decide(&h, bound_request(&schema, Some(&foreign), None))
        .await
        .unwrap_err();
    assert!(
        error.starts_with("RETRIEVAL_PROVIDER_UNAVAILABLE"),
        "{error}"
    );
    // A pin at a digest that is not the provider's current revision is stale.
    let mut stale = provider.clone();
    stale.definition_digest = "sha256:not-the-current-revision".to_string();
    let error = decide(&h, bound_request(&schema, Some(&stale), None))
        .await
        .unwrap_err();
    assert!(error.starts_with("RETRIEVAL_PROVIDER_STALE"), "{error}");
    // The reasoning model fails on its own, whatever the provider is.
    let mut stale_model = model.clone();
    stale_model.definition_digest = "sha256:old-model".to_string();
    let error = decide(
        &h,
        bound_request(&schema, Some(&provider), Some(&stale_model)),
    )
    .await
    .unwrap_err();
    assert!(error.starts_with("RETRIEVAL_PROVIDER_STALE"), "{error}");
    // A reasoning model without a provider is a malformed request.
    let error = decide(&h, bound_request(&schema, None, Some(&model)))
        .await
        .unwrap_err();
    assert!(error.starts_with("PARAMETER_INVALID"), "{error}");

    // DecisionLog Commit persists the binding with the record.
    let committed: DecisionLogCommitted = decode(
        log_op(
            &h,
            "decider",
            DecisionLogOp::Commit {
                record: Box::new(record.clone()),
                evaluator: None,
                approval: None,
            },
        )
        .await,
    )
    .unwrap();
    let bytes = h
        .store
        .decision_artifact(
            TENANT,
            &medulla_persistence_records::decision_jobs::record_key(&committed.record_id),
        )
        .unwrap()
        .expect("the committed record is stored");
    let stored: DecisionLogEntry =
        medulla_persistence_records::decision_jobs::decode_artifact(&bytes, "decision log entry")
            .unwrap();
    assert_eq!(stored.record.retrieval_binding, record.retrieval_binding);
}

// spec: MEDULLA-DECISION-ENGINE-R029.100
#[tokio::test]
async fn inference_mode_and_config_digests_are_bound() {
    let h = Harness::new().await;
    let schema = h
        .publish_test_component(
            "schema-declared",
            AgentComponentKind::FeatureSchema,
            "declared-option features",
            Some(&score_schema()),
            None,
        )
        .unwrap();
    let config = format!("sha256:{}", "a".repeat(64));
    let mode = format!("sha256:{}", "b".repeat(64));
    let ask = |params: Vec<(&str, String)>| {
        let mut asked = declared_request(
            &schema,
            vec![
                declared("plan-deep", 1 << 31),
                declared("plan-hyde", 1 << 32),
            ],
        );
        asked.params = BoundedVec::new(
            params
                .into_iter()
                .map(|(name, value)| TypedParam {
                    name: name.to_string(),
                    value: TypedValue::Text(value),
                })
                .collect(),
        )
        .unwrap();
        asked
    };

    // Both digests bind: each is a Claim premise beside the selected plan.
    let batch = decide(
        &h,
        ask(vec![
            ("retrieval.command_config_digest", config.clone()),
            ("retrieval.inference_mode_digest", mode.clone()),
        ]),
    )
    .await
    .unwrap();
    let record = &batch.records.as_slice()[0];
    for (name, digest) in [
        ("command_config_digest", &config),
        ("inference_mode_digest", &mode),
    ] {
        let premise = record
            .premises
            .iter()
            .find(|premise| premise.fact == format!("{name}={digest}"))
            .unwrap_or_else(|| panic!("no premise for {name}"));
        assert_eq!(premise.class, PremiseClass::Claim);
        assert!(matches!(
            premise.provenance,
            PremiseProvenance::Request { .. }
        ));
    }

    // Neither digest: no such premise.
    let plain = decide(&h, ask(Vec::new())).await.unwrap();
    assert!(!plain.records.as_slice()[0]
        .premises
        .iter()
        .any(|premise| premise.fact.starts_with("command_config_digest=")));

    // One without the other refuses.
    for only in [
        ("retrieval.command_config_digest", config.clone()),
        ("retrieval.inference_mode_digest", mode.clone()),
    ] {
        let error = decide(&h, ask(vec![only])).await.unwrap_err();
        assert!(
            error.starts_with("INFERENCE_MODE_BINDING_INCOMPLETE"),
            "{error}"
        );
    }

    // A digest that is not sha256: plus 64 lowercase hex refuses.
    for bad in [
        "a".repeat(64),
        format!("sha256:{}", "A".repeat(64)),
        format!("sha256:{}", "a".repeat(63)),
    ] {
        let error = decide(
            &h,
            ask(vec![
                ("retrieval.command_config_digest", bad),
                ("retrieval.inference_mode_digest", mode.clone()),
            ]),
        )
        .await
        .unwrap_err();
        assert!(
            error.starts_with("INFERENCE_MODE_DIGEST_INVALID"),
            "{error}"
        );
    }
}
