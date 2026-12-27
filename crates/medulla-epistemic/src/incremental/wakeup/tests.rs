//! What a commit makes stale, and what it reads for that.

use medulla_graph_core::graph::GraphCore;
use medulla_protocol_types::protocol::Method;
use medulla_types::materialization_status_machine::MaterializationStatus;
use serde_json::json;

use super::*;

fn blob(value: serde_json::Value) -> Vec<u8> {
    rmp_serde::to_vec_named(&value).unwrap()
}

/// A graph and the index that follows its commits.
struct Followed {
    core: GraphCore,
    index: IncrementalReasoningIndex,
    version: u64,
}

impl Followed {
    fn new(core: GraphCore) -> Self {
        let index = IncrementalReasoningIndex::from_graph_view(&core.analysis_snapshot()).unwrap();
        Self {
            core,
            index,
            version: 0,
        }
    }

    /// Apply the wake-up of a commit; answers what became stale and how often the graph was
    /// copied for it.
    fn wake(
        &mut self,
        events: Vec<IncrementalReasoningEvent>,
        rows: Option<&[&str]>,
    ) -> (IncrementalDelta, u64) {
        self.version += 1;
        let position = ProjectionPosition {
            batch_id: format!("batch-{}", self.version),
            ordinal: 0,
            source_graph_version: self.version,
        };
        let wakeup = ReasoningProjectionWakeup::new(events.len(), "b".repeat(64), events).unwrap();
        let rows = rows.map(|ids| {
            ids.iter()
                .map(|id| (id.to_string(), self.core.get_node_properties(id)))
                .collect()
        });
        let copies = self.core.whole_copies();
        let copy = || self.core.analysis_snapshot();
        let derived = || IncrementalReasoningIndex::rows_of(&self.core);
        let source = CommittedSource::new(&copy)
            .with_derived_rows(&derived)
            .with_changed_rows(rows);
        let delta = self.index.apply_wakeup(position, &wakeup, &source).unwrap();
        (delta, self.core.whole_copies() - copies)
    }

    fn commit(&mut self, method: Method) -> (IncrementalDelta, u64) {
        let events = ReasoningProjectionWakeup::events_for_methods(&[method]);
        self.wake(events, None)
    }

    /// The relations and dependencies equal those a reading of the whole graph gives.
    fn assert_equals_a_rebuild(&self, step: &str) {
        let rebuilt =
            IncrementalReasoningIndex::from_graph_view(&self.core.analysis_snapshot()).unwrap();
        let of_its_rows = IncrementalReasoningIndex::from_graph_view(
            &IncrementalReasoningIndex::rows_of(&self.core),
        )
        .unwrap();
        assert_eq!(
            rmp_serde::to_vec_named(&of_its_rows).unwrap(),
            rmp_serde::to_vec_named(&rebuilt).unwrap(),
            "{step}"
        );
        let index = &self.index;
        assert_eq!(index.epistemic_edges, rebuilt.epistemic_edges, "{step}");
        assert_eq!(index.causal_out, rebuilt.causal_out, "{step}");
        assert_eq!(index.conflicts, rebuilt.conflicts, "{step}");
        assert_eq!(index.provenance_edges, rebuilt.provenance_edges, "{step}");
        let named = |index: &IncrementalReasoningIndex| {
            let mut dependencies = index.materialization_deps.clone();
            dependencies.retain(|_, refs| !refs.is_empty());
            dependencies
        };
        assert_eq!(named(index), named(&rebuilt), "{step}");
        assert_eq!(
            index.generator_materializations, rebuilt.generator_materializations,
            "{step}"
        );
    }
}

/// Work items of which one derived node reads `item-0`, and a second one reads the first.
fn work_items() -> Followed {
    let core = GraphCore::new();
    for number in 0..20 {
        core.add_node(
            format!("item-{number}"),
            blob(json!({"node_type": "WorkItem", "status": "ready"})),
        );
    }
    for (id, dependency) in [
        ("summary", "item-0"),
        ("report", "summary"),
        ("other", "fact"),
    ] {
        core.add_node(id.into(), blob(json!({"invalidation_deps": [dependency]})));
    }
    Followed::new(core)
}

