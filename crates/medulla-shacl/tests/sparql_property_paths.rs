//! Property paths and EXISTS in `sh:sparql` constraints, evaluated over the data graph.

use medulla_shacl::{validate_turtle, ValidationReport};

const PREFIXES: &str = "@prefix : <http://example.org/o#> .\n\
    @prefix sh: <http://www.w3.org/ns/shacl#> .\n\
    @prefix ex: <http://example.org/d/> .\n";

fn report(select: &str, facts: &str) -> ValidationReport {
    let shapes = format!(
        "{PREFIXES}:PrefixDecl sh:declare [ sh:prefix \"\" ; sh:namespace \"http://example.org/o#\" ] .\n\
         :Shape a sh:NodeShape ; sh:targetClass :Node ; sh:sparql [\n\
           sh:message \"violated\" ; sh:prefixes :PrefixDecl ;\n\
           sh:select \"\"\"{select}\"\"\" ] .\n"
    );
    validate_turtle(&shapes, &format!("{PREFIXES}{facts}")).expect("validates")
}

fn violators(report: &ValidationReport) -> usize {
    report.results.len()
}

// spec: MEDULLA-ORCH-VOCAB-R014.6
#[test]
fn one_or_more_finds_a_cycle_and_ignores_a_chain() {
    let select = "SELECT $this WHERE { $this :next+ $this }";
    let cycle = report(
        select,
        "ex:a a :Node ; :next ex:b . ex:b a :Node ; :next ex:c . ex:c a :Node ; :next ex:a .",
    );
    assert_eq!(violators(&cycle), 3, "{:?}", cycle.results);
    let chain = report(
        select,
        "ex:a a :Node ; :next ex:b . ex:b a :Node ; :next ex:c . ex:c a :Node .",
    );
    assert!(chain.conforms, "{:?}", chain.results);
    let self_loop = report(select, "ex:a a :Node ; :next ex:a .");
    assert_eq!(violators(&self_loop), 1);
}

// spec: MEDULLA-ORCH-VOCAB-R014.6
#[test]
fn sequence_inverse_alternative_and_zero_or_more_paths() {
    let facts = "ex:a a :Node ; :p ex:b . ex:b :q ex:t . ex:c a :Node ; :r ex:t .";
    let sequence = report(
        "SELECT $this WHERE { $this :p/:q <http://example.org/d/t> }",
        facts,
    );
    assert_eq!(violators(&sequence), 1);
    let inverse = report(
        "SELECT $this WHERE { <http://example.org/d/t> ^:r $this }",
        facts,
    );
    assert_eq!(violators(&inverse), 1);
    let alternative = report("SELECT $this WHERE { $this (:p|:r) ?x }", facts);
    assert_eq!(violators(&alternative), 2);
    let zero = report("SELECT $this WHERE { $this :none* $this }", facts);
    assert_eq!(violators(&zero), 2, "a zero-length path matches every node");
}

// spec: MEDULLA-ORCH-VOCAB-R014.6
#[test]
fn not_exists_is_evaluated_against_the_data_graph() {
    let select = "SELECT $this WHERE { FILTER NOT EXISTS { $this :flags ?t } }";
    let report = report(select, "ex:a a :Node ; :flags ex:x . ex:b a :Node .");
    assert_eq!(violators(&report), 1, "{:?}", report.results);
}
