//! Skill tiers served through `Decide` kind `Promotion` and the load set
//! (MEDULLA-DECISION-ENGINE-R714.3 to R714.6).

use super::*;
use medulla_decision_policy_types::decision::held_out::RevisionSubject;
use medulla_decision_policy_types::decision::skill_evolution::RolloutSet;
use medulla_decision_run_types::decision::statistical::log::{DecisionLogCommitted, DecisionLogOp};
use medulla_decision_run_types::decision::statistical::retrieval::{LearningWrite, PointerRef};
use medulla_decision_statistical_types::decision::codes::PROMOTION_EVAL_TOO_SMALL;
use medulla_decision_stats::decision::promotion::rollout_set_digest;
use medulla_decision_types::decision::statistical::StatisticalDecisionRecord;
use medulla_decision_types::decision::statistical::{TypedParam, TypedValue};
use medulla_h_decide_execution_answer_tests::decide::stat_tests::retrieval_tests::learn;
use medulla_h_decide_stat_tests::decide::stat_tests::path_preference_tests::pins;
use medulla_h_decide_stat_tests::decide::stat_tests::promotion_tests::promotion_request;
use medulla_persistence_records::agent_library::AgentLibraryStateExt;
use medulla_persistence_records::decision_jobs::encode_artifact;
use serde_json::json;
use {
    medulla_decision_policy_types::skill_eval::SuiteBand,
    medulla_decision_policy_types::skill_eval::SuiteReport,
};
use {
    medulla_decision_statistical_types::decision::promotion_tier::SkillTier,
    medulla_decision_statistical_types::decision::promotion_tier::TierReview,
    medulla_decision_statistical_types::decision::promotion_tier::ALWAYS_ON_CAPACITY_REACHED,
    medulla_decision_statistical_types::decision::promotion_tier::TIER_DOWNGRADE_NEEDS_REVIEW,
    medulla_decision_statistical_types::decision::promotion_tier::TIER_REVIEW_MISSING,
    medulla_decision_statistical_types::decision::promotion_tier::TIER_SELF_REVIEW,
};
use {
    medulla_h_decide_execution_answer_tests::decide::stat_tests::learning_tests::activate,
    medulla_h_decide_execution_answer_tests::decide::stat_tests::learning_tests::pointer_state,
};

use {
    medulla_h_decide_base::decide::stat_skill_tier::read_tier,
    medulla_h_decide_base::decide::stat_skill_tier::write_tier,
};

const SKILL: &str = "skill:triage@3";
const GRAPH: &str = "__commons__";
/// The caller of every promotion in this file: the engine reads its teams from the
/// identity store and its authorship from the graph under this agent id (MEDULLA-IDENTITY-R739).
const REVIEWER: &str = "decider";

/// A person that holds the review scope: its principal is its own effective agent, with no
/// delegation and no service prefix, so the engine binds it as the reviewer.
fn reviewer() -> VerifiedRequestContext {
    caller(REVIEWER)
}

/// `principal` in a session of its own, with the review scope.
fn caller(principal: &str) -> VerifiedRequestContext {
    VerifiedRequestContext::from_verified_claims(
        medulla_identity_core_types::acl::RequestContextClaims {
            principal: principal.to_string(),
            tenant: TENANT.to_string(),
            audience: "medulla".to_string(),
            agent_id: principal.to_string(),
            roles: Vec::new(),
            scopes: vec!["kg:read".to_string(), "skills:review".to_string()],
            policy_version: "policy-test".to_string(),
            delegation: Vec::new(),
            node: None,
            priority: None,
            delegation_id: None,
        },
        format!("test:{principal}"),
    )
}

/// A decision is logged by the principal that made it: the reviewer decided every record here,
/// so the reviewer commits it (the shared `commit` helper commits as the plain test principal).
async fn commit(h: &Harness, record: &StatisticalDecisionRecord) -> DecisionLogCommitted {
    commit_as(h, &reviewer(), record).await.unwrap()
}

