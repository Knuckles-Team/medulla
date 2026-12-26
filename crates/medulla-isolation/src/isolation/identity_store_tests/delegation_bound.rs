//! How many operations one agent-run delegation names (MEDULLA-IDENTITY-R742).

use super::*;
use crate::rbac_persist::test_support::open_test_store;

pub(super) const TENANT: &str = "tenant-a";
pub(super) const ALICE: &str = "usr:alice";

/// [`Registry`] with as many more operations of an ordinary person as a test asks for.
pub(super) struct Wide;

impl ScopeClassifier for Wide {
    fn class_of(&self, scope: &str) -> Option<ScopeClass> {
        match scope.starts_with("test:operation-") {
            true => Some(ScopeClass::User),
            false => Registry.class_of(scope),
        }
    }

    fn approver_group_of(&self, scope: &str) -> Option<&'static str> {
        Registry.approver_group_of(scope)
    }
}

pub(super) fn operations(count: usize) -> BTreeSet<String> {
    (0..count).map(|n| format!("test:operation-{n}")).collect()
}

/// A durable store in `dir` where `alice` holds one operation more than a delegation may name.
pub(super) fn with_a_person(dir: &std::path::Path) -> IsolationLayer {
    let source = seeded().policy_store().unwrap().authority_snapshot();
    let source = source.unwrap();
    let disk = open_test_store(dir).unwrap();
    disk.compare_and_save(
        disk.authority_snapshot().unwrap().revision(),
        source.policy(),
        source.identities(),
        source.bootstrap(),
    )
    .unwrap();
    let mut layer = IsolationLayer::with_policy_store(Arc::new(disk)).unwrap();
    let mut scopes = operations(MAX_DELEGATION_OPERATIONS + 1);
    scopes.insert("identity:self".to_string());
    let role = IdentityOp::Access(AccessOp::UpsertRole {
        request: RoleUpsert {
            role_id: "reports".to_string(),
            name: "reports".to_string(),
            description: None,
            scopes,
            graph_grants: Vec::new(),
        },
    });
    layer
        .try_apply_identity(&role, &stamp(IDENTITY_ADMIN_SCOPE), NOW, &Wide)
        .unwrap();
    layer
}

/// Record a delegation of `operations` as `alice` does it for herself.
pub(super) fn delegate(
    layer: &mut IsolationLayer,
    id: &str,
    operations: BTreeSet<String>,
) -> Result<IdentityReply, IdentityStoreError> {
    let mut own = IdentityStamp::for_actor(IdentityActor {
        principal_id: ALICE.to_string(),
        delegated: false,
        scopes: BTreeSet::from(["identity:self".to_string()]),
    });
    own.session_tenant = Some(TENANT.to_string());
    let record = DelegationRecord {
        tenant: TENANT.to_string(),
        principal: ALICE.to_string(),
        expires_at: NOW + 60_000,
        kind: DelegationKind::AgentRun,
        run_id: Some("run-1".to_string()),
        agent: None,
        operations,
        ..DelegationRecord::default()
    };
    let request = DelegationRecordWrite {
        work_item_id: id.to_string(),
        record,
    };
    let op = IdentityOp::Delegation(DelegationOp::Record { request });
    layer.try_apply_identity(&op, &own, NOW, &Wide)
}

// spec: MEDULLA-IDENTITY-R742
#[test]
fn a_delegation_names_up_to_512_operations_and_a_restart_reads_them_back() {
    let dir = durable_fixture_dir("delegation-bound");
    let refused = |refusal| Err(IdentityStoreError::Refused(refusal));
    let named = |layer: &IsolationLayer, id: &str| {
        let state = layer.delegation_state(id, TENANT, NOW, &Wide).unwrap()?;
        assert!(state.holds_tool_scope);
        let actor = layer.delegated_actor(id, TENANT, NOW, &Wide)?;
        assert_eq!(
            BTreeSet::from_iter(actor.operations),
            state.record.operations
        );
        Some(state.record.operations)
    };
    let revision = {
        let mut layer = with_a_person(&dir);

        // She holds every one of the 513, so only their number is refused.
        assert_eq!(
            delegate(&mut layer, "d:513", operations(513)),
            refused(IdentityRefusal::InvalidRequest)
        );
        // One operation she does not hold, among 300.
        let mut one_too_many = operations(299);
        one_too_many.insert("test:operation-900".to_string());
        assert_eq!(one_too_many.len(), 300);
        assert_eq!(
            delegate(&mut layer, "d:300", one_too_many),
            refused(IdentityRefusal::DelegationExceedsGrants)
        );
        // An operation nobody registered.
        let mut unknown = operations(299);
        unknown.insert("nowhere:known".to_string());
        assert_eq!(
            delegate(&mut layer, "d:unknown", unknown),
            refused(IdentityRefusal::DelegationExceedsGrants)
        );
        delegate(&mut layer, "d:512", operations(512)).unwrap();
        assert_eq!(named(&layer, "d:512"), Some(operations(512)));
        layer.policy_revision()
    };
    let reopened =
        IsolationLayer::with_policy_store(Arc::new(open_test_store(&dir).unwrap())).unwrap();
    assert_eq!(reopened.policy_revision(), revision);
    assert_eq!(named(&reopened, "d:512"), Some(operations(512)));
    for absent in ["d:513", "d:300", "d:unknown"] {
        assert_eq!(named(&reopened, absent), None, "{absent} stored nothing");
    }
    let _ = std::fs::remove_dir_all(&dir);
}
