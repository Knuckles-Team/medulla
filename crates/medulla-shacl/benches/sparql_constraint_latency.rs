//! SHACL-SPARQL validation latency (MEDULLA-DURABLE-KERNEL-R064.1).
//!
//! A schema-attach check validates a machine description of about ten thousand triples
//! against shapes that carry `sh:sparql` constraints. The cost of each constraint must
//! follow the triples its pattern reaches from the focus node, not the size of the data
//! graph, so the whole check stays interactive.

use std::fmt::Write as _;
use std::time::{Duration, Instant};

/// The product bound for one validation of the fixture, in a release build.
const INTERACTIVE_BOUND: Duration = Duration::from_secs(1);

const SHAPES: &str = r#"
@prefix : <https://example.org/machine#> .
@prefix sh: <http://www.w3.org/ns/shacl#> .

:TransitionShape a sh:NodeShape ;
    sh:targetSubjectsOf :fromState ;
    sh:sparql [
        sh:message "A transition leaves a terminal state." ;
        sh:select """
            PREFIX : <https://example.org/machine#>
            PREFIX rdfs: <http://www.w3.org/2000/01/rdf-schema#>
            SELECT $this WHERE {
                $this :fromState ?state .
                { ?state a :TerminalState . }
                UNION { ?state a ?kind . ?kind rdfs:subClassOf :TerminalState . }
            }
        """
    ] ;
    sh:sparql [
        sh:message "The two states of a transition do not belong to one machine." ;
        sh:select """
            PREFIX : <https://example.org/machine#>
            SELECT $this WHERE {
                $this :fromState ?from ; :toState ?to .
                OPTIONAL { ?machine :hasState ?from . ?machine :hasState ?to . }
                FILTER (!BOUND(?machine))
            }
        """
    ] .
"#;

/// `machines` machines of `states` states each, every state linked to the next by one
/// transition: `machines * states * 5` triples or so.
fn data(machines: usize, states: usize) -> String {
    let mut ttl = String::from(
        "@prefix : <https://example.org/machine#> .\n\
         @prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .\n\
         :Open rdfs:subClassOf :State .\n",
    );
    for machine in 0..machines {
        for state in 0..states {
            let _ = writeln!(ttl, ":m{machine} :hasState :m{machine}s{state} .");
            let _ = writeln!(ttl, ":m{machine}s{state} a :Open .");
            if state + 1 < states {
                let _ = writeln!(
                    ttl,
                    ":m{machine}t{state} :fromState :m{machine}s{state} ; :toState :m{machine}s{} .",
                    state + 1
                );
            }
        }
    }
    ttl
}

fn main() {
    let data = data(40, 60);
    let started = Instant::now();
    let report = medulla_shacl::validate_turtle(SHAPES, &data).expect("the fixture parses");
    let elapsed = started.elapsed();
    println!("validated {} bytes of data in {elapsed:?}", data.len());
    assert!(report.conforms, "the fixture conforms to its shapes");
    assert!(
        elapsed <= INTERACTIVE_BOUND,
        "validation took {elapsed:?}, over the {INTERACTIVE_BOUND:?} bound"
    );
}
