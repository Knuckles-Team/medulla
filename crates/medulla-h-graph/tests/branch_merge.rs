//! The three-way merge of a branch and the resolution of its conflicts, through the public
//! functions of the crate.

mod merge {
    use medulla_catalog_types::graph_schema::shadow_branch::SchemaRepairActivation;
    use medulla_catalog_types::graph_schema::shadow_branch::SchemaRepairStep;
    use medulla_h_graph::graph_ops::branch::merge::*;

    fn node(node_type: &str, key: &str) -> EntityIdentity {
        EntityIdentity::Node {
            tenant: "t".into(),
            node_type: node_type.into(),
            key: key.into(),
        }
    }

    fn edge(source: &str, target: &str, relation_type: &str) -> EntityIdentity {
        EntityIdentity::Edge {
            source: source.into(),
            target: target.into(),
            relation_type: relation_type.into(),
        }
    }

    fn version(props: &[(&str, &str)]) -> EntityVersion {
        EntityVersion {
            properties: props
                .iter()
                .map(|(key, value)| (key.to_string(), value.to_string()))
                .collect(),
        }
    }

    /// The passed R102.1 gate: every required step, in order.
    fn passed_gate(digest: &str) -> SchemaRepairActivation {
        SchemaRepairActivation {
            candidate_digest: digest.into(),
            completed: SchemaRepairActivation::REQUIRED_ORDER.to_vec(),
        }
    }

    // spec: MEDULLA-BRANCH-MERGE-R004
    #[test]
    fn entity_level_outcomes() {
        let person42 = node("person", "42");
        let person7 = node("person", "7");
        let knows = edge("42", "7", "KNOWS");

        // The base head: one node and one edge.
        let base = EntitySnapshot::from([
            (person42.clone(), version(&[("name", "Ada")])),
            (knows.clone(), version(&[("since", "1900")])),
        ]);

        // Disjoint: the source adds person 7, the target renames person 42.
        let source = EntitySnapshot::from([
            (person42.clone(), version(&[("name", "Ada")])),
            (person7.clone(), version(&[("name", "Grace")])),
            (knows.clone(), version(&[("since", "1900")])),
        ]);
        let target = EntitySnapshot::from([
            (person42.clone(), version(&[("name", "Ada Lovelace")])),
            (knows.clone(), version(&[("since", "1900")])),
        ]);
        let gates = ValidationGates::from([
            (person42.clone(), passed_gate("sha256:target-rename")),
            (person7.clone(), passed_gate("sha256:source-add")),
        ]);
        let plan = merge_entities(&base, &source, &target, &gates)
            .expect("disjoint and one-sided changes merge clean");
        assert!(plan.conflicts.is_empty(), "{plan:?}");
        assert_eq!(plan.unchanged, vec![knows.clone()]);
        assert_eq!(
            plan.adopted_from_source.get(&person7),
            Some(&Some(version(&[("name", "Grace")]))),
        );
        assert_eq!(
            plan.held_on_target.get(&person42),
            Some(&version(&[("name", "Ada Lovelace")])),
        );
        // The published target state: the target rows plus the adopted row.
        let published = plan.published_target(&target);
        assert_eq!(
            published.get(&person42),
            Some(&version(&[("name", "Ada Lovelace")])),
        );
        assert_eq!(
            published.get(&person7),
            Some(&version(&[("name", "Grace")])),
        );

        // One-sided: only the source renames person 42; the target keeps base.
        let source_side = EntitySnapshot::from([
            (person42.clone(), version(&[("name", "Ada Byron")])),
            (knows.clone(), version(&[("since", "1900")])),
        ]);
        let target_side = base.clone();
        let source_gates =
            ValidationGates::from([(person42.clone(), passed_gate("sha256:source-rename"))]);
        let plan = merge_entities(&base, &source_side, &target_side, &source_gates)
            .expect("a one-sided change is adopted");
        assert_eq!(
            plan.adopted_from_source.get(&person42),
            Some(&Some(version(&[("name", "Ada Byron")])),),
        );
        assert!(plan.held_on_target.is_empty());
        assert!(plan.conflicts.is_empty());
        assert_eq!(
            plan.published_target(&target_side).get(&person42),
            Some(&version(&[("name", "Ada Byron")])),
        );
        // A one-sided deletion is adopted the same way: the row is removed.
        let source_delete = EntitySnapshot::from([(knows.clone(), version(&[("since", "1900")]))]);
        let delete_gates =
            ValidationGates::from([(person42.clone(), passed_gate("sha256:delete"))]);
        let plan = merge_entities(&base, &source_delete, &target_side, &delete_gates)
            .expect("a one-sided deletion is adopted");
        assert_eq!(plan.adopted_from_source.get(&person42), Some(&None));
        assert_eq!(plan.published_target(&target_side).len(), 1);

        // Both sides: source and target each rename person 42 differently.
        let target_rename = EntitySnapshot::from([
            (person42.clone(), version(&[("name", "Ada Lovelace")])),
            (knows.clone(), version(&[("since", "1900")])),
        ]);
        // Conflicts are not adopted, so no gate is recorded for them.
        let plan = merge_entities(&base, &source_side, &target_rename, &ValidationGates::new())
            .expect("a both-sides change is a conflict, not a failure");
        assert_eq!(plan.conflicts, vec![person42.clone()]);
        assert!(plan.adopted_from_source.is_empty());
        assert!(plan.held_on_target.is_empty());
        // The conflict keeps the target's row until R005 resolves it.
        assert_eq!(
            plan.published_target(&target_rename).get(&person42),
            Some(&version(&[("name", "Ada Lovelace")])),
        );

        // Identical on both sides (a re-merge of a write the target already
        // holds): the change converges — no conflict, no adoption, and the
        // target keeps its row. No gate is claimed.
        let converged =
            EntitySnapshot::from([(person42.clone(), version(&[("name", "Ada Lovelace")]))]);
        let plan = merge_entities(&base, &converged, &converged, &ValidationGates::new())
            .expect("an identical both-sides change converges without a conflict");
        assert!(plan.conflicts.is_empty());
        assert!(plan.adopted_from_source.is_empty());
        assert!(plan.held_on_target.is_empty());
        assert_eq!(
            plan.published_target(&converged).get(&person42),
            Some(&version(&[("name", "Ada Lovelace")])),
        );

        // Invalid: the adopted entity's gate missed the shadow-branch ingest
        // step; the whole merge refuses with MERGE_ADOPTION_INVALID{entity}.
        let broken_gate = SchemaRepairActivation {
            candidate_digest: "sha256:adopted".into(),
            completed: vec![
                SchemaRepairStep::MappingDecided,
                SchemaRepairStep::AboxCheckPassed,
                SchemaRepairStep::Approved,
            ],
        };
        let broken_gates = ValidationGates::from([(person42.clone(), broken_gate)]);
        let refusal = merge_entities(&base, &source_side, &target_side, &broken_gates)
            .expect_err("an invalid adoption refuses the whole merge");
        assert_eq!(refusal.code(), MergeAdoptionRefusal::CODE);
        assert_eq!(refusal.entity, person42);
        // spec: MEDULLA-BRANCH-MERGE-R004
        assert_eq!(
            refusal.message(),
            format!("MERGE_ADOPTION_INVALID{{{}}}", person42.describe())
        );
        assert!(refusal.detail.contains("ShadowBranchIngested"));

        // A claimed entity with no recorded gate refuses the same way.
        let refusal = merge_entities(&base, &source_side, &target_side, &ValidationGates::new())
            .expect_err("a missing gate refuses");
        assert_eq!(refusal.entity, person42);
        assert_eq!(refusal.code(), MergeAdoptionRefusal::CODE);
    }
}

