//! spec: MEDULLA-IDENTITY-R764.1
//!
//! The Rust-side binding test of the tenant-isolation model
//! (`formal/models/identity_isolation.lean`, generated cells in
//! `formal/models/identity_cases.lean`, facts in `formal/identity-manifest.json`).
//!
//! Every committed isolation cell is replayed through the REAL tenancy rules
//! (`TenantTree`, `accessible_graphs`, `secured_read` in tenancy.rs): a
//! changed read rule, a changed cell, or a table that no longer matches the
//! generator fails here. The refusal codes the model relies on (parent cycle,
//! self parent, invalid identifier) are re-checked against the real
//! `TenancyError::code()` values, and the tenancy interface constants
//! (`COMMONS_GRAPH`, the tenant graph prefix) against the manifest.
//!
//! The write cells stay model-only: tenancy.rs owns the read side, and the
//! write rule (a node lands in the writer's own graph) has no engine
//! counterpart in this crate — the manifest and REPORT disclose that.
//!
//! These tests need cargo. This host's cargo guard blocks cargo, so they are
//! written here and run wherever cargo is available; they are NOT a silent
//! skip — the Python bound tests
//! (`tests/formal/test_tenant_non_interference.py`) bind the generator, the
//! cells and the drift gate here.

use std::collections::BTreeSet;

use medulla_identity_core_types_relations::tenancy::{
    secured_read, tenant_graph, ActorId, Marking, SecuredNode, TenantId, TenantParent, TenantTree,
    COMMONS_GRAPH,
};

/// The committed generator manifest — the same bytes the drift gate checks.
fn manifest() -> serde_json::Value {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../formal/identity-manifest.json"
    );
    let text = std::fs::read_to_string(path).expect("read formal/identity-manifest.json");
    serde_json::from_str(&text).expect("parse formal/identity-manifest.json")
}

fn tenant_id(value: &str) -> TenantId {
    TenantId::new(value).unwrap_or_else(|err| panic!("tenant '{value}': {}", err.code()))
}

fn actor_id(value: &str) -> ActorId {
    ActorId::new(value).unwrap_or_else(|err| panic!("actor '{value}': {}", err.code()))
}

fn marking(value: &str) -> Marking {
    Marking::new(value).unwrap_or_else(|err| panic!("marking '{value}': {}", err.code()))
}

/// Rebuild the tree one committed cell describes: the parent links, then the
/// sharing set (private until shared).
fn tree_for(cell: &serde_json::Value) -> TenantTree {
    let mut tree = TenantTree::default();
    let links = cell["links"].as_array().expect("cell links");
    for link in links {
        let pair = link.as_array().expect("link is a [tenant, parent] pair");
        let parent = TenantParent::new(
            pair[0].as_str().expect("link tenant"),
            pair[1].as_str().expect("link parent"),
        )
        .unwrap_or_else(|err| panic!("cell {}: {}", cell["name"], err.code()));
        tree.link(parent)
            .unwrap_or_else(|err| panic!("cell {}: {}", cell["name"], err.code()));
    }
    let shared = cell["shared"].as_array().expect("cell shared");
    for tenant in shared {
        tree.share(tenant_id(tenant.as_str().expect("shared tenant")));
    }
    tree
}

/// The differential replay: every committed cell through the real read rule.
#[test]
fn isolation_cells_replay_through_the_real_read_rule() {
    let manifest = manifest();
    assert_eq!(manifest["row"].as_str(), Some("MEDULLA-IDENTITY-R764"));
    let cells = manifest["isolation_cells"]
        .as_array()
        .expect("isolation cells");
    assert!(!cells.is_empty(), "the committed cell set is empty");
    for cell in cells {
        let name = cell["name"].as_str().expect("cell name");
        let tree = tree_for(cell);
        let reader = tenant_id(cell["reader"].as_str().expect("cell reader"));
        let accessible = tree.accessible_graphs(&reader);
        let held: BTreeSet<Marking> = cell["held"]
            .as_array()
            .expect("cell held")
            .iter()
            .map(|m| marking(m.as_str().expect("held marking")))
            .collect();
        let store = cell["store"].as_array().expect("cell store");
        let nodes: Vec<SecuredNode> = store
            .iter()
            .map(|node| SecuredNode {
                id: node["id"].as_str().expect("node id").to_owned(),
                graph: node["graph"].as_str().expect("node graph").to_owned(),
                marking: node["marking"].as_str().map(marking),
            })
            .collect();
        let (visible, audit) = secured_read(&actor_id(name), &accessible, &held, &nodes);
        let visible_ids: Vec<&str> = visible.iter().map(|node| node.id.as_str()).collect();
        let expected: Vec<&str> = cell["expected_visible"]
            .as_array()
            .expect("expected visible")
            .iter()
            .map(|id| id.as_str().expect("expected id"))
            .collect();
        assert_eq!(
            visible_ids, expected,
            "cell {name}: the real secured read disagrees with the committed cell"
        );
        assert_eq!(audit.count, expected.len(), "cell {name}: audit count");
        // The non-interference property, cell by cell: nothing outside the
        // reader's accessible graphs is visible.
        for node in visible {
            assert!(
                accessible.graphs.contains(&node.graph),
                "cell {name}: node {} visible outside the accessible graphs",
                node.id
            );
        }
    }
}

