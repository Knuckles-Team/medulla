use medulla_storage::owner::jobs_upgrade::*;
use medulla_storage::owner::registry::ANALYTICS_JOBS_BEFORE_JOB_MACHINE;
use medulla_storage::owner::registry::ANALYTICS_JOB_RECORDS;
use redb::ReadableTable;
use serde_json::json;
use serde_json::Value;

fn lease() -> Value {
    json!({ "worker_ref": "w", "epoch": 2, "acquired_at_ms": 10, "expires_at_ms": 20 })
}

fn checkpoint() -> Value {
    json!({ "progress": 0.5, "stage": "half", "state_blob": null, "updated_at_ms": 15 })
}

fn labeled() -> Value {
    json!({ "progress": 0.5, "label": "half", "state_blob": null, "updated_at_ms": 15 })
}

fn record(
    state: Value,
    cancel_requested: bool,
    lease: Option<Value>,
    not_before: i64,
    attempts: u64,
) -> Value {
    json!({
        "job_id": "job-0000000000000001",
        "retry": { "max_attempts": 3, "backoff_ms": 10, "attempts_made": attempts },
        "state": state,
        "cancel_requested": cancel_requested,
        "lease_epoch": 2,
        "lease": lease,
        "last_worker_ref": "w",
        "not_before_ms": not_before,
        "output": null,
        "created_at_ms": 1,
        "updated_at_ms": 2,
    })
}

fn converted_state(old: Value) -> Value {
    let converted = convert_job_record(&old).unwrap();
    let object = converted.as_object().unwrap();
    for dropped in ["cancel_requested", "lease", "not_before_ms"] {
        assert!(!object.contains_key(dropped), "{dropped} is dropped");
    }
    assert_eq!(object["job_id"], "job-0000000000000001");
    assert_eq!(object["lease_epoch"], 2);
    object["state"].clone()
}

// spec: MEDULLA-CQ-ORCH-R811.4

#[test]
fn maps_every_stored_combination_to_one_state() {
    let running = json!({ "Running": { "checkpoint": checkpoint() } });
    let publishing = json!({ "Publishing": { "result_ref": "r", "checkpoint": checkpoint() } });
    // A live job keeps its variant and carries its lease in the payload.
    assert_eq!(
        converted_state(record(running.clone(), false, Some(lease()), 0, 1)),
        json!({ "Running": { "lease": lease(), "checkpoint": labeled() } })
    );
    assert_eq!(
        converted_state(record(publishing.clone(), false, Some(lease()), 0, 1)),
        json!({ "Publishing": { "lease": lease(), "result_ref": "r", "checkpoint": labeled() } })
    );
    // A cancel request with a lease waits for its holder; without one it is cancelled.
    for state in [running.clone(), publishing.clone()] {
        assert_eq!(
            converted_state(record(state.clone(), true, Some(lease()), 0, 1)),
            json!({ "CancelRequested": { "lease": lease(), "checkpoint": labeled() } })
        );
        assert_eq!(
            converted_state(record(state, true, None, 0, 1)),
            json!({ "Cancelled": { "checkpoint": labeled() } })
        );
    }
    // A running or publishing job with no lease and no cancel request is reclaimable: it
    // becomes Submitted carrying its checkpoint.
    for state in [running.clone(), publishing.clone()] {
        assert_eq!(
            converted_state(record(state, false, None, 0, 1)),
            json!({ "Submitted": { "checkpoint": labeled() } })
        );
    }
    // A submitted job with a delay waits in Backoff, attempted or never attempted.
    assert_eq!(
        converted_state(record(json!("Submitted"), false, None, 500, 1)),
        json!({ "Backoff": { "not_before_ms": 500, "checkpoint": null } })
    );
    assert_eq!(
        converted_state(record(json!("Submitted"), false, None, 500, 0)),
        json!({ "Backoff": { "not_before_ms": 500, "checkpoint": null } })
    );
    assert_eq!(
        converted_state(record(json!("Submitted"), false, None, 0, 2)),
        json!({ "Submitted": { "checkpoint": null } })
    );
    // Terminal states keep their payload.
    for (state, expected) in [
        (
            json!({ "Succeeded": { "result_ref": "r", "checkpoint": checkpoint() } }),
            json!({ "Succeeded": { "result_ref": "r", "checkpoint": labeled() } }),
        ),
        (
            json!({ "Failed": { "reason": "boom", "checkpoint": null } }),
            json!({ "Failed": { "reason": "boom", "checkpoint": null } }),
        ),
        (
            json!({ "Cancelled": { "checkpoint": checkpoint() } }),
            json!({ "Cancelled": { "checkpoint": labeled() } }),
        ),
    ] {
        assert_eq!(converted_state(record(state, true, None, 0, 1)), expected);
    }
}

