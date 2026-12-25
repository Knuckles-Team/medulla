use super::*;

fn release(drop_before_ms: Option<u64>) -> Release {
    Release {
        at_ms: 20,
        by: "ada".to_string(),
        request: "request-1".to_string(),
        drop_before_ms,
    }
}

fn state_of(data_dir: &Path) -> EngineHoldState {
    match FoundRecord::read(data_dir) {
        FoundRecord::Known(record) => record.state(),
        found => panic!("no record: {found:?}"),
    }
}

// spec: MEDULLA-DURABLE-KERNEL-R862.20
#[test]
fn a_hold_lasts_over_restarts_until_its_release() {
    let dir = tempfile::tempdir().unwrap();
    hold_restored(dir.path(), "restored", 1, 10).unwrap();
    for _restart in 0..2 {
        let engine = EngineHold::open(dir.path());
        let refusal = engine.refuse(EngineWork::HandOut).unwrap_err();
        assert!(refusal.starts_with("ENGINE_HELD: "), "{refusal}");
        assert!(refusal.contains("ReleaseHold"), "{refusal}");
        assert_eq!(engine.held().unwrap().since_ms, 10);
        assert!(engine.was_restored());
    }
    let engine = EngineHold::open(dir.path());
    engine.release(release(Some(15))).unwrap();
    for released in [engine, EngineHold::open(dir.path())] {
        assert_eq!(released.refuse(EngineWork::HandOut), Ok(()));
        assert_eq!(released.delivers_from_ms(), 15);
        assert!(released.was_released_by("request-1"));
        assert!(!released.was_released_by("request-2"));
        assert!(released.was_restored(), "the jobs of before stay lost");
    }
}

// spec: MEDULLA-DURABLE-KERNEL-R862.21
#[test]
fn a_release_of_an_engine_that_is_not_held_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    write_first_record(dir.path(), 5, None).unwrap();
    let serving = EngineHold::open(dir.path());
    let refused = serving.release(release(None)).unwrap_err().to_string();
    let expected = "TRANSITION_REFUSED: EngineHoldMachine refused 'Release' from 'serving'";
    assert!(refused.starts_with(expected), "{refused}");

    hold_restored(dir.path(), "restored", 1, 10).unwrap();
    let engine = EngineHold::open(dir.path());
    engine.release(release(Some(15))).unwrap();
    // The same request again, after a stop before its answer was recorded, finds it done.
    EngineHold::open(dir.path())
        .release(release(Some(15)))
        .unwrap();
    let another = Release {
        request: "request-2".to_string(),
        ..release(Some(99))
    };
    let refused = engine.release(another).unwrap_err().to_string();
    assert!(refused.contains("from 'released'"), "{refused}");
    assert_eq!(engine.delivers_from_ms(), 15, "the first release stays");
}

// spec: MEDULLA-DURABLE-KERNEL-R862.20
#[test]
fn what_a_release_left_out_stays_left_out_in_a_copy() {
    let dir = tempfile::tempdir().unwrap();
    hold_restored(dir.path(), "restored", 1, 10).unwrap();
    let engine = EngineHold::open(dir.path());
    engine.release(release(Some(15))).unwrap();

    let before = copied_record(dir.path(), true);
    hold_copy(dir.path(), before, "copied", 30).unwrap();
    let copy = EngineHold::open(dir.path());
    assert!(!copy.allows(EngineWork::Schedules));
    copy.release(release(None)).unwrap();
    assert_eq!(copy.delivers_from_ms(), 15);
    assert!(copy.was_restored(), "the bundle held no jobs");

    // A second restore into the place starts from the bundle alone.
    hold_restored(dir.path(), "restored again", 1, 40).unwrap();
    assert_eq!(EngineHold::open(dir.path()).delivers_from_ms(), 0);
}