mod conflict {
    use medulla_agent_types::agent_component::ComponentDependency;
    use medulla_agent_types::agent_component::DecisionPolicyRef;
    use medulla_decision_statistical_types::decision::resolve_conflict::WINNER_A;
    use medulla_decision_statistical_types::decision::resolve_conflict::WINNER_B;
    use medulla_decision_statistical_types::decision::statistical::question_kind::QuestionKind;
    use medulla_decision_types::decision::record::AbstainReason;
    use medulla_decision_types::decision::statistical::ScoredOption;
    use medulla_decision_types::decision::statistical::StatisticalOutcome;
    use medulla_h_graph::graph_ops::branch::conflict::*;
    use medulla_h_graph::graph_ops::branch::merge::EntityIdentity;
    use medulla_h_graph::graph_ops::branch::merge::EntitySnapshot;
    use medulla_h_graph::graph_ops::branch::merge::EntityVersion;
    use medulla_mutation_types::branch::ConflictOutcome;
    use medulla_mutation_types::branch::ConflictSide;
    use medulla_server_api::state::ServerState;
    use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;
    use medulla_types_contract::contract::BoundedVec;
    use medulla_types_contract::refusal_code::RefusalCode;
    use std::sync::Arc;
    use tokio::sync::RwLock;
    use {
        medulla_decision_statistical_types::decision::numeric::QuantScaleTag,
        medulla_decision_statistical_types::decision::numeric::QuantisedValue,
    };

    fn version(pairs: &[(&str, &str)]) -> EntityVersion {
        EntityVersion {
            properties: pairs
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
        }
    }

    fn evidence(reliability: &str, confidence: &str) -> EntityVersion {
        version(&[
            ("source_reliability", reliability),
            ("confidence", confidence),
            ("valid_from", "100"),
            ("tx_from", "110"),
            ("evidence_refs", "[\"doc:1\"]"),
        ])
    }

