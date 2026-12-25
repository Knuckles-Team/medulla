//! Physical execution of a [`PlanDag`] (CONCEPT:MEDULLA-KG.query.plan-dag-exec, E5 phase 2) —
//! runs ALONGSIDE the untouched [`crate::exec::execute`] / [`crate::exec::apply`]: this
//! module adds NO new per-op semantics, it only adds a new SCHEDULING shape around the
//! SAME `apply` dispatch every op already runs through.
//!
//! ## Execution model
//!
//! [`execute_dag`] runs every [`PlanNode`] in [`PlanDag::topo_order`] order. A node's
//! input `RowSet` is resolved from its `inputs`:
//!
//!  * **zero inputs** — the node is a SOURCE; it runs over an empty seed, exactly like
//!    index 0 of a linear [`Plan`].
//!  * **one input** — the node runs over that single parent's finished output,
//!    byte-for-byte the linear left-fold [`crate::exec::SerialDriver`] already does.
//!  * **two or more inputs (CONCEPT:MEDULLA-KG.query.dag-multi-branch-join, the new
//!    capability)** — a MULTI-BRANCH JOIN: the parents' outputs are combined via
//!    [`RowSet::intersect_keep_order`], chained left-to-right in `inputs` order, so the
//!    FIRST-listed parent's order is preserved (mirroring the intersect idiom every
//!    existing narrower — `AsOf`, `Reason`, epistemic `EvidenceFor`/`Contradicts` — already
//!    uses to combine a candidate set with a second constraint). The joined `RowSet` then
//!    runs through this node's own `op` via the SAME [`crate::exec::apply`] every op
//!    already dispatches through.
//!
//! `LEFT JOIN` and `ANTI JOIN` (MEDULLA-FEDERATED-QUERY-R758) keep the first parent's rows
//! instead of the intersection: a left join keeps every row and marks which other parents hold it
//! (`present_<name>`), an anti join keeps the rows some other parent lacks and names those
//! parents (`missing`). A node's cell aliases copy source-qualified cells to new columns before
//! its operator runs.
//!
//! For a DEGENERATE chain dag (every [`From<Plan>`] conversion produces one), every node
//! has exactly 0 or 1 inputs, so the join step never fires and [`execute_dag`] is
//! BYTE-IDENTICAL to [`crate::exec::execute`] — the differential oracle
//! (`tests/dag_oracle.rs`) proves this over the whole existing plan-fixture suite.

use crate::exec::{apply, PlanCtx};
use medulla_exec_incremental::dag::{JoinKind, NodeId, PlanDag, PlanNode};
use medulla_exec_incremental::rowset::{RowSet, StageInput};
use std::collections::HashSet;

/// Execute `dag` over `ctx`, returning the `RowSet` of its single sink node
/// (CONCEPT:MEDULLA-KG.query.plan-dag-exec). An empty dag yields an empty `RowSet` (the
/// vacuous plan, matching `Plan::new(vec![])` under `exec::execute`). `Err` on a
/// malformed dag (a cycle, a dangling input reference, or no single sink) or when any
/// node's `op` errors (propagated exactly like `exec::apply`).
///
/// The special case of [`execute_dag_with`] that never overrides a node.
pub fn execute_dag(dag: &PlanDag, ctx: &PlanCtx) -> Result<RowSet, String> {
    execute_dag_with(dag, ctx, |_id, _node, _joined_input, _node_ctx| Ok(None))
}