async fn commit_as(
    h: &Harness,
    caller: &VerifiedRequestContext,
    record: &StatisticalDecisionRecord,
) -> Result<DecisionLogCommitted, String> {
    decode(
        medulla_h_decide::decide::log::handle_decision_log(
            &h.state,
            9,
            caller,
            DecisionLogOp::Commit {
                record: Box::new(record.clone()),
                evaluator: None,
                approval: None,
            },
        )
        .await,
    )
}

/// A promotion decided by a caller that holds the review scope.
async fn decide(h: &Harness, request: DecideRequest) -> Result<DecisionBatch, String> {
    decide_as(h, &reviewer(), request).await
}

async fn decide_as(
    h: &Harness,
    caller: &VerifiedRequestContext,
    request: DecideRequest,
) -> Result<DecisionBatch, String> {
    decode(medulla_h_decide::decide::statistical::handle_decide(&h.state, 1, caller, request).await)
}

fn subject(tier: Option<SkillTier>) -> RevisionSubject {
    RevisionSubject::Skill {
        skill_ref: SKILL.to_owned(),
        tier,
    }
}

fn skill_set(challenger: &str, champion: &str) -> RolloutSet {
    RolloutSet {
        program_ref: SKILL.to_owned(),
        challenger_ref: challenger.to_owned(),
        champion_ref: Some(champion.to_owned()),
        ..medulla_h_decide_stat_tests::decide::stat_tests::promotion_tests::rollout_set(150_000)
    }
}

fn review(tier: SkillTier, team: &str) -> TierReview {
    TierReview {
        tier,
        reviewer_team: team.to_owned(),
        approval_ref: None,
        eval_report_ref: None,
    }
}

/// A promotion request with the tier review and the graph the membership is read from.
fn tiered_request(
    schema: &medulla_agent_types::agent_component::ComponentDependency,
    tier: SkillTier,
    receipt: &str,
    challenger: &str,
    review: Option<&TierReview>,
) -> DecideRequest {
    let mut request = promotion_request(schema, &subject(Some(tier)), receipt, challenger);
    let mut params: Vec<TypedParam> = request.params.as_slice().to_vec();
    params.push(TypedParam {
        name: "graph".to_owned(),
        value: TypedValue::Text(GRAPH.to_owned()),
    });
    if let Some(review) = review {
        params.push(TypedParam {
            name: "tier_review".to_owned(),
            value: TypedValue::Text(serde_json::to_string(review).unwrap()),
        });
    }
    request.params = BoundedVec::new(params).unwrap();
    request
}

async fn record_set(h: &Harness, set: &RolloutSet) -> String {
    learn(
        h,
        "decider",
        LearningWrite::RecordRollouts {
            set: Box::new(set.clone()),
        },
    )
    .await
    .unwrap();
    rollout_set_digest(set)
}

async fn graph_core(h: &Harness) -> std::sync::Arc<medulla_graph_core::graph::GraphCore> {
    h.state
        .read()
        .await
        .registry
        .get(GRAPH)
        .expect("graph exists")
        .core
        .clone()
}

/// `principal` joins `team` the way an administrator registers it.
async fn member(h: &Harness, principal: &str, team: &str) {
    let mut state = h.state.write().await;
    let mut identity = state.isolation.get_identity(principal).unwrap_or_else(|| {
        medulla_identity_core_types::acl::AgentIdentity {
            agent_id: principal.to_owned(),
            role: medulla_identity_core_types::acl::AgentRole::Agent,
            teams: Vec::new(),
            roles: Vec::new(),
        }
    });
    identity.teams.push(team.to_owned());
    state.isolation.register_agent(identity);
}

/// The skill as somebody else than the reviewer wrote it, or as `owner` did.
fn put_skill(core: &medulla_graph_core::graph::GraphCore, owner: &str) {
    core.add_node(
        SKILL.to_string(),
        rmp_serde::to_vec_named(
            &json!({"type": "Skill", "tenant_id": TENANT, "_owner": owner, "_visibility": "public"}),
        )
        .unwrap(),
    );
}

fn facts(batch: &DecisionBatch) -> Vec<String> {
    batch.records.as_slice()[0]
        .premises
        .iter()
        .map(|p| p.fact.clone())
        .collect()
}

