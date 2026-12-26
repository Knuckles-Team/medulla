use crate::redb_store::work_item::claim::{claim_grant_lease, claim_reclaim_expired_lease};
use medulla_store::redb_store::{
    decode_durable,
    store_graph_names::{property_string, property_u64},
};
use medulla_work_item_records::redb_store::work_item::effect::{
    apply_mark_effect_started, apply_record_effect_receipt, effect_started, EffectFence,
    EffectRefusal, ReceiptWrite,
};
use medulla_work_types_orchestration::work_item_read::{EffectOutcome, ReceiptId};
use medulla_work_types_orchestration::work_item_read::{
    EffectPhase, EffectReceipt, WORK_ITEM_EFFECT_PHASE,
};

fn claimed() -> serde_json::Map<String, serde_json::Value> {
    serde_json::json!({
        "node_type": "WorkItem", "tenant": "t", "status": "running",
        "lease_owner": "w", "lease_epoch": 2, "fencing_token": 2,
        "lease_expires_at": 100.0, "attempt": 3, "max_attempts": 3,
        "row_revision": 4
    })
    .as_object()
    .cloned()
    .expect("object")
}

fn fence(expected_revision: u64) -> EffectFence<'static> {
    EffectFence {
        tenant: "t",
        worker_id: "w",
        lease_epoch: 2,
        fencing_token: 2,
        expected_revision,
    }
}

fn receipt(outcome: EffectOutcome) -> EffectReceipt {
    EffectReceipt {
        job_id: "job".into(),
        request_ref: "sha256:r".into(),
        principal_ref: "p".into(),
        outcome,
        receipt_ref: ReceiptId::parse(&format!("sha256:{}", "c".repeat(64))).unwrap(),
        committed_at: 7,
    }
}

// spec: MEDULLA-DURABLE-KERNEL-R820.2
#[test]
fn started_expiry_keeps_attempt_and_blocks_dead_letter() {
    let mut props = claimed();
    let before = props.clone();
    assert_eq!(
        apply_mark_effect_started(&mut props, &fence(3), 50.0),
        Err(EffectRefusal::RevisionConflict { current: 4 })
    );
    assert_eq!(props, before, "a refusal changes nothing");
    let mut stale = claimed();
    stale.insert("lease_epoch".into(), 9.into());
    assert_eq!(
        apply_mark_effect_started(&mut stale, &fence(4), 50.0),
        Err(EffectRefusal::ClaimStale)
    );
    assert_eq!(
        apply_mark_effect_started(&mut props, &fence(4), 50.0),
        Ok(5)
    );
    assert!(effect_started(&props));

    // Lease expiry at the attempt ceiling: back to ready, never dead_letter.
    let retired =
        claim_reclaim_expired_lease(&mut props, "job", "running", 200.0).expect("reclaims");
    assert!(!retired);
    assert_eq!(property_string(&props, "status"), "ready");
    assert_eq!(property_u64(&props, "attempt"), 3);

    // The next claim continues the same attempt.
    let (_, attempt) = claim_grant_lease(&mut props, "w2", 201.0, 300.0).expect("grants");
    assert_eq!(attempt, 3);

    // Without a started effect the same expiry dead-letters.
    let mut plain = claimed();
    assert!(claim_reclaim_expired_lease(&mut plain, "job", "running", 200.0).expect("ok"));
    assert_eq!(property_string(&plain, "status"), "dead_letter");
}

// spec: MEDULLA-DURABLE-KERNEL-R820.1
#[test]
fn a_receipt_with_a_text_id_is_replayed_but_never_written() {
    let mut props = claimed();
    apply_mark_effect_started(&mut props, &fence(4), 50.0).expect("marks");
    let before = props.clone();
    // The bytes an earlier release stored.
    let stored = rmp_serde::to_vec_named(&serde_json::json!({
        "job_id": "job", "request_ref": "sha256:r", "principal_ref": "p",
        "outcome": "applied", "receipt_ref": "provider message 17", "committed_at": 7
    }))
    .unwrap();
    let old: EffectReceipt = decode_durable(&stored).expect("an old receipt is read");
    let mut write = |stored: Option<&EffectReceipt>| {
        apply_record_effect_receipt(
            &mut props,
            "job",
            ("sha256:r", "p"),
            old.clone(),
            stored,
            5,
            60.0,
        )
    };
    assert_eq!(write(Some(&old)), Ok(ReceiptWrite::Replay(old.clone())));
    assert_eq!(write(None), Err(EffectRefusal::ReceiptIdInvalid));
    assert_eq!(props, before, "neither writes anything");
}

#[test]
fn receipt_replay_returns_stored_receipt() {
    let mut props = claimed();
    apply_mark_effect_started(&mut props, &fence(4), 50.0).expect("marks");
    let admitted = ("sha256:r", "p");
    let first = apply_record_effect_receipt(
        &mut props,
        "job",
        admitted,
        receipt(EffectOutcome::Applied),
        None,
        5,
        60.0,
    )
    .expect("stores");
    let ReceiptWrite::Store(stored) = first else {
        panic!("first receipt stores");
    };
    assert_eq!(
        property_string(&props, WORK_ITEM_EFFECT_PHASE),
        EffectPhase::Resolved.as_stored()
    );
    let after = props.clone();
    assert_eq!(
        apply_record_effect_receipt(
            &mut props,
            "job",
            admitted,
            receipt(EffectOutcome::Applied),
            Some(&stored),
            6,
            61.0,
        ),
        Ok(ReceiptWrite::Replay(stored.clone()))
    );
    assert_eq!(
        apply_record_effect_receipt(
            &mut props,
            "job",
            admitted,
            receipt(EffectOutcome::NotApplied),
            Some(&stored),
            6,
            61.0,
        ),
        Err(EffectRefusal::ReceiptConflict)
    );
    assert_eq!(
        apply_record_effect_receipt(
            &mut props,
            "other",
            admitted,
            receipt(EffectOutcome::Applied),
            None,
            6,
            61.0,
        ),
        Err(EffectRefusal::ReceiptMismatch)
    );
    assert_eq!(props, after, "replay and refusals write nothing");
}