/// [`execute_dag`], generalized with a per-node OVERRIDE hook (CONCEPT:MEDULLA-KG.query.dag-distributed-exchange,
/// X4) — the seam the cluster-feature-gated cross-shard EXCHANGE operator
/// (`src/raft/exchange.rs`, outside this dep-free crate) needs, added here rather than
/// duplicated there.
///
/// For every node in [`PlanDag::topo_order`], `override_node(id, node, &joined_input,
/// &node_ctx)` runs FIRST, `node_ctx` being the context the node's own work runs under
/// (see "Per-node as-of scoping" below):
///  * `Ok(Some(rows))` supplies the node's OUTPUT directly and SKIPS the local
///    `apply(&node.op, ..)` dispatch entirely — e.g. a branch root whose real work ran
///    on a REMOTE Raft group; `rows` is whatever came back over the wire.
///  * `Ok(None)` falls through to the normal local `apply(&node.op, joined_input,
///    node_ctx)` — byte-for-byte what [`execute_dag`] always does.
///  * `Err(e)` aborts the whole execution, exactly like an `apply` error.
///
/// Crucially, [`join_inputs`] (the multi-branch JOIN) runs IDENTICALLY either way: it
/// only reads `outputs[..]` by node id, oblivious to whether a given entry was computed
/// locally or supplied by the override — so a distributed EXCHANGE's merge is the SAME
/// `RowSet::intersect_keep_order` chain a single-node multi-branch dag already uses,
/// reused rather than reimplemented.
///
/// ## Per-node as-of scoping (MEDULLA-DURABLE-KERNEL-R079, amendment 2026-12-14)
///
/// Each node runs under the as-of pin of ITS OWN branch: the merge of its parents' pins
/// and its own `Op::AsOf` stage (parents in `inputs` order, the later parent or op
/// winning an axis exactly as `AsOfPin::of_ops` folds the ops). A branch's `AS OF`
/// therefore windows that branch and the nodes joined below it — never a sibling branch,
/// and never a node upstream of the stage. A pin the CALLER set on `ctx` still overrides
/// plan-wide (the derivation is skipped then), and the flat pipeline keeps its one
/// plan-wide pin in [`crate::exec::execute`]. The hook receives the same per-node
/// context the fall-through applies, so a traced run (PROFILE/RETURN) answers exactly
/// what the run path answers.
pub fn execute_dag_with<F>(
    dag: &PlanDag,
    ctx: &PlanCtx,
    mut override_node: F,
) -> Result<RowSet, String>
where
    F: FnMut(NodeId, &PlanNode, &StageInput, &PlanCtx) -> Result<Option<RowSet>, String>,
{
    if dag.is_empty() {
        return Ok(RowSet::new());
    }
    let sink = dag.sink()?;
    let order = dag.topo_order()?;
    // Per-node window scoping (MEDULLA-DURABLE-KERNEL-R079, amendment 2026-12-14):
    // each node's pin is the merge of its parents' pins and its own `AS OF` — a
    // branch's window scopes that branch and the nodes joined below it, not the whole
    // plan. A caller-set `PlanCtx` pin still overrides plan-wide: the derivation is
    // skipped entirely then.
    let caller_pin = ctx.as_of_pin;
    let mut pins: Vec<Option<medulla_exec_incremental::exec::AsOfPin>> = vec![None; dag.len()];
    if caller_pin.is_none() {
        for &id in &order {
            let node = &dag.nodes[id];
            let mut pin = medulla_exec_incremental::exec::AsOfPin::default();
            let mut any = false;
            for &parent in &node.inputs {
                if let Some(parent_pin) = pins[parent] {
                    pin.valid = parent_pin.valid.or(pin.valid);
                    pin.tx = parent_pin.tx.or(pin.tx);
                    any = true;
                }
            }
            if let Some(own) =
                medulla_exec_incremental::exec::AsOfPin::of_ops(std::iter::once(&node.op))
            {
                pin.valid = own.valid.or(pin.valid);
                pin.tx = own.tx.or(pin.tx);
                any = true;
            }
            pins[id] = any.then_some(pin);
        }
    }

    let mut outputs: Vec<Option<RowSet>> = vec![None; dag.len()];
    for id in order {
        let node = &dag.nodes[id];
        let input = match join_inputs(node, &outputs)? {
            StageInput::Rows(rows) if !node.aliases.is_empty() => {
                StageInput::Rows(rows.with_cell_aliases(&node.aliases))
            }
            input => input,
        };
        let pinned;
        let node_ctx: &PlanCtx = match pins[id] {
            Some(pin) if Some(pin) != caller_pin => {
                pinned = ctx.clone().with_as_of_pin(Some(pin));
                &pinned
            }
            _ => ctx,
        };
        let out = match override_node(id, node, &input, node_ctx)? {
            Some(rows) => rows,
            None => apply(&node.op, input, node_ctx)?,
        };
        outputs[id] = Some(out);
    }
    outputs[sink]
        .take()
        .ok_or_else(|| format!("dag_exec: sink node {sink} produced no output"))
}