fn abstain_code(batch: &DecisionBatch) -> String {
    let StatisticalOutcome::Abstained { reasons } = &batch.records.as_slice()[0].outcome else {
        panic!(
            "expected an abstention, got {:?}",
            batch.records.as_slice()[0].outcome
        )
    };
    reasons.as_slice()[0].code().as_str().to_owned()
}

/// Promote `challenger` on a decision that wins, commit it and move the pointer.
async fn promote_to(
    h: &Harness,
    schema: &medulla_agent_types::agent_component::ComponentDependency,
    tier: SkillTier,
    challenger: &str,
    champion: &str,
    review: &TierReview,
) -> DecisionBatch {
    let digest = record_set(h, &skill_set(challenger, champion)).await;
    let batch = decide(
        h,
        tiered_request(schema, tier, &digest, challenger, Some(review)),
    )
    .await
    .unwrap();
    let record = batch.records.as_slice()[0].clone();
    commit(h, &record).await;
    pointer_state(
        h,
        PointerRef::Champion {
            subject: subject(None),
        },
        activate(challenger, &record.record_id),
    )
    .await
    .unwrap();
    batch
}

// spec: MEDULLA-DECISION-ENGINE-R714, MEDULLA-DECISION-ENGINE-R714.3, MEDULLA-DECISION-ENGINE-R714.6
#[tokio::test]
async fn a_skill_climbs_domain_core_and_always_on() {
    let h = Harness::with_isolation(ServerState::test_isolation("decider")).await;
    let pins = pins(&h, TENANT);
    let core = graph_core(&h).await;
    put_skill(&core, "someone-else");
    member(&h, REVIEWER, "support").await;
    member(&h, REVIEWER, "platform").await;
    let store = h.state.write().await.ensure_agent_library().unwrap();

    // Domain: a team approver.
    let domain = review(SkillTier::Domain, "support");
    let batch = promote_to(
        &h,
        &pins.0,
        SkillTier::Domain,
        "revision:one",
        "revision:zero",
        &domain,
    )
    .await;
    assert!(
        facts(&batch).contains(&"tier:target=domain".to_owned()),
        "{:?}",
        facts(&batch)
    );
    assert_eq!(
        read_tier(&store, TENANT, SKILL).unwrap(),
        Some(SkillTier::Domain)
    );

    // Core: the platform team and a healthy suite report of enough cases.
    let core_review = review(SkillTier::Core, "platform");
    let digest = record_set(&h, &skill_set("revision:two", "revision:one")).await;
    let missing_report = decide(
        &h,
        tiered_request(
            &pins.0,
            SkillTier::Core,
            &digest,
            "revision:two",
            Some(&core_review),
        ),
    )
    .await
    .unwrap();
    assert_eq!(abstain_code(&missing_report), TIER_REVIEW_MISSING.as_str());
    let report = |cases: u64| SuiteReport {
        golden_ppm: 50_000,
        real_ppm: 800_000,
        judged_ppm: 150_000,
        pass_rate_ppm: 800_000,
        band: SuiteBand::Healthy,
        case_count: cases,
    };
    let put_report = |cases: u64| {
        let key = format!("skill-eval-report:{SKILL}");
        let current = store.decision_artifact(TENANT, &key).unwrap();
        store
            .swap_decision_artifact(
                TENANT,
                &key,
                current,
                encode_artifact(&report(cases)).unwrap(),
            )
            .unwrap();
    };
    put_report(5);
    let small = decide(
        &h,
        tiered_request(
            &pins.0,
            SkillTier::Core,
            &digest,
            "revision:two",
            Some(&core_review),
        ),
    )
    .await
    .unwrap();
    assert_eq!(abstain_code(&small), PROMOTION_EVAL_TOO_SMALL.as_str());
    put_report(40);
    promote_to(
        &h,
        &pins.0,
        SkillTier::Core,
        "revision:two",
        "revision:one",
        &core_review,
    )
    .await;
    assert_eq!(
        read_tier(&store, TENANT, SKILL).unwrap(),
        Some(SkillTier::Core)
    );

    // AlwaysOn at count 99, then at 100.
    for n in 0..99 {
        write_tier(
            &store,
            TENANT,
            &format!("skill:other-{n}"),
            SkillTier::AlwaysOn,
        )
        .unwrap();
    }
    let always_on = review(SkillTier::AlwaysOn, "platform");
    let batch = promote_to(
        &h,
        &pins.0,
        SkillTier::AlwaysOn,
        "revision:three",
        "revision:two",
        &always_on,
    )
    .await;
    assert!(
        facts(&batch).contains(&"tier:always_on=99/100".to_owned()),
        "{:?}",
        facts(&batch)
    );
    assert_eq!(
        read_tier(&store, TENANT, SKILL).unwrap(),
        Some(SkillTier::AlwaysOn)
    );
    write_tier(&store, TENANT, "skill:other-99", SkillTier::AlwaysOn).unwrap();
    let digest = record_set(&h, &skill_set("revision:four", "revision:three")).await;
    let full = decide(
        &h,
        tiered_request(
            &pins.0,
            SkillTier::AlwaysOn,
            &digest,
            "revision:four",
            Some(&always_on),
        ),
    )
    .await
    .unwrap();
    assert_eq!(abstain_code(&full), ALWAYS_ON_CAPACITY_REACHED.as_str());
}

