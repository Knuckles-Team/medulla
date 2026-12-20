//! Lean 4 graph model (MEDULLA-REPO-INGEST-R012.2): declarations are typed
//! nodes and proof terms are references, never text.
//!
//! Proves the four obligations of the row on the public
//! `index_repository` verdict+resolution path (the same path the served
//! `IndexRepository` rides):
//!
//!   * the theorem-vs-definition distinction is ONE property filter on
//!     `kind_detail` — never a language-scoped query special case, never a
//!     parallel Lean-only vocabulary;
//!   * a proof-bearing declaration carries `proof_digest` (lowercase-hex
//!     SHA-256 of the proof-term bytes) plus `proof_span`, and the span
//!     re-hashes to the digest out of the indexed file bytes — the reference
//!     points into the same corpus, never a copy;
//!   * no node or edge property ever holds proof-term text (the
//!     MEDULLA-REPO-INGEST-R002.1.5 discipline);
//!   * an import of an in-batch module binds to the file node, and an import
//!     of an absent module records the existing unresolved-import marker.
#![cfg(feature = "ast-extended")]

use medulla_compute::parser::resolve::index_repository;
use sha2::{Digest, Sha256};

/// A distinctive tactic name: it appears in NO declaration name, module path
/// or property of this fixture, so any property value carrying it is proof
/// text leaking into the graph.
const SECRET_TACTIC: &str = "ZebraProofTactic";

const BASIC: &str = "theorem base_thm : 0 = 0 := by\n  simp\n";

const MAIN: &str = "import Legal.Basic
import Missing.Mod

def threshold : Nat := 42

theorem main_thm : threshold = 42 := by\n  ZebraProofTactic threshold
";

/// The fixture batch, in the `(path, bytes)` shape `index_repository` takes.
fn files() -> Vec<(String, Vec<u8>)> {
    vec![
        ("Legal/Basic.lean".to_string(), BASIC.as_bytes().to_vec()),
        ("Main.lean".to_string(), MAIN.as_bytes().to_vec()),
    ]
}

fn symbol_nodes(
    indexed: &medulla_ingestion_types::ingestion_wire::IndexResult,
) -> Vec<&medulla_ingestion_types::ingestion_wire::ExtractedNode> {
    indexed
        .nodes
        .iter()
        .filter(|n| n.node_type == "SYMBOL")
        .collect()
}

fn kind_detail(node: &medulla_ingestion_types::ingestion_wire::ExtractedNode) -> &str {
    node.properties
        .get("kind_detail")
        .map(String::as_str)
        .unwrap_or("")
}

