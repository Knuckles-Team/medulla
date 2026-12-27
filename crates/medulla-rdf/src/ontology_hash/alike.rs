//! What the canonical names of blank nodes cost, judged before they are computed
//! (MEDULLA-FEDERATED-QUERY-R769.10).
//!
//! RDFC-1.0 names a blank node from its own statements. Nodes whose statements look alike are told
//! apart by walking from each to the ones it is linked with, one call deeper for each, and by
//! trying every order of neighbours that look alike. A line of such nodes costs the stack, and a
//! handful of them that are all linked with each other costs more time than there is.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use oxrdf::{NamedOrBlankNode, Term, Triple};

/// The most steps one document may cost: a line of 256 nodes that look alike.
const MOST_STEPS: u64 = 1 << 24;

/// Refuse a document whose blank nodes cost more than [`MOST_STEPS`].
pub(super) fn admit(triples: &[Triple]) -> Result<(), String> {
    let mut steps = 0_u64;
    for group in linked_groups(triples) {
        // The walk starts at each node, visits each and copies the names given so far.
        let size = group.len() as u64;
        let walk = size.saturating_mul(size).saturating_mul(size);
        let orders = group.iter().fold(1, |all: u64, neighbours| {
            neighbours
                .values()
                .fold(all, |all, alike| all.saturating_mul(orders(alike.len())))
        });
        steps = steps.saturating_add(walk.saturating_mul(orders));
        if steps > MOST_STEPS {
            return Err(
                "QUERY_TOO_COMPLEX: too many linked blank nodes have the same statements; \
                 give them names or a value that differs"
                    .into(),
            );
        }
    }
    Ok(())
}

fn orders(alike: usize) -> u64 {
    (1..=alike as u64).fold(1, u64::saturating_mul)
}

/// The statements of one node, with every other blank node written alike.
type Statements = BTreeSet<(char, String, String)>;
/// The nodes that look alike and stand in the same place beside one node.
type Neighbours = BTreeMap<(char, String, usize), BTreeSet<usize>>;

/// The nodes that look like another one, in groups that are linked with each other.
fn linked_groups(triples: &[Triple]) -> Vec<Vec<Neighbours>> {
    let mut nodes: HashMap<&str, usize> = HashMap::new();
    let mut statements: Vec<Statements> = Vec::new();
    let mut links = Vec::new();
    for triple in triples {
        let predicate = triple.predicate.as_str();
        let subject = blank_subject(triple);
        let objects = blank_nodes(&triple.object);
        let mut known = |name| {
            let next = nodes.len();
            let node = *nodes.entry(name).or_insert(next);
            statements.resize_with(nodes.len(), Statements::new);
            node
        };
        let subject = subject.map(&mut known);
        let objects: Vec<usize> = objects.into_iter().map(&mut known).collect();
        if let Some(node) = subject {
            let object = match objects.is_empty() {
                true => triple.object.to_string(),
                false => String::new(),
            };
            statements[node].insert(('s', predicate.to_owned(), object));
        }
        for &node in &objects {
            let from = match subject {
                Some(_) => String::new(),
                None => triple.subject.to_string(),
            };
            statements[node].insert(('o', predicate.to_owned(), from));
        }
        for &object in &objects {
            links.extend(subject.map(|subject| (subject, predicate, object)));
        }
        links.extend(objects.windows(2).map(|pair| (pair[0], predicate, pair[1])));
    }
    let mut looks: HashMap<&Statements, (usize, usize)> = HashMap::new();
    for statement in &statements {
        let next = looks.len();
        looks.entry(statement).or_insert((next, 0)).1 += 1;
    }
    let look = |node: usize| looks[&statements[node]];
    let mut beside: BTreeMap<usize, Neighbours> = (0..statements.len())
        .filter(|&node| look(node).1 > 1)
        .map(|node| (node, Neighbours::new()))
        .collect();
    for (subject, predicate, object) in links {
        if subject == object || look(subject).1 < 2 || look(object).1 < 2 {
            continue;
        }
        for (node, place, other) in [(subject, 'o', object), (object, 's', subject)] {
            if let Some(neighbours) = beside.get_mut(&node) {
                neighbours
                    .entry((place, predicate.to_owned(), look(other).0))
                    .or_default()
                    .insert(other);
            }
        }
    }
    let mut groups = Vec::new();
    while let Some(first) = beside.keys().next().copied() {
        let (mut open, mut group) = (vec![first], Vec::new());
        while let Some(node) = open.pop() {
            if let Some(neighbours) = beside.remove(&node) {
                open.extend(neighbours.values().flatten());
                group.push(neighbours);
            }
        }
        groups.push(group);
    }
    groups
}

fn blank_subject(triple: &Triple) -> Option<&str> {
    match &triple.subject {
        NamedOrBlankNode::BlankNode(node) => Some(node.as_str()),
        NamedOrBlankNode::NamedNode(_) => None,
    }
}

/// The blank nodes of a term; a triple term holds those of its own parts.
fn blank_nodes(term: &Term) -> Vec<&str> {
    let (mut found, mut term) = (Vec::new(), term);
    loop {
        match term {
            Term::BlankNode(node) => found.push(node.as_str()),
            Term::Triple(inner) => {
                found.extend(blank_subject(inner));
                term = &inner.object;
                continue;
            }
            _ => {}
        }
        return found;
    }
}

#[cfg(test)]
mod tests {
    use crate::ontology_hash::canonical_turtle_hash;

    fn line(length: usize) -> String {
        format!(
            "<urn:a> <urn:p> {}1{} .",
            "[ <urn:p> ".repeat(length),
            "]".repeat(length)
        )
    }

    fn on_small_stack(turtle: String) -> Result<String, String> {
        std::thread::Builder::new()
            .stack_size(1 << 20)
            .spawn(move || canonical_turtle_hash(&turtle, 1_000_000))
            .unwrap()
            .join()
            .unwrap()
    }

    // spec: MEDULLA-FEDERATED-QUERY-R769.10
    #[test]
    fn a_line_of_nodes_that_look_alike_is_hashed_to_the_limit_on_half_a_stack() {
        assert_eq!(on_small_stack(line(250)).unwrap().len(), 64);
        for length in [300, 100_000] {
            let refused = on_small_stack(line(length)).unwrap_err();
            assert!(refused.starts_with("QUERY_TOO_COMPLEX: "), "{refused}");
        }
    }

    // spec: MEDULLA-FEDERATED-QUERY-R769.10
    #[test]
    fn nodes_all_linked_with_each_other_are_refused_and_equal_twins_are_not() {
        let all = |nodes: usize| {
            (0..nodes)
                .flat_map(|a| (0..nodes).filter(move |&b| a != b).map(move |b| (a, b)))
                .map(|(a, b)| format!("_:n{a} <urn:p> _:n{b} .\n"))
                .collect::<String>()
        };
        assert!(on_small_stack(all(3)).is_ok());
        assert!(on_small_stack(all(12)).is_err());
        let twins = "<urn:c> <urn:sub> [ <urn:on> <urn:p> ; <urn:some> <urn:d> ] .\n".repeat(5_000);
        assert!(on_small_stack(twins).is_ok());
    }

    // spec: MEDULLA-FEDERATED-QUERY-R769.10
    #[test]
    fn a_long_list_of_named_members_costs_nothing() {
        let members: String = (0..5_000).map(|n| format!("<urn:m{n}> ")).collect();
        let list = format!("<urn:a> <urn:members> ( {members}) .");
        assert!(on_small_stack(list).is_ok());
    }
}