const FRESH: Option<MaterializationStatus> = Some(MaterializationStatus::Fresh);
const STALE: Option<MaterializationStatus> = Some(MaterializationStatus::Stale);

// spec: MEDULLA-INCREMENTAL-VIEWS-R018
#[test]
fn a_work_item_that_nothing_reads_makes_nothing_stale_and_copies_nothing() {
    let mut graph = work_items();
    for number in 1..20 {
        let id = format!("item-{number}");
        let (delta, copies) =
            graph.wake(vec![IncrementalReasoningEvent::CommittedRows], Some(&[&id]));
        assert_eq!((delta, copies), (IncrementalDelta::default(), 0), "{id}");
    }
    assert_eq!(graph.index.status_of("summary"), FRESH);
    graph.assert_equals_a_rebuild("after the work items");
}

// spec: MEDULLA-INCREMENTAL-VIEWS-R018
#[test]
fn what_reads_a_work_item_becomes_stale_when_it_changes() {
    let mut graph = work_items();
    let rows = ["item-1", "item-0"];
    let (delta, copies) = graph.wake(vec![IncrementalReasoningEvent::CommittedRows], Some(&rows));
    assert_eq!((delta.newly_stale.len(), copies), (2, 0));
    let status = |id: &str| graph.index.status_of(id);
    assert_eq!(
        [status("summary"), status("report"), status("other")],
        [STALE, STALE, FRESH]
    );
}

// spec: MEDULLA-INCREMENTAL-VIEWS-R018
#[test]
fn a_result_that_names_no_rows_makes_everything_stale() {
    let mut graph = work_items();
    let (delta, copies) = graph.wake(vec![IncrementalReasoningEvent::CommittedRows], None);
    assert_eq!((delta.newly_stale.len(), copies), (3, 0));
}

// spec: MEDULLA-INCREMENTAL-VIEWS-R018
/// Every write of a random sequence leaves the index equal to one read from the whole graph.
#[test]
fn a_random_sequence_leaves_the_index_a_rebuild_gives() {
    const RELATIONS: [&str; 7] = [
        "DEPENDS_ON",
        "SUPPORTS",
        "CAUSES",
        "CONTRADICTS",
        "DERIVED_FROM",
        "GENERATED_BY",
        "part_of",
    ];
    let mut seed = 0x2545_f491_4f6c_dd1d_u64;
    let mut draw = |below: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % below as u64) as usize
    };
    let mut graph = work_items();
    for step in 0..400 {
        let node = |number: usize| format!("node-{number}");
        let (source, target) = (node(draw(8)), node(draw(8)));
        let name = match draw(6) {
            0 => {
                // Dependencies a node declares never coincide with those its edges give it.
                let properties = match draw(2) {
                    0 => blob(json!({"type": "fact"})),
                    _ => blob(json!({"invalidation_deps": [format!("item-{}", draw(20))]})),
                };
                graph.core.add_node(source.clone(), properties.clone());
                graph.commit(Method::AddNode {
                    node_id: source.clone(),
                    properties_msgpack: properties,
                });
                "add node"
            }
            1 => {
                graph.core.remove_node(source.clone());
                graph.commit(Method::RemoveNode {
                    node_id: source.clone(),
                });
                "remove node"
            }
            2 | 3 => {
                let properties = blob(json!({"relationship": RELATIONS[draw(7)]}));
                if source == target
                    || graph
                        .core
                        .add_edge(source.clone(), target.clone(), properties.clone())
                        .is_err()
                {
                    continue;
                }
                graph.commit(Method::AddEdge {
                    source_id: source.clone(),
                    target_id: target.clone(),
                    properties_msgpack: properties,
                });
                "add edge"
            }
            4 => {
                graph.core.remove_edge(source.clone(), target.clone());
                graph.commit(Method::RemoveEdge {
                    source_id: source.clone(),
                    target_id: target.clone(),
                    relationship: None,
                });
                "remove edge"
            }
            _ => {
                let rows = [source.as_str(), "item-3"];
                graph.wake(vec![IncrementalReasoningEvent::CommittedRows], Some(&rows));
                "work item"
            }
        };
        graph.assert_equals_a_rebuild(&format!("step {step}: {name} {source} {target}"));
    }
}