// spec: MEDULLA-REPO-INGEST-R012.2
#[test]
fn theorem_and_definition_are_one_filter_apart() {
    let batch = files();
    let indexed = index_repository(&batch);
    let symbols = symbol_nodes(&indexed);
    assert!(!symbols.is_empty(), "the fixture extracts no symbols");

    // ── One filter apart ───────────────────────────────────────────────────
    // The whole distinction is this one predicate over `kind_detail`; no
    // language check, no Lean-only node type.
    let is_theorem = |n: &&medulla_ingestion_types::ingestion_wire::ExtractedNode| {
        matches!(kind_detail(n), "theorem" | "lemma" | "example")
    };
    let is_definition = |n: &&medulla_ingestion_types::ingestion_wire::ExtractedNode| {
        matches!(kind_detail(n), "def" | "abbrev")
    };
    let theorems: Vec<_> = symbols.iter().filter(|n| is_theorem(n)).collect();
    let definitions: Vec<_> = symbols.iter().filter(|n| is_definition(n)).collect();
    assert_eq!(
        theorems
            .iter()
            .map(|n| n.properties["name"].as_str())
            .collect::<Vec<_>>(),
        vec!["base_thm", "main_thm"],
        "the theorem filter must find exactly the two theorem declarations"
    );
    assert_eq!(
        definitions
            .iter()
            .map(|n| n.properties["name"].as_str())
            .collect::<Vec<_>>(),
        vec!["threshold"],
        "the definition filter must find exactly the def declaration"
    );
    // The two filters are disjoint over the same node set: one property,
    // two answers, no second vocabulary — no node is answered by both.
    let theorem_ids: Vec<&str> = theorems.iter().map(|n| n.node_id.as_str()).collect();
    for d in &definitions {
        assert!(
            !theorem_ids.contains(&d.node_id.as_str()),
            "{} is answered by both filters",
            d.node_id
        );
    }

    // ── Proof references: digest + span, never text ─────────────────────────
    let bytes_of = |path: &str| -> &[u8] {
        batch
            .iter()
            .find(|(p, _)| p == path)
            .map(|(_, b)| b.as_slice())
            .unwrap_or_else(|| panic!("no fixture file {path}"))
    };
    let mut proof_bearers = 0;
    for node in &theorems {
        let props = &node.properties;
        let digest = props
            .get("proof_digest")
            .unwrap_or_else(|| panic!("{} carries no proof_digest", props["name"]));
        let span = props
            .get("proof_span")
            .unwrap_or_else(|| panic!("{} carries no proof_span", props["name"]))
            .clone();
        proof_bearers += 1;
        // Lowercase hex SHA-256: 64 chars, no separators.
        assert_eq!(digest.len(), 64, "{digest}");
        assert!(
            digest
                .chars()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()),
            "{digest} is not lowercase hex"
        );
        // The span re-hashes to the digest out of the INDEXED file bytes:
        // the reference points into the same corpus, never a copy.
        let (start, end) = span
            .split_once('-')
            .unwrap_or_else(|| panic!("span {span}"));
        let start: usize = start.parse().unwrap();
        let end: usize = end.parse().unwrap();
        assert!(start < end, "empty span {span}");
        let file = bytes_of(&props["file_path"]);
        assert!(end <= file.len(), "span {span} escapes the file");
        let mut hasher = Sha256::new();
        hasher.update(&file[start..end]);
        assert_eq!(
            format!("{:x}", hasher.finalize()),
            *digest,
            "{}'s span does not re-hash to its digest",
            props["name"]
        );
    }
    assert_eq!(proof_bearers, 2, "both theorem declarations carry proofs");

    // No node or edge property holds proof text: the fixture's distinctive
    // tactic name appears in no property value anywhere in the result.
    for node in &indexed.nodes {
        for (key, value) in &node.properties {
            assert!(
                !value.contains(SECRET_TACTIC),
                "proof text leaked into {key:?} of {} (node {}/{})",
                node.properties
                    .get("name")
                    .map(String::as_str)
                    .unwrap_or("?"),
                node.node_type,
                node.node_id
            );
        }
    }
    for edge in &indexed.edges {
        for (key, value) in &edge.properties {
            assert!(
                !value.contains(SECRET_TACTIC),
                "proof text leaked into {key:?} of the {} edge {} -> {}",
                edge.edge_type,
                edge.source,
                edge.target
            );
        }
    }

    // ── Imports: bind in-batch, mark the absent ─────────────────────────────
    let bound = indexed
        .edges
        .iter()
        .find(|e| {
            e.edge_type == "depends_on"
                && e.source == "file:Main.lean"
                && e.target == "file:Legal/Basic.lean"
        })
        .unwrap_or_else(|| {
            panic!(
                "the in-batch import bound no file node: {:?}",
                indexed.edges
            )
        });
    assert_eq!(
        bound.properties.get("module").map(String::as_str),
        Some("Legal.Basic"),
        "the edge carries the module string as extracted"
    );
    assert_eq!(indexed.imports_resolved, 1);
    assert_eq!(indexed.imports_unresolved, 1);

    // The absent module records the existing unresolved-import marker on the
    // importer's file node — the marker every other language's resolver
    // already writes, no Lean-specific shape.
    let main_file = indexed
        .nodes
        .iter()
        .find(|n| n.node_id == "file:Main.lean")
        .expect("every file is a node of its own");
    assert_eq!(
        main_file
            .properties
            .get("unresolved_imports")
            .map(String::as_str),
        Some("Missing.Mod"),
        "the unresolved marker must name the absent module"
    );
    // The bound file carries no marker.
    let basic_file = indexed
        .nodes
        .iter()
        .find(|n| n.node_id == "file:Legal/Basic.lean")
        .expect("every file is a node of its own");
    assert!(!basic_file.properties.contains_key("unresolved_imports"));
}