// spec: MEDULLA-DURABLE-KERNEL-R862.20
#[test]
fn a_record_that_is_lost_holds_and_its_release_names_the_time() {
    for damage in [None, Some(&b"{"[..]), Some(&b"{\"state\":\"serving\"}"[..])] {
        let dir = tempfile::tempdir().unwrap();
        hold_restored(dir.path(), "restored", 1, 10).unwrap();
        EngineHold::open(dir.path())
            .release(release(Some(15)))
            .unwrap();
        let path = dir.path().join(ENGINE_RECORD_FILE);
        match damage {
            None => std::fs::remove_file(&path).unwrap(),
            Some(bytes) => std::fs::write(&path, bytes).unwrap(),
        }
        let engine = EngineHold::open(dir.path());
        let held = engine.held().expect("held");
        assert!(held.reason().contains(ENGINE_RECORD_FILE), "{held:?}");
        let refused = engine.release(release(None)).unwrap_err();
        assert_eq!(refused, ReleaseRefused::DropBeforeRequired);
        assert!(engine.held().is_some(), "still held");

        // A copy of it has not found the time either.
        let before = copied_record(dir.path(), true);
        hold_copy(dir.path(), before, "copied", 30).unwrap();
        let copy = EngineHold::open(dir.path());
        assert_eq!(
            copy.release(release(None)).unwrap_err(),
            ReleaseRefused::DropBeforeRequired
        );
        copy.release(release(Some(15))).unwrap();
        assert_eq!(EngineHold::open(dir.path()).delivers_from_ms(), 15);
    }
}

// spec: MEDULLA-DURABLE-KERNEL-R862.20
#[test]
fn the_first_record_serves_and_a_store_that_lost_it_is_held() {
    let dir = tempfile::tempdir().unwrap();
    write_first_record(dir.path(), 5, None).unwrap();
    assert_eq!(state_of(dir.path()), EngineHoldState::Serving);
    let engine = EngineHold::open(dir.path());
    assert!(EngineWork::ALL.iter().all(|work| engine.allows(*work)));

    write_first_record(dir.path(), 5, Some("its record is gone".to_string())).unwrap();
    let engine = EngineHold::open(dir.path());
    assert_eq!(engine.held().unwrap().reason(), "its record is gone");
    assert_eq!(
        engine.release(release(None)).unwrap_err(),
        ReleaseRefused::DropBeforeRequired
    );

    // Only a store that shows no trace of a record counts as one without.
    std::fs::remove_file(dir.path().join(ENGINE_RECORD_FILE)).unwrap();
    assert_eq!(
        copied_record(dir.path(), false).state(),
        EngineHoldState::Serving
    );
    assert_eq!(
        copied_record(dir.path(), true).state(),
        EngineHoldState::Held
    );
}

// spec: MEDULLA-DURABLE-KERNEL-R862.22
#[test]
fn a_retired_directory_starts_no_engine_and_is_retired_for_one_place() {
    let dir = tempfile::tempdir().unwrap();
    let (first, second) = (Path::new("/new/one"), Path::new("/new/two"));
    write_first_record(dir.path(), 5, None).unwrap();
    assert_eq!(refuse_retired(dir.path()), Ok(()));
    assert_eq!(retire_store(dir.path(), first, 9), Ok(true));
    assert_eq!(retire_store(dir.path(), first, 9), Ok(true), "a repeat");
    assert_eq!(retire_store(dir.path(), second, 9), Ok(false));
    let refused = refuse_retired(dir.path()).unwrap_err();
    assert!(refused.starts_with("STORE_RETIRED: "), "{refused}");
    assert!(refused.contains("/new/one"), "{refused}");
    assert!(!EngineHold::open(dir.path()).allows(EngineWork::Serve));

    // Brought back it is held, because the engine of the new place can run.
    let before = copied_record(dir.path(), true);
    hold_copy(dir.path(), before, "brought back", 30).unwrap();
    assert_eq!(refuse_retired(dir.path()), Ok(()));
    assert_eq!(state_of(dir.path()), EngineHoldState::Held);
}

// spec: MEDULLA-DURABLE-KERNEL-R862.22
#[test]
fn a_move_ends_the_hold_only_when_its_source_is_retired_and_was_not_held() {
    let dir = tempfile::tempdir().unwrap();
    for (retired, held, expected) in [
        (true, false, EngineHoldState::Serving),
        (true, true, EngineHoldState::Held),
        (false, false, EngineHoldState::Held),
    ] {
        hold_restored(dir.path(), "moved", 1, 10).unwrap();
        arrive(dir.path(), retired, held).unwrap();
        assert_eq!(state_of(dir.path()), expected, "{retired} {held}");
    }
}

// spec: MEDULLA-DURABLE-KERNEL-R862.20
#[test]
fn only_the_transition_function_changes_the_state() {
    let source = include_str!("../hold.rs");
    let writes: Vec<&str> = source
        .lines()
        .map(str::trim)
        .filter(|line| line.contains(".state = ") || line.starts_with("state: "))
        .collect();
    assert_eq!(
        writes,
        [
            "state: EngineHoldState,",
            "state: EngineHoldState::default(),",
            "self.state = self.state.apply(event, holds)?;",
        ]
    );
}
