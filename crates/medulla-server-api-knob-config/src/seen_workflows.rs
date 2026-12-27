//! The registered workflows one reader sees (MEDULLA-DECISION-ENGINE-R166.10).
//!
//! The read, the timetable, the match for a question, the start by an identity and the catalog
//! find a registration here, so that one rule decides for all of them.

use medulla_graph_core::graph::GraphCore;
use medulla_work_types_orchestration::orchestration::workflows::{
    read_registration, WorkflowHolder, WorkflowIdentity, WorkflowRegistrationEntry,
    WorkflowRegistryError, WORKFLOW_NODE_TYPE,
};

use crate::carrier::GraphReadAuthority;

type Row = serde_json::Map<String, serde_json::Value>;

/// Who reads under `authority`.
pub fn workflow_reader(authority: &GraphReadAuthority) -> WorkflowHolder<'_> {
    WorkflowHolder {
        tenant_scope: authority
            .carrier()
            .map(|carrier| carrier.tenant_scope())
            .unwrap_or_default(),
        person: authority.actor(),
    }
}

fn seen_rows(core: &GraphCore, sees: impl Fn(&str, &[u8]) -> bool) -> Vec<Row> {
    core.get_nodes_by_label(WORKFLOW_NODE_TYPE, usize::MAX)
        .into_iter()
        .filter(|(id, blob)| sees(id, blob))
        .filter_map(|(_, blob)| medulla_types::msgpack::decode_property_object(&blob).ok())
        .collect()
}

/// The registration `identity` for `reader`, among the rows of `core` that `sees` lets through.
pub fn seen_workflow(
    core: &GraphCore,
    sees: impl Fn(&str, &[u8]) -> bool,
    reader: WorkflowHolder<'_>,
    identity: &WorkflowIdentity,
) -> Result<WorkflowRegistrationEntry, WorkflowRegistryError> {
    let row = |id: &str| {
        core.get_node_properties(id)
            .filter(|blob| sees(id, blob))
            .and_then(|blob| medulla_types::msgpack::decode_property_object(&blob).ok())
    };
    read_registration(row, || seen_rows(core, &sees), reader, identity)
}

/// Every registration of the tenant of `reader` among the rows of `core` that `sees` lets
/// through.
pub fn seen_workflows(
    core: &GraphCore,
    sees: impl Fn(&str, &[u8]) -> bool,
    reader: WorkflowHolder<'_>,
) -> Vec<WorkflowRegistrationEntry> {
    seen_rows(core, sees)
        .iter()
        .filter_map(|row| WorkflowRegistrationEntry::from_node_properties(row, reader.person))
        .filter(|entry| entry.owner_scope == reader.tenant_scope)
        .collect()
}
