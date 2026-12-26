//! The readiness report of the process (MEDULLA-OBSERVE-R007.2).
//!
//! [`readiness_report`] reads the process-wide readiness registry and builds the
//! [`ReadinessReport`] the `Health` call and the `/readyz` probe serve. The registry is read on
//! its own: no server state lock is taken, so the report answers while the state lock is held.

use medulla_method_contract::readiness_report::{
    Blocker, GraphReadiness, ReadinessReport, MAX_HEALTH_BLOCKERS,
};
use medulla_method_contract::storage_faults::{storage_faults, STORAGE_FAULT_LATCHED};
use medulla_method_contract::transition_refused::MachineState;

use crate::machine::readiness::{ReadinessEvent, ReadinessState, STATE_LOCK_BUSY};
use crate::registry::readiness::GraphReadinessRow;
use crate::watchdog::PAGE_IN_TASK_PREFIX;

/// The state a process blocker names: the one the readiness machine reaches by `Degrade` from its
/// initial state (edge D06), so the report takes it from the machine, not from a literal.
fn process_blocker_state() -> &'static str {
    ReadinessState::initial()
        .apply(ReadinessEvent::Degrade)
        .map_or("degraded", MachineState::stored)
}

/// The report of the readiness registry `rows`. `lock_busy` is `Some(holder)` when the server
/// state lock did not answer in time: the report is then not ready and its first blocker is the
/// process blocker `STATE_LOCK_BUSY`, which names the holder of the lock when one is known.
/// `faults` names each store file that refuses every write since an I/O error, with the time of
/// its first fault: each one is a blocker that stays (MEDULLA-OBSERVE-R007.6).
pub fn report_of(
    rows: Vec<GraphReadinessRow>,
    lock_busy: Option<Option<String>>,
    faults: Vec<(String, u64)>,
) -> ReadinessReport {
    let mut graphs = Vec::with_capacity(rows.len());
    let mut blockers = Vec::new();
    if let Some(holder) = lock_busy {
        blockers.push(Blocker {
            graph: String::new(),
            state_text: process_blocker_state().to_string(),
            reason_code: STATE_LOCK_BUSY.to_string(),
            since_unix_ms: 0,
            task: holder,
        });
    }
    let room = MAX_HEALTH_BLOCKERS - blockers.len();
    blockers.extend(faults.into_iter().take(room).map(|(store, since)| Blocker {
        graph: store,
        state_text: process_blocker_state().to_string(),
        reason_code: STORAGE_FAULT_LATCHED.to_string(),
        since_unix_ms: since,
        task: None,
    }));
    for row in rows {
        let reason_code = row.reason.as_ref().map(|reason| reason.code.clone());
        if row.state != ReadinessState::Ready && blockers.len() < MAX_HEALTH_BLOCKERS {
            let task = row
                .reason
                .as_ref()
                .and_then(|reason| reason.task.clone())
                .or_else(|| {
                    (row.state == ReadinessState::Materializing)
                        .then(|| format!("{PAGE_IN_TASK_PREFIX}{}", row.graph))
                });
            blockers.push(Blocker {
                graph: row.graph.clone(),
                state_text: row.state.stored().to_string(),
                reason_code: reason_code
                    .clone()
                    .unwrap_or_else(|| row.state.stored().to_ascii_uppercase()),
                since_unix_ms: row.since_unix_ms,
                task,
            });
        }
        graphs.push(GraphReadiness {
            graph: row.graph,
            state_text: row.state.stored().to_string(),
            reason_code,
            since_unix_ms: row.since_unix_ms,
        });
    }
    ReadinessReport {
        ready: blockers.is_empty(),
        graphs,
        blockers,
        warmups: Vec::new(),
        certification_posture: false,
    }
}

/// The report of the process-wide readiness registry.
pub fn readiness_report(lock_busy: Option<Option<String>>) -> ReadinessReport {
    let mut report = report_of(crate::readiness().snapshot(), lock_busy, storage_faults());
    report.warmups = crate::warmups().snapshot();
    use medulla_method_contract::readiness_report::{
        closed_graphs_entry, cores_entry, damaged_records_entry, engine_hold_entry,
        ignored_settings_entry, refused_sources_entry, unwritten_audits_entry,
    };
    let entries = [
        closed_graphs_entry(),
        cores_entry(),
        damaged_records_entry(),
        engine_hold_entry(),
        ignored_settings_entry(),
        refused_sources_entry(),
        unwritten_audits_entry(),
    ];
    report.warmups.extend(entries.into_iter().flatten());
    report.warmups.sort_by(|a, b| a.name.cmp(&b.name));
    report.certification_posture =
        medulla_method_contract::readiness_report::certification_posture_set();
    report
}

#[cfg(test)]
mod certification_posture_tests {
    use super::*;

    // spec: MEDULLA-FEDERATED-QUERY-R043.1
    #[test]
    fn a_refused_source_is_counted_and_the_engine_stays_ready() {
        use medulla_method_contract::readiness_report::{
            note_source_refused, source_registered, source_removed, REFUSED_SOURCES_NAME,
        };
        const ADDRESS: &str = "postgres://u@db.example:5432/sales";
        let listed = || {
            let report = readiness_report(None);
            assert!(
                !report.blockers.iter().any(|b| b.graph.is_empty()),
                "a refused source is no blocker"
            );
            report
                .warmups
                .into_iter()
                .find(|entry| entry.name == REFUSED_SOURCES_NAME)
        };
        assert_eq!(listed(), None);
        note_source_refused(ADDRESS, true);
        assert_eq!(listed(), None, "no registered source names the address");
        source_registered(ADDRESS);
        source_registered(ADDRESS);
        assert_eq!(listed(), None);
        note_source_refused(ADDRESS, true);
        let entry = listed().expect("the refused sources are listed");
        assert_eq!(entry.state_text, "failed");
        let reason = entry.reason.expect("a reason");
        assert!(
            reason.contains("setting: 2;"),
            "each source counts: {reason}"
        );
        assert!(!reason.contains("db.example"), "{reason}");
        source_removed(ADDRESS);
        let reason = listed()
            .and_then(|entry| entry.reason)
            .expect("one is left");
        assert!(reason.contains("setting: 1;"), "{reason}");
        note_source_refused(ADDRESS, false);
        assert_eq!(listed(), None);
        source_removed(ADDRESS);
    }

    // spec: MEDULLA-DURABLE-KERNEL-R882
    #[test]
    fn a_report_names_the_certification_posture_only_when_it_is_set() {
        let plain = report_of(Vec::new(), None, Vec::new());
        assert!(!plain.certification_posture);
        let plain_json = serde_json::to_value(&plain).expect("the report encodes");
        assert!(
            plain_json.get("certification_posture").is_none(),
            "a production report carries no posture field"
        );
        let mut posture = plain.clone();
        posture.certification_posture = true;
        let json = serde_json::to_value(&posture).expect("the report encodes");
        assert_eq!(json["certification_posture"], serde_json::json!(true));
        let decoded: ReadinessReport = serde_json::from_value(json).expect("the report decodes");
        assert!(decoded.certification_posture);
    }
}