/// Resolve one node's input `RowSet` from its already-computed parents
/// (CONCEPT:MEDULLA-KG.query.dag-multi-branch-join): none ⇒ [`StageInput::NoneYet`] (a source op),
/// one ⇒ that parent's output verbatim, many ⇒ the id-intersection of every parent's
/// output, preserving the FIRST parent's order.
pub(crate) fn join_inputs(
    node: &PlanNode,
    outputs: &[Option<RowSet>],
) -> Result<StageInput, String> {
    let parent = |id: NodeId| -> Result<&RowSet, String> {
        outputs[id]
            .as_ref()
            .ok_or_else(|| format!("dag_exec: node {id} consumed before it was computed"))
    };
    let rows = match node.inputs.as_slice() {
        [] => return Ok(StageInput::NoneYet),
        [only] => parent(*only)?.clone(),
        [first, rest @ ..] if node.join == JoinKind::Inner => {
            let mut acc = parent(*first)?.clone();
            for &id in rest {
                let keep = parent(id)?.id_set();
                acc = acc.intersect_keep_order(&keep);
            }
            acc
        }
        [first, rest @ ..] => {
            let mut sides: Vec<(String, HashSet<&str>)> = Vec::with_capacity(rest.len());
            for (k, &id) in rest.iter().enumerate() {
                let name = node
                    .labels
                    .get(k + 1)
                    .cloned()
                    .unwrap_or_else(|| format!("s{}", k + 1));
                sides.push((name, parent(id)?.id_set()));
            }
            unmatched_join(parent(*first)?.clone(), node.join, &sides)
        }
    };
    Ok(StageInput::Rows(rows))
}