/// One tenant cannot see another: with no sharing, tenant A's reader sees
/// only A's graph and the commons — never B's node. Sharing an ancestor is
/// the only way a foreign graph becomes readable, and the ancestor must be
/// declared shared.
#[test]
fn one_tenant_cannot_see_another_tenant() {
    let mut tree = TenantTree::default();
    let alpha = tenant_id("alpha");
    let beta = tenant_id("beta");
    let beta_node = SecuredNode {
        id: "beta-secret".to_owned(),
        graph: tenant_graph(&beta),
        marking: None,
    };
    let alpha_node = SecuredNode {
        id: "alpha-own".to_owned(),
        graph: tenant_graph(&alpha),
        marking: None,
    };
    let store = [alpha_node.clone(), beta_node.clone()];
    let held: BTreeSet<Marking> = BTreeSet::new();

    let accessible = tree.accessible_graphs(&alpha);
    let (visible, _) = secured_read(&actor_id("alpha"), &accessible, &held, &store);
    let ids: Vec<&str> = visible.iter().map(|node| node.id.as_str()).collect();
    assert_eq!(ids, ["alpha-own"], "unshared tenant leaked a foreign node");

    // An unshared parent link still does not leak: the link alone is private.
    tree.link(TenantParent::new("alpha", "root").expect("link"))
        .expect("link accepted");
    tree.share(beta);
    let accessible = tree.accessible_graphs(&alpha);
    let (visible, _) = secured_read(&actor_id("alpha"), &accessible, &held, &store);
    let ids: Vec<&str> = visible.iter().map(|node| node.id.as_str()).collect();
    assert_eq!(
        ids,
        ["alpha-own"],
        "an unrelated sharing leaked a foreign node"
    );

    // Sharing the ancestor makes the ancestor's graph readable — nearest
    // first, then the commons — and never the unrelated tenant's.
    tree.share(tenant_id("root"));
    let root_node = SecuredNode {
        id: "root-shared".to_owned(),
        graph: tenant_graph(&tenant_id("root")),
        marking: None,
    };
    let store = [alpha_node, beta_node, root_node];
    let accessible = tree.accessible_graphs(&alpha);
    let (visible, _) = secured_read(&actor_id("alpha"), &accessible, &held, &store);
    let ids: Vec<&str> = visible.iter().map(|node| node.id.as_str()).collect();
    assert_eq!(
        ids,
        ["alpha-own", "root-shared"],
        "the shared-ancestor read changed shape"
    );
}

/// The refusal codes the model's cycle handling relies on, re-checked against
/// the real tenancy rules.
#[test]
fn cycle_and_identifier_refusals_match_the_manifest() {
    let manifest = manifest();
    let refusals = manifest["tenancy_refusals"]
        .as_array()
        .expect("tenancy refusals");
    assert!(!refusals.is_empty());
    for refusal in refusals {
        let case = refusal["case"].as_str().expect("refusal case");
        let expected_code = refusal["code"].as_str().expect("refusal code");
        let actual = match case {
            "self-parent" => TenantParent::new("acme", "acme")
                .expect_err("a self parent must refuse")
                .code(),
            "cycle-link" => {
                let mut tree = TenantTree::default();
                tree.link(TenantParent::new("alpha", "root").expect("first link"))
                    .expect("first link accepted");
                tree.link(TenantParent::new("root", "alpha").expect("second link"))
                    .expect_err("a closing link must refuse")
                    .code()
            }
            "invalid-identifier" => TenantId::new("")
                .expect_err("an empty identifier must refuse")
                .code(),
            other => panic!("unknown refusal case '{other}'"),
        };
        assert_eq!(actual, expected_code, "refusal case {case}");
    }
}

/// The tenancy interface constants: the manifest pins the commons graph name
/// and the tenant graph prefix the real source uses.
#[test]
fn tenancy_interface_constants_match_the_manifest() {
    let manifest = manifest();
    let interface = &manifest["tenancy_interface"];
    assert_eq!(
        interface["commons_graph"].as_str(),
        Some(COMMONS_GRAPH),
        "the commons graph name drifted from tenancy.rs"
    );
    let prefix = interface["tenant_graph_prefix"]
        .as_str()
        .expect("tenant graph prefix");
    assert_eq!(
        tenant_graph(&tenant_id("acme")),
        format!("{prefix}acme"),
        "the tenant graph prefix drifted from tenancy.rs"
    );
}