// spec: MEDULLA-DECISION-ENGINE-R714.5
#[tokio::test]
async fn a_review_that_does_not_qualify_is_refused_and_a_downgrade_needs_an_approver() {
    let h = Harness::with_isolation(ServerState::test_isolation("decider")).await;
    let pins = pins(&h, TENANT);
    let core = graph_core(&h).await;
    put_skill(&core, "someone-else");
    let store = h.state.write().await.ensure_agent_library().unwrap();
    let digest = record_set(&h, &skill_set("revision:one", "revision:zero")).await;

    // No review, and a reviewer who is in no team, both lack the receipt.
    let none = decide(
        &h,
        tiered_request(&pins.0, SkillTier::Domain, &digest, "revision:one", None),
    )
    .await
    .unwrap();
    assert_eq!(abstain_code(&none), TIER_REVIEW_MISSING.as_str());
    let stranger = review(SkillTier::Domain, "support");
    let outsider = decide(
        &h,
        tiered_request(
            &pins.0,
            SkillTier::Domain,
            &digest,
            "revision:one",
            Some(&stranger),
        ),
    )
    .await
    .unwrap();
    assert_eq!(abstain_code(&outsider), TIER_REVIEW_MISSING.as_str());

    // A skill that holds Core moves down to Domain only with an approver.
    member(&h, REVIEWER, "support").await;
    write_tier(&store, TENANT, SKILL, SkillTier::Core).unwrap();
    let down = decide(
        &h,
        tiered_request(&pins.0, SkillTier::Domain, &digest, "revision:one", None),
    )
    .await
    .unwrap();
    assert_eq!(abstain_code(&down), TIER_DOWNGRADE_NEEDS_REVIEW.as_str());
    let approved = review(SkillTier::Domain, "support");
    let down = decide(
        &h,
        tiered_request(
            &pins.0,
            SkillTier::Domain,
            &digest,
            "revision:one",
            Some(&approved),
        ),
    )
    .await
    .unwrap();
    assert!(facts(&down).contains(&"tier:target=domain".to_owned()));
}