/// `LEFT JOIN` and `ANTI JOIN` (MEDULLA-FEDERATED-QUERY-R758.1, R758.2): the rows of the first
/// parent, the first parent's order and cells kept. `sides` names every other parent with the
/// ids it holds. A left join keeps every row and writes the text column `present_<side>`
/// (`true` or `false`) for each side; an anti join keeps the rows some side lacks and writes
/// the text column `missing`, the names of the sides that lack the row, comma-separated, and
/// for each side the text column `missing_<side>` (`true` or `false`).
fn unmatched_join(first: RowSet, kind: JoinKind, sides: &[(String, HashSet<&str>)]) -> RowSet {
    let lacks = |id: &str| sides.iter().any(|(_, held)| !held.contains(id));
    let ids = first.ids();
    let keep: HashSet<&str> = ids
        .iter()
        .map(String::as_str)
        .filter(|id| kind != JoinKind::Anti || lacks(id))
        .collect();
    let mut out = first.intersect_keep_order(&keep);
    match kind {
        JoinKind::Inner => {}
        JoinKind::Left => {
            for (name, held) in sides {
                out = out.with_text_column(&format!("present_{name}"), |id| {
                    Some(held.contains(id).to_string())
                });
            }
        }
        JoinKind::Anti => {
            out = out.with_text_column("missing", |id| {
                let missing: Vec<&str> = sides
                    .iter()
                    .filter(|(_, held)| !held.contains(id))
                    .map(|(name, _)| name.as_str())
                    .collect();
                Some(missing.join(","))
            });
            for (name, held) in sides {
                out = out.with_text_column(&format!("missing_{name}"), |id| {
                    Some((!held.contains(id)).to_string())
                });
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use medulla_exec_incremental::dag::PlanNode;
    use medulla_graph_core::graph::GraphCore;
    use medulla_query_types::wire::{Op, Plan, TimeAxis};
    use medulla_semantic_index::semantic::SemanticStore;
    use serde_json::json;

    fn blob(v: serde_json::Value) -> Vec<u8> {
        rmp_serde::to_vec_named(&v).unwrap()
    }

    fn fixture() -> (medulla_graph_core::graph::GraphView, SemanticStore) {
        let core = GraphCore::new();
        for (id, ty) in [("a", "Doc"), ("b", "Doc"), ("c", "Tool")] {
            core.add_node(id.into(), blob(json!({ "type": ty })));
        }
        (core.analysis_snapshot(), SemanticStore::new())
    }

    /// A degenerate (linear) dag executes IDENTICALLY to `exec::execute` over the same
    /// `Plan` — the zero-behavior-change proof at unit-test grain (the integration
    /// `tests/dag_oracle.rs` proves this broadly over the fixture suite).
    #[test]
    fn linear_dag_matches_exec_execute() {
        let (view, semantic) = fixture();
        let ctx = PlanCtx::new(&view, &semantic);
        let plan = Plan::new(vec![
            Op::Scan {
                label: "Doc".into(),
            },
            Op::Limit { k: 1 },
        ]);
        let via_exec = crate::exec::execute(&plan, &ctx).unwrap();
        let dag = PlanDag::from(plan);
        let via_dag = execute_dag(&dag, &ctx).unwrap();
        assert_eq!(via_exec, via_dag);
    }

    /// A genuine multi-branch join: two independent label scans intersected — only the
    /// id present in BOTH parents' output survives. `a`/`b` are `Doc`, `c` is `Tool`, so
    /// scanning `Doc` and scanning "every node" (an unfiltered `AsOf` source) and
    /// joining them keeps exactly `{a,b}`.
    #[test]
    fn multi_branch_join_intersects_parent_outputs() {
        let (view, semantic) = fixture();
        let ctx = PlanCtx::new(&view, &semantic);
        let dag = PlanDag::new(vec![
            PlanNode::new(
                Op::Scan {
                    label: "Doc".into(),
                },
                vec![],
            ),
            PlanNode::new(
                Op::Scan {
                    label: "Tool".into(),
                },
                vec![],
            ),
            // Join node 0 (Doc) with node 1 (Tool) — disjoint sets, so the join is empty.
            PlanNode::new(Op::Limit { k: 10 }, vec![0, 1]),
        ]);
        let out = execute_dag(&dag, &ctx).unwrap();
        assert!(out.is_empty(), "Doc ∩ Tool must be empty");
    }

    /// [`execute_dag_with`]'s override hook: substituting a branch's output (as if it
    /// had been fetched from a REMOTE Raft group, X4's shape) still lets the
    /// UNMODIFIED `join_inputs` merge do the right thing — the join sees only
    /// `outputs[..]`, not where they came from. Node 1 (`Tool`) is overridden to
    /// return `{b}` instead of running its real `Scan` locally (which would yield
    /// `{c}`), so joining it with node 0's real `Doc` scan (`{a,b}`) keeps `{b}` — the
    /// value only reachable through the override, proving it actually took effect.
    #[test]
    fn execute_dag_with_override_feeds_the_same_join_inputs_merge() {
        let (view, semantic) = fixture();
        let ctx = PlanCtx::new(&view, &semantic);
        let dag = PlanDag::new(vec![
            PlanNode::new(
                Op::Scan {
                    label: "Doc".into(),
                },
                vec![],
            ),
            PlanNode::new(
                Op::Scan {
                    label: "Tool".into(),
                },
                vec![],
            ),
            PlanNode::new(Op::Limit { k: 10 }, vec![0, 1]),
        ]);
        let out = execute_dag_with(&dag, &ctx, |id, _node, _joined, _node_ctx| {
            if id == 1 {
                Ok(Some(RowSet::from_ids(["b".to_string()])))
            } else {
                Ok(None)
            }
        })
        .unwrap();
        assert_eq!(out.ids(), vec!["b".to_string()]);
    }

    /// MEDULLA-DURABLE-KERNEL-R079 (amendment 2026-12-14): a branch's `AS OF` windows
    /// THAT branch and the nodes joined below it — never a sibling branch. The fixture
    /// edge `d1 -[CITES]-> d2` carries `valid_from: 300`, so a pin at ts=150 rejects
    /// it; the traverse leg (#2, no `AS OF` of its own) follows the edge anyway, while
    /// the traverse BELOW the windowed branch (#4 in the second dag) rejects it. The
    /// hook sees the same per-node context the fall-through applies — the traced
    /// (PROFILE/RETURN) run answers exactly what the run path answers.
    #[test]
    fn as_of_scopes_its_own_branch_and_joins_below() {
        let core = GraphCore::new();
        core.add_node("d1".into(), blob(json!({ "type": "Doc" })));
        core.add_node("d2".into(), blob(json!({ "type": "Doc" })));
        core.add_edge(
            "d1".into(),
            "d2".into(),
            blob(json!({ "relationship": "CITES", "valid_from": 300 })),
        )
        .expect("the CITES edge is added");
        let (view, semantic) = (core.analysis_snapshot(), SemanticStore::new());
        let ctx = PlanCtx::new(&view, &semantic);
        let pin = medulla_exec_incremental::exec::AsOfPin {
            valid: Some(150),
            tx: None,
        };

        // The sibling traverse (#2) is NOT windowed by the other branch's `AS OF`
        // (#1): it follows the edge, and the join keeps `d2`.
        let dag = PlanDag::new(vec![
            PlanNode::new(
                Op::Scan {
                    label: "Doc".into(),
                },
                vec![],
            ),
            PlanNode::new(
                Op::AsOf {
                    ts: 150.0,
                    axis: TimeAxis::Valid,
                },
                vec![0],
            ),
            PlanNode::new(
                Op::Traverse {
                    rel: "CITES".into(),
                    min: 1,
                    max: 1,
                },
                vec![0],
            ),
            PlanNode::new(Op::Limit { k: 10 }, vec![1, 2]),
        ]);
        let out = execute_dag(&dag, &ctx).unwrap();
        assert_eq!(out.ids(), vec!["d2".to_string()]);

        // A traverse BELOW the windowed branch inherits its pin and rejects the edge.
        let below = PlanDag::new(vec![
            PlanNode::new(
                Op::Scan {
                    label: "Doc".into(),
                },
                vec![],
            ),
            PlanNode::new(
                Op::AsOf {
                    ts: 150.0,
                    axis: TimeAxis::Valid,
                },
                vec![0],
            ),
            PlanNode::new(
                Op::Traverse {
                    rel: "CITES".into(),
                    min: 1,
                    max: 1,
                },
                vec![1],
            ),
            PlanNode::new(Op::Limit { k: 10 }, vec![2]),
        ]);
        let out = execute_dag(&below, &ctx).unwrap();
        assert!(out.is_empty(), "the node below the window IS windowed");

        // The hook receives the per-node context: the windowed branch and the join
        // below it run under the pin, the sibling branch without one.
        let mut seen: Vec<Option<medulla_exec_incremental::exec::AsOfPin>> = vec![None; dag.len()];
        execute_dag_with(&dag, &ctx, |id, _node, _joined, node_ctx| {
            seen[id] = node_ctx.as_of_pin;
            Ok(None)
        })
        .unwrap();
        assert_eq!(seen[1], Some(pin));
        assert_eq!(seen[2], None);
        assert_eq!(seen[3], Some(pin));
    }

    fn side(ids: &[&str]) -> RowSet {
        RowSet::from_ids(ids.iter().map(|id| id.to_string()))
    }

    fn joined(kind: JoinKind, parents: Vec<RowSet>, labels: &[&str]) -> RowSet {
        let outputs: Vec<Option<RowSet>> = parents.into_iter().map(Some).collect();
        let mut node = PlanNode::new(Op::Limit { k: 100 }, (0..outputs.len()).collect());
        node.join = kind;
        node.labels = labels.iter().map(|label| label.to_string()).collect();
        join_inputs(&node, &outputs).unwrap().into_rows()
    }

    // spec: MEDULLA-FEDERATED-QUERY-R758.1
    #[test]
    fn a_left_join_keeps_every_row_and_marks_each_side() {
        let out = joined(
            JoinKind::Left,
            vec![side(&["a", "b", "c"]), side(&["a", "b"]), side(&["a"])],
            &["s0", "s1", "s2"],
        );
        assert_eq!(out.ids(), vec!["a", "b", "c"]);
        assert_eq!(out.text("a", "present_s1"), Some("true"));
        assert_eq!(out.text("c", "present_s1"), Some("false"));
        assert_eq!(out.text("a", "present_s2"), Some("true"));
        assert_eq!(out.text("b", "present_s2"), Some("false"));
        assert_eq!(
            out.text("a", "present_s0"),
            None,
            "the first side is not marked"
        );
    }

    // spec: MEDULLA-FEDERATED-QUERY-R758.2
    #[test]
    fn an_anti_join_keeps_the_rows_a_side_lacks_and_names_the_side() {
        let out = joined(
            JoinKind::Anti,
            vec![side(&["a", "b", "c"]), side(&["a", "b"]), side(&["a"])],
            &["s0", "s1", "s2"],
        );
        assert_eq!(
            out.ids(),
            vec!["b", "c"],
            "a row every side holds is not kept"
        );
        assert_eq!(out.text("b", "missing"), Some("s2"));
        assert_eq!(out.text("c", "missing"), Some("s1,s2"));
        assert_eq!(out.text("a", "missing"), None);
        assert_eq!(out.text("b", "missing_s1"), Some("false"));
        assert_eq!(out.text("b", "missing_s2"), Some("true"));
        assert_eq!(out.text("c", "missing_s1"), Some("true"));
    }

    // spec: MEDULLA-FEDERATED-QUERY-R758.1
    #[test]
    fn an_unlabelled_side_is_named_by_its_position() {
        let out = joined(JoinKind::Left, vec![side(&["a"]), side(&["b"])], &[]);
        assert_eq!(out.text("a", "present_s1"), Some("false"));
    }

    // spec: MEDULLA-FEDERATED-QUERY-R758.3
    #[test]
    fn a_cell_alias_copies_the_qualified_cell_and_leaves_a_row_without_it_bare() {
        let rows = side(&["a", "b"]).with_texts(std::collections::BTreeMap::from([(
            "a".to_string(),
            std::collections::BTreeMap::from([("gitlab.head".to_string(), "c0ffee1".to_string())]),
        )]));
        let out = rows.with_cell_aliases(&[("gitlab.head".to_string(), "gitlabHead".to_string())]);
        assert_eq!(out.text("a", "gitlabHead"), Some("c0ffee1"));
        assert_eq!(
            out.text("a", "gitlab.head"),
            Some("c0ffee1"),
            "the qualified cell stays"
        );
        assert_eq!(out.text("b", "gitlabHead"), None);
    }
    #[test]
    fn empty_dag_yields_empty_rowset() {
        let (view, semantic) = fixture();
        let ctx = PlanCtx::new(&view, &semantic);
        let dag = PlanDag::new(Vec::new());
        assert!(execute_dag(&dag, &ctx).unwrap().is_empty());
    }

    #[test]
    fn malformed_dag_errors_cleanly() {
        let (view, semantic) = fixture();
        let ctx = PlanCtx::new(&view, &semantic);
        // Two candidate sinks — a plan must have exactly one output.
        let dag = PlanDag::new(vec![
            PlanNode::new(
                Op::Scan {
                    label: "Doc".into(),
                },
                vec![],
            ),
            PlanNode::new(
                Op::Scan {
                    label: "Tool".into(),
                },
                vec![],
            ),
        ]);
        assert!(execute_dag(&dag, &ctx).is_err());
    }
}