    fn identity() -> EntityIdentity {
        EntityIdentity::Node {
            tenant: "t".into(),
            node_type: "Person".into(),
            key: "42".into(),
        }
    }

    fn winner_outcome(id: &str) -> StatisticalOutcome {
        let scores = BoundedVec::new(vec![ScoredOption {
            option_id: id.to_string(),
            score: QuantisedValue {
                scale: QuantScaleTag::Q32,
                value: 1,
            },
            probability: None,
        }])
        .unwrap();
        StatisticalOutcome::advisory(scores, false)
    }

    // spec: MEDULLA-BRANCH-MERGE-R005
    #[test]
    fn candidates_come_from_provenance_and_missing_evidence_stays_open() {
        let parsed = candidate_from(&evidence("0.5", "0.8")).unwrap();
        assert_eq!(parsed.source_reliability, 0.5);
        assert_eq!(parsed.confidence, 0.8);
        assert_eq!((parsed.valid_from, parsed.tx_from), (100, 110));
        assert_eq!(parsed.valid_until, None);
        assert_eq!(parsed.evidence_refs, vec!["doc:1".to_string()]);
        let closed = version(&[
            ("source_reliability", "1"),
            ("confidence", "1"),
            ("valid_from", "1"),
            ("valid_until", "9"),
            ("tx_from", "2"),
        ]);
        let closed = candidate_from(&closed).unwrap();
        assert_eq!(closed.valid_until, Some(9));
        assert!(closed.evidence_refs.is_empty());
        assert!(candidate_from(&evidence("0.5", "not-a-number")).is_err());
        assert!(candidate_from(&evidence("0.5", "1.5")).is_err());
        assert!(candidate_from(&evidence("NaN", "0.5")).is_err());
        assert!(candidate_from(&version(&[("confidence", "0.5")])).is_err());

        // The outcome copies the decision's winner or abstention code unchanged.
        assert_eq!(
            outcome_of(&winner_outcome(WINNER_A), "rec-1").unwrap(),
            ConflictOutcome::Resolved {
                winner: ConflictSide::A,
                decision_id: "rec-1".into()
            }
        );
        assert_eq!(
            outcome_of(&winner_outcome(WINNER_B), "rec-2").unwrap(),
            ConflictOutcome::Resolved {
                winner: ConflictSide::B,
                decision_id: "rec-2".into()
            }
        );
        let abstained = StatisticalOutcome::Abstained {
            reasons: BoundedVec::new(vec![AbstainReason::Family {
                family: QuestionKind::ResolveConflict,
                code: RefusalCode::new("CONFLICT_UNRESOLVED"),
                detail: String::new(),
            }])
            .unwrap(),
        };
        assert_eq!(
            outcome_of(&abstained, "rec-3").unwrap(),
            ConflictOutcome::Open {
                code: "CONFLICT_UNRESOLVED".into()
            }
        );
        assert!(outcome_of(&winner_outcome("other"), "rec-4").is_err());
    }

    // spec: MEDULLA-BRANCH-MERGE-R005
    #[tokio::test]
    async fn a_deleted_or_unparseable_side_is_open_and_runs_no_decision() {
        use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;
        let state = Arc::new(RwLock::new(ServerState::new_for_test(
            "conflict-test-secret",
            ServerState::test_isolation("agent"),
        )));
        let verified = VerifiedRequestContext::verified_for_test_in_tenant("agent", "t");
        let schema = ComponentDependency {
            component_id: "schema".into(),
            kind: medulla_agent_types::agent_component::AgentComponentKind::FeatureSchema,
            definition_digest: "d".into(),
        };
        let id = identity();
        let present: EntitySnapshot = [(id.clone(), evidence("0.9", "0.9"))].into();
        let absent = EntitySnapshot::new();
        let broken: EntitySnapshot = [(id.clone(), evidence("0.9", "oops"))].into();
        // No decider is installed: any decide call would be an Err, so an Ok
        // result proves no decision ran for these conflicts.
        for (source, target) in [
            (&absent, &present),
            (&present, &absent),
            (&broken, &present),
        ] {
            let records = merge_conflicts(
                &state,
                &verified,
                std::slice::from_ref(&id),
                source,
                target,
                DecisionPolicyRef::Default,
                &schema,
            )
            .await
            .unwrap();
            assert_eq!(records.len(), 1);
            assert_eq!(
                records[0].outcome,
                ConflictOutcome::Open {
                    code: "CONFLICT_EVIDENCE_MISSING".into()
                }
            );
            assert_eq!(records[0].policy_digest, None);
        }
        // Both sides readable: the missing decider refuses the whole merge.
        let refused = merge_conflicts(
            &state,
            &verified,
            std::slice::from_ref(&id),
            &present,
            &present,
            DecisionPolicyRef::Default,
            &schema,
        )
        .await;
        assert!(refused
            .unwrap_err()
            .contains("conflict decider is not installed"));
    }
}