// spec: MEDULLA-IDENTITY-R739
#[tokio::test]
async fn a_tiered_promotion_needs_the_review_scope_and_the_reviewer_is_the_verified_caller() {
    let h = Harness::with_isolation(ServerState::test_isolation("decider")).await;
    let pins = pins(&h, TENANT);
    let core = graph_core(&h).await;
    put_skill(&core, "someone-else");
    member(&h, REVIEWER, "support").await;
    member(&h, "principal:root", "platform").await;
    let digest = record_set(&h, &skill_set("revision:one", "revision:zero")).await;
    let domain = review(SkillTier::Domain, "support");

    // Without the scope the request is refused before anything is read.
    let refused = decide_as(
        &h,
        &verified(),
        tiered_request(
            &pins.0,
            SkillTier::Domain,
            &digest,
            "revision:one",
            Some(&domain),
        ),
    )
    .await
    .expect_err("the review scope is required");
    assert!(refused.contains("TIER_REVIEW_SCOPE_REQUIRED"), "{refused}");

    // A forged `tier_reviewer` names a platform member, but the reviewer is the verified caller, who is in the support team only: a Core
    // review is no receipt.
    let mut forged = tiered_request(
        &pins.0,
        SkillTier::Core,
        &digest,
        "revision:one",
        Some(&review(SkillTier::Core, "platform")),
    );
    let mut params = forged.params.as_slice().to_vec();
    params.push(TypedParam {
        name: "tier_reviewer".to_owned(),
        value: TypedValue::Text("principal:root".to_owned()),
    });
    forged.params = BoundedVec::new(params).unwrap();
    let batch = decide(&h, forged).await.unwrap();
    assert_eq!(abstain_code(&batch), TIER_REVIEW_MISSING.as_str());
}

// spec: MEDULLA-IDENTITY-R739
#[tokio::test]
async fn platform_or_team_review_is_decided_by_the_reviewers_registered_teams() {
    let h = Harness::with_isolation(ServerState::test_isolation("decider")).await;
    let pins = pins(&h, TENANT);
    let core = graph_core(&h).await;
    put_skill(&core, "someone-else");
    let store = h.state.write().await.ensure_agent_library().unwrap();
    let digest = record_set(&h, &skill_set("revision:one", "revision:zero")).await;
    let put_report = || {
        let key = format!("skill-eval-report:{SKILL}");
        let current = store.decision_artifact(TENANT, &key).unwrap();
        let report = SuiteReport {
            golden_ppm: 50_000,
            real_ppm: 800_000,
            judged_ppm: 150_000,
            pass_rate_ppm: 800_000,
            band: SuiteBand::Healthy,
            case_count: 40,
        };
        store
            .swap_decision_artifact(TENANT, &key, current, encode_artifact(&report).unwrap())
            .unwrap();
    };
    put_report();
    write_tier(&store, TENANT, SKILL, SkillTier::Domain).unwrap();

    // A team member claims the platform team for a Core review: the claim decides nothing.
    member(&h, REVIEWER, "support").await;
    let claim = review(SkillTier::Core, "platform");
    let team_only = decide(
        &h,
        tiered_request(
            &pins.0,
            SkillTier::Core,
            &digest,
            "revision:one",
            Some(&claim),
        ),
    )
    .await
    .unwrap();
    assert_eq!(abstain_code(&team_only), TIER_REVIEW_MISSING.as_str());

    // The same team member reviews for a Domain skill by its team and the review is accepted.
    let domain = review(SkillTier::Domain, "platform");
    let team_review = decide(
        &h,
        tiered_request(
            &pins.0,
            SkillTier::Domain,
            &digest,
            "revision:one",
            Some(&domain),
        ),
    )
    .await
    .unwrap();
    assert!(facts(&team_review).contains(&"tier:target=domain".to_owned()));

    // Once the reviewer is registered in the platform team, the Core review is accepted.
    member(&h, REVIEWER, "platform").await;
    let platform = decide(
        &h,
        tiered_request(
            &pins.0,
            SkillTier::Core,
            &digest,
            "revision:one",
            Some(&claim),
        ),
    )
    .await
    .unwrap();
    assert!(
        facts(&platform).contains(&"tier:target=core".to_owned()),
        "{:?}",
        facts(&platform)
    );
}

