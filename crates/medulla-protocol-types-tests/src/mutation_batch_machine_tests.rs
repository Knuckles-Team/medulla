use medulla_method_contract::transition_refused::TransitionRefusalReason;
use medulla_method_contract::transition_refused::{MachineEvent, MachineState};
use medulla_protocol_types::mutation_batch::{MutationBatchStatus, MUTATION_BATCH_MACHINE};

// spec: MEDULLA-DURABLE-KERNEL-R874.10
#[test]
fn every_legal_transition_applies() {
    for edge in MUTATION_BATCH_MACHINE.edges {
        assert_eq!(edge.from.apply(edge.event), Ok(edge.to), "{}", edge.id);
    }
    assert_eq!(
        MutationBatchStatus::committed(),
        MutationBatchStatus::Committed
    );
}

// spec: MEDULLA-DURABLE-KERNEL-R874.10
#[test]
fn every_illegal_pair_is_refused_with_transition_refused() {
    let machine = &MUTATION_BATCH_MACHINE;
    let mut illegal = 0;
    for &state in machine.states {
        for &event in machine.events {
            if machine
                .edges
                .iter()
                .any(|e| e.from == state && e.event == event)
            {
                continue;
            }
            illegal += 1;
            let refused = state.apply(event).unwrap_err();
            assert_eq!(refused.reason, TransitionRefusalReason::TerminalState);
            assert_eq!(refused.machine, "MutationBatchMachine");
            assert_eq!(refused.from, state.stored());
            assert_eq!(refused.event, event.name());
            assert_eq!(refused.code().as_str(), "TRANSITION_REFUSED");
        }
    }
    assert_eq!(
        illegal,
        machine.states.len() * machine.events.len() - machine.edges.len()
    );
}

// spec: MEDULLA-DURABLE-KERNEL-R874.10
#[test]
fn no_writer_sets_status_outside_apply() {
    for (name, source) in [
        (
            "medulla-transaction/src/saga.rs",
            include_str!("../../medulla-transaction/src/saga.rs"),
        ),
        (
            "medulla-transaction/src/commit.rs",
            include_str!("../../medulla-transaction/src/commit.rs"),
        ),
    ] {
        let production = source.split("#[cfg(test)]").next().unwrap();
        // `MutationBatchStatus::committed()` is the machine's own one-shot route
        // (`initial.apply(Commit)`), the writer row R874.10 names for `finish_inner`;
        // any other status written here would bypass the table.
        let writes: Vec<&str> = production
            .lines()
            .map(str::trim)
            .filter(|line| {
                !line.starts_with("//")
                    && !line.starts_with("status: MutationBatchStatus::committed(),")
                    && (line.starts_with("status: MutationBatchStatus::")
                        || line.contains(".status = "))
            })
            .collect();
        assert!(writes.is_empty(), "{name}: {writes:?}");
    }
}