// spec: MEDULLA-CQ-ORCH-R811.4

#[test]
fn unmappable_record_fails_the_upgrade() {
    let expected = "JOBS_RECORD_UNMAPPABLE: job-0000000000000001";
    // A state outside the old shape.
    for state in [
        json!("Running"),
        json!({ "Backoff": { "not_before_ms": 1, "checkpoint": null } }),
        json!({ "Running": { "checkpoint": checkpoint() }, "Failed": {} }),
        json!({ "Running": "not a body" }),
    ] {
        assert_eq!(
            convert_job_record(&record(state, false, Some(lease()), 0, 1)).unwrap_err(),
            expected
        );
    }
    // A record without the cancel flag is not the old shape.
    let mut missing = record(json!("Submitted"), false, None, 0, 0);
    missing.as_object_mut().unwrap().remove("cancel_requested");
    assert_eq!(convert_job_record(&missing).unwrap_err(), expected);
    // The whole table refuses: nothing is committed and the old table stays.
    let dir = tempfile::tempdir().unwrap();
    let database = redb::Database::create(dir.path().join("jobs.redb")).unwrap();
    let write = database.begin_write().unwrap();
    {
        let mut table = write.open_table(ANALYTICS_JOBS_BEFORE_JOB_MACHINE).unwrap();
        let good = rmp_serde::to_vec_named(&record(json!("Submitted"), false, None, 0, 0)).unwrap();
        table
            .insert("job-0000000000000001", good.as_slice())
            .unwrap();
        let mut bad = record(
            json!({ "Running": { "checkpoint": "not a checkpoint" } }),
            false,
            None,
            0,
            1,
        );
        bad["job_id"] = json!("job-0000000000000002");
        let bad = rmp_serde::to_vec_named(&bad).unwrap();
        table
            .insert("job-0000000000000002", bad.as_slice())
            .unwrap();
    }
    assert_eq!(
        convert_job_rows(&write).unwrap_err(),
        "JOBS_RECORD_UNMAPPABLE: job-0000000000000002"
    );
    drop(write);
}

// spec: MEDULLA-CQ-ORCH-R811.4

#[test]
fn rows_move_to_the_new_table_and_the_old_table_is_deleted() {
    let dir = tempfile::tempdir().unwrap();
    let database = redb::Database::create(dir.path().join("jobs.redb")).unwrap();
    let write = database.begin_write().unwrap();
    {
        let mut table = write.open_table(ANALYTICS_JOBS_BEFORE_JOB_MACHINE).unwrap();
        let live = record(
            json!({ "Running": { "checkpoint": checkpoint() } }),
            false,
            Some(lease()),
            0,
            1,
        );
        table
            .insert(
                "job-0000000000000001",
                rmp_serde::to_vec_named(&live).unwrap().as_slice(),
            )
            .unwrap();
    }
    convert_job_rows(&write).unwrap();
    {
        let records = write.open_table(ANALYTICS_JOB_RECORDS).unwrap();
        let stored = records.get("job-0000000000000001").unwrap().unwrap();
        let decoded: Value = rmp_serde::from_slice(stored.value()).unwrap();
        assert_eq!(
            decoded["state"],
            json!({ "Running": { "lease": lease(), "checkpoint": labeled() } })
        );
    }
    let remaining: Vec<String> = write
        .list_tables()
        .unwrap()
        .map(|table| redb::TableHandle::name(&table).to_string())
        .collect();
    assert!(
        !remaining.iter().any(|name| name == "analytics_jobs"),
        "{remaining:?}"
    );
    assert!(remaining.iter().any(|name| name == "analytics_job_records"));
}
