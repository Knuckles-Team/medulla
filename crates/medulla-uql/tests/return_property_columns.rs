//! `RETURN` over a node-scan pipeline (MEDULLA-TYPED-PACKS-R802.8): when the pipeline
//! opens with `MATCH`, a bare name is a node-property column of the answer rows; in any
//! other pipeline `RETURN` still names score channels only.

use medulla_exec::exec::execute;
use medulla_exec_incremental::budget::Budget;
use medulla_exec_incremental::exec::PlanCtx;
use medulla_exec_incremental::policy_mask::{MaskMethod, MaskPolicy, PolicySet};
use medulla_exec_incremental::rowset::{Cell, RowSet};
use medulla_graph_core::graph::GraphCore;
use medulla_semantic_index::semantic::SemanticStore;
use serde_json::json;

fn blob(value: serde_json::Value) -> Vec<u8> {
    rmp_serde::to_vec_named(&value).unwrap()
}

fn run(core: &GraphCore, text: &str) -> Result<RowSet, String> {
    let plan = medulla_uql::parse(text).map_err(|error| error.to_string())?;
    let view = core.analysis_snapshot();
    let semantic = SemanticStore::new();
    let ctx = PlanCtx::new(&view, &semantic).with_budget(Budget::default());
    execute(&plan, &ctx)
}

// proves R802.8: the seeded catalog.critical_gaps text parses over a MATCH pipeline and
// its rows carry the named node-property columns.
// spec: MEDULLA-TYPED-PACKS-R802.8
#[test]
fn critical_gaps_text_parses_and_rows_carry_property_columns() {
    let core = GraphCore::new();
    core.add_node(
        "e1".into(),
        blob(json!({
            "type": "CriticalElement",
            "element": "asset:1",
            "gaps": "owner,quality_rule",
            "marked_by": "steward:1",
        })),
    );
    core.add_node(
        "e2".into(),
        blob(json!({
            "type": "CriticalElement",
            "element": "asset:2",
            "gaps": "",
            "marked_by": "steward:2",
        })),
    );
    let text = "MATCH (:CriticalElement) WHERE gaps != '' \
        |> ORDER BY element \
        |> RETURN element, gaps, marked_by";
    let rows = run(&core, text).unwrap();
    let ids: Vec<&str> = rows.rows().iter().map(|row| row.id.as_str()).collect();
    assert_eq!(ids, vec!["e1"]);
    assert_eq!(
        rows.cell("e1", "element"),
        Some(&Cell::Text("asset:1".to_string()))
    );
    assert_eq!(
        rows.cell("e1", "gaps"),
        Some(&Cell::Text("owner,quality_rule".to_string()))
    );
    assert_eq!(
        rows.cell("e1", "marked_by"),
        Some(&Cell::Text("steward:1".to_string()))
    );
}

// proves R802.8: RETURN outside a MATCH-headed pipeline still refuses a bare name.
// spec: MEDULLA-TYPED-PACKS-R802.8
#[test]
fn return_outside_a_match_pipeline_still_refuses_bare_names() {
    let error = medulla_uql::parse("USAGE QUERIES |> RETURN zzz").unwrap_err();
    assert!(
        error.to_string().contains("not a score channel"),
        "unexpected refusal: {error}"
    );
}

fn masked_set(exempt: &[&str]) -> PolicySet {
    PolicySet {
        masks: vec![MaskPolicy {
            tag: "gaps".to_string(),
            principals_exempt: exempt.iter().map(|p| (*p).to_string()).collect(),
            method: MaskMethod::Hash,
        }],
        ..PolicySet::default()
    }
}

// proves R737.1: a property column the caller's column mask covers is a null cell, never its
// value; a principal the mask exempts reads the value.
// spec: MEDULLA-FEDERATED-QUERY-R737.1
#[test]
fn a_masked_property_column_is_a_null_cell_and_an_exempt_principal_reads_it() {
    let core = GraphCore::new();
    core.add_node(
        "e1".into(),
        blob(json!({"type": "CriticalElement", "element": "asset:1", "gaps": "owner"})),
    );
    let plan = medulla_uql::parse("MATCH (:CriticalElement) |> RETURN element, gaps").unwrap();
    let view = core.analysis_snapshot();
    let semantic = SemanticStore::new();

    let set = masked_set(&["steward:1"]);
    let ctx = PlanCtx::new(&view, &semantic)
        .with_budget(Budget::default())
        .with_policies(&set)
        .with_principal("reader:1");
    let masked = execute(&plan, &ctx).unwrap();
    assert_eq!(
        masked.cell("e1", "element"),
        Some(&Cell::Text("asset:1".to_string()))
    );
    assert_eq!(masked.cell("e1", "gaps"), None);
    assert_eq!(masked.cell("e1", "SHA256(gaps)"), None);

    let ctx = PlanCtx::new(&view, &semantic)
        .with_budget(Budget::default())
        .with_policies(&set)
        .with_principal("steward:1");
    let exempt = execute(&plan, &ctx).unwrap();
    assert_eq!(
        exempt.cell("e1", "gaps"),
        Some(&Cell::Text("owner".to_string()))
    );
}