// spec: MEDULLA-IDENTITY-R739
#[tokio::test]
async fn the_author_cannot_review_its_own_revision_and_another_reviewer_can() {
    let h = Harness::with_isolation(ServerState::test_isolation("decider")).await;
    let pins = pins(&h, TENANT);
    let core = graph_core(&h).await;
    put_skill(&core, "someone-else");
    member(&h, REVIEWER, "support").await;
    let digest = record_set(&h, &skill_set("revision:one", "revision:zero")).await;
    let domain = review(SkillTier::Domain, "support");

    // The reviewer wrote the revision: refused, with the code of the two-person rule.
    put_skill(&core, REVIEWER);
    let own = decide(
        &h,
        tiered_request(
            &pins.0,
            SkillTier::Domain,
            &digest,
            "revision:one",
            Some(&domain),
        ),
    )
    .await
    .unwrap();
    assert_eq!(abstain_code(&own), TIER_SELF_REVIEW.as_str());

    // Another principal wrote it: the same reviewer is accepted.
    put_skill(&core, "someone-else");
    let other = decide(
        &h,
        tiered_request(
            &pins.0,
            SkillTier::Domain,
            &digest,
            "revision:one",
            Some(&domain),
        ),
    )
    .await
    .unwrap();
    assert!(facts(&other).contains(&"tier:target=domain".to_owned()));
}

// spec: MEDULLA-IDENTITY-R739, MEDULLA-IDENTITY-R760.39
#[tokio::test]
async fn a_service_carries_out_a_promotion_that_a_person_approved() {
    use medulla_decision_policy_types::decision::approval::ApprovalSubject;
    use medulla_h_decide_base::decide::stat_approval;
    let h = Harness::with_isolation(ServerState::test_isolation("decider")).await;
    let pins = pins(&h, TENANT);
    let core = graph_core(&h).await;
    put_skill(&core, "someone-else");
    member(&h, "ana", "support").await;
    h.state.write().await.isolation.register_agent(
        medulla_identity_core_types::acl::AgentIdentity {
            agent_id: "service:deployer".to_owned(),
            role: medulla_identity_core_types::acl::AgentRole::System,
            teams: Vec::new(),
            roles: Vec::new(),
        },
    );
    let store = h.state.write().await.ensure_agent_library().unwrap();
    let digest = record_set(&h, &skill_set("revision:one", "revision:zero")).await;
    let service = caller("service:deployer");
    let subject = |revision: &str| ApprovalSubject::SkillTier {
        skill_ref: SKILL.to_owned(),
        tier: SkillTier::Domain,
        revision: revision.to_owned(),
        receipt_digest: digest.clone(),
    };
    let now = medulla_kernel::kernel::dispatch_support::authoritative_now_ms();
    let ask = |approval_ref: Option<String>| {
        let named = TierReview {
            approval_ref,
            ..review(SkillTier::Domain, "support")
        };
        tiered_request(
            &pins.0,
            SkillTier::Domain,
            &digest,
            "revision:one",
            Some(&named),
        )
    };

    // Nobody approved, and the service can not approve either.
    let none = decide_as(&h, &service, ask(None)).await.unwrap();
    assert_eq!(abstain_code(&none), TIER_REVIEW_MISSING.as_str());
    let own = stat_approval::record(&h.state, &store, &service, subject("revision:one"), now).await;
    assert!(own.unwrap_err().starts_with("ACCESS_DENIED"));

    // A person's approval of another revision covers nothing here.
    let ana = caller("ana");
    let other = stat_approval::record(&h.state, &store, &ana, subject("revision:two"), now)
        .await
        .unwrap();
    let refused = decide_as(&h, &service, ask(Some(other.approval_ref))).await;
    assert!(refused.unwrap_err().starts_with("APPROVAL_DIGEST_MISMATCH"));

    // The approval of this revision counts, for one record.
    let given = stat_approval::record(&h.state, &store, &ana, subject("revision:one"), now)
        .await
        .unwrap();
    assert_eq!(given.reviewer_principal, "ana");
    let batch = decide_as(&h, &service, ask(Some(given.approval_ref.clone())))
        .await
        .unwrap();
    assert!(facts(&batch).contains(&"tier:target=domain".to_owned()));
    let record = batch.records.as_slice()[0].clone();
    commit_as(&h, &service, &record).await.unwrap();
    let spent = stat_approval::use_row(&store, TENANT, &given.approval_ref, "record:another");
    assert!(spent.unwrap_err().starts_with("APPROVAL_USED"));
}
