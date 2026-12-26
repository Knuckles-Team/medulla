//! The records whose state is one stored field, each with its machine
//! (MEDULLA-IDENTITY-R760.24).

use crate::project_mode_machine::PROJECT_MODE_MACHINE;
use crate::proposal_machine::PROPOSAL_MACHINE;
use medulla_method_contract::transition_refused::MachineState;

/// A kind of record whose state is one stored field.
#[derive(Clone, Copy, Debug)]
pub struct StatefulRecord {
    /// The name of its machine.
    pub machine: &'static str,
    /// The label of the record.
    pub label: &'static str,
    /// The start of its id, when an operation reads it by id. A row under such an id is the record
    /// with its label alone, or with no label where `id_alone`.
    pub id_prefix: Option<&'static str>,
    /// Whether no other trade gives its rows such an id.
    pub id_alone: bool,
    /// The keys that tell the record from a row of another trade with the same label.
    pub marks: &'static [&'static str],
    /// The field that holds the state.
    pub field: &'static str,
    /// The stored text of the state a new record starts in.
    pub initial: &'static str,
}

/// Every such record. Its operations run as `LandingRecord` work.
pub fn stateful_records() -> [StatefulRecord; 2] {
    [
        StatefulRecord {
            machine: PROPOSAL_MACHINE.name,
            label: "Proposal",
            id_prefix: Some("proposal:"),
            id_alone: false,
            marks: &["evidence", "project"],
            field: "status",
            initial: PROPOSAL_MACHINE.initial.stored(),
        },
        StatefulRecord {
            machine: PROJECT_MODE_MACHINE.name,
            label: "ProjectMode",
            id_prefix: Some("projectmode:"),
            id_alone: true,
            marks: &["mode"],
            field: "mode",
            initial: PROJECT_MODE_MACHINE.initial.stored(),
        },
    ]
}
