//! A large change of a catalog in parts (MEDULLA-TYPED-PACKS-R106.19).
//!
//! The parts are envelopes of one commit, so a reader sees all of them or none. An asset stays
//! together with its owner, its fields and its lineage, and a part that names an asset comes
//! after the one that brings it: tools, then the prompts that use them, then the templates.

use std::collections::{BTreeMap, HashMap};

use medulla_catalog::connector::{connector_node, owns_node};
use medulla_catalog::emit::CAT;
use medulla_rdf::oxrdf::{Term, Triple};

/// How many triples a part takes, unless one asset alone has more. Far below the bound of one
/// envelope: the parts are evaluated side by side, and each holds its rows in memory.
const PART: usize = 8_000;

/// Whether a change of `triples` is cut into parts, and has a commit of its own.
pub(super) fn is_large(triples: usize) -> bool {
    triples > PART
}

/// The triples that arrive and those that leave.
pub(super) type Part = (Vec<Triple>, Vec<Triple>);

/// The order in which parts are written.
#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
enum Rank {
    /// The connector itself and what no connector owns, such as a class.
    #[default]
    Shared,
    /// Assets that name no other one: tools, skills, resources.
    Named,
    Prompt,
    Template,
    /// The lineage from the connector to its tools.
    Lineage,
}

/// The parts of a change, in the order they are written.
pub(super) fn parts(connector: &str, added: &[Triple], removed: &[Triple]) -> Vec<Part> {
    if !is_large(added.len() + removed.len()) {
        return vec![(added.to_vec(), removed.to_vec())];
    }
    let root = connector_node(connector);
    let mut clusters = Clusters::default();
    let all = || added.iter().chain(removed);
    for triple in all() {
        let subject = id(&triple.subject.to_string());
        if !owns_node(connector, &subject) {
            continue;
        }
        let own = clusters.of(&subject);
        let uses = triple.predicate.as_str() == format!("{CAT}usesAsset");
        if let Term::NamedNode(object) = &triple.object {
            if !uses && owns_node(connector, object.as_str()) {
                let other = clusters.of(object.as_str());
                clusters.join(own, other);
            }
        }
    }
    let mut ranks: HashMap<usize, Rank> = HashMap::new();
    for (node, place) in clusters.places.clone() {
        let rank = ranks.entry(clusters.first(place)).or_default();
        *rank = (*rank).max(rank_of(&node));
    }
    // Per rank, each cluster with its triples; what is in no cluster is one triple by itself.
    let mut units: BTreeMap<(Rank, usize), Part> = BTreeMap::new();
    let mut alone = clusters.over.len();
    for (arrives, triples) in [(true, added), (false, removed)] {
        for triple in triples {
            let subject = id(&triple.subject.to_string());
            let key = match clusters.places.get(&subject) {
                Some(place) => {
                    let first = clusters.first(*place);
                    (ranks[&first], first)
                }
                None if subject == root && triple.predicate.as_str().starts_with(CAT) => {
                    alone += 1;
                    (Rank::Lineage, alone)
                }
                None => (Rank::Shared, usize::MAX),
            };
            let (new, old) = units.entry(key).or_default();
            if arrives { new } else { old }.push(triple.clone());
        }
    }
    let mut parts: Vec<(Rank, Part)> = Vec::new();
    for ((rank, _), (new, old)) in units {
        match parts.last_mut() {
            Some((of, (held_new, held_old)))
                if *of == rank
                    && held_new.len() + held_old.len() + new.len() + old.len() <= PART =>
            {
                held_new.extend(new);
                held_old.extend(old);
            }
            _ => parts.push((rank, (new, old))),
        }
    }
    parts.into_iter().map(|(_, part)| part).collect()
}

fn id(term: &str) -> String {
    term.trim_start_matches('<')
        .trim_end_matches('>')
        .to_string()
}

fn rank_of(node: &str) -> Rank {
    // `urn:arbora:asset:<connector>:<kind>:<name>`, or the owner of one.
    match node.split(':').nth(4) {
        Some("template") => Rank::Template,
        Some("prompt") => Rank::Prompt,
        _ => Rank::Named,
    }
}

/// The nodes that belong together.
#[derive(Default)]
struct Clusters {
    places: HashMap<String, usize>,
    /// Per place the one it was joined to, or itself.
    over: Vec<usize>,
}

impl Clusters {
    fn of(&mut self, node: &str) -> usize {
        if let Some(place) = self.places.get(node) {
            return *place;
        }
        let place = self.over.len();
        self.over.push(place);
        self.places.insert(node.to_string(), place);
        place
    }

    fn first(&self, mut place: usize) -> usize {
        while self.over[place] != place {
            place = self.over[place];
        }
        place
    }

    fn join(&mut self, one: usize, other: usize) {
        let (one, other) = (self.first(one), self.first(other));
        // The earlier one stays first, so the order follows the triples.
        self.over[one.max(other)] = one.min(other);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use medulla_catalog::connector::asset_node;
    use std::collections::BTreeSet;

    fn triples(lines: &[String]) -> Vec<Triple> {
        medulla_rdf::mapping::parse_ntriples(&lines.join("\n")).unwrap()
    }

    /// 20,000 tools with an owner each, a prompt for the last of them, and its template.
    fn catalog() -> Vec<Triple> {
        let root = connector_node("big");
        let mut lines = vec![format!("<{root}> <urn:p:label> \"big\" .")];
        for number in 0..20_000 {
            let tool = asset_node("big", "tool", &format!("t{number}"));
            let owner = tool.replacen("asset", "steward", 1);
            lines.push(format!("<{tool}> <urn:p:label> \"{number}\" ."));
            lines.push(format!("<{tool}> <urn:p:of> <{root}> ."));
            lines.push(format!("<{owner}> <{CAT}assignedTo> <{tool}> ."));
            lines.push(format!("<{root}> <{CAT}lineageTo> <{tool}> ."));
        }
        let last = asset_node("big", "tool", "t19999");
        let prompt = asset_node("big", "prompt", "p");
        let template = asset_node("big", "template", "p");
        lines.push(format!("<{template}> <{CAT}usesAsset> <{prompt}> ."));
        lines.push(format!("<{prompt}> <{CAT}usesAsset> <{last}> ."));
        triples(&lines)
    }

    // spec: MEDULLA-TYPED-PACKS-R106.19
    #[test]
    fn an_asset_stays_whole_and_comes_before_what_names_it() {
        let catalog = catalog();
        let cut = parts("big", &catalog, &[]);
        assert!(cut.len() > 10);
        assert!(cut.iter().all(|(new, _)| new.len() <= PART));
        let of = |parts: &[Part]| -> BTreeSet<String> {
            let all = parts.iter().flat_map(|(new, old)| new.iter().chain(old));
            all.map(ToString::to_string).collect()
        };
        assert_eq!(of(&cut).len(), catalog.len());
        assert_eq!(
            of(&cut),
            catalog
                .iter()
                .map(ToString::to_string)
                .collect::<BTreeSet<_>>()
        );
        // The place of the part that states something of the node.
        let mut places: HashMap<String, BTreeSet<usize>> = HashMap::new();
        for (place, (new, _)) in cut.iter().enumerate() {
            for triple in new {
                let subject = id(&triple.subject.to_string());
                places.entry(subject).or_default().insert(place);
            }
        }
        let place = |node: &str| {
            let found = &places[node];
            assert_eq!(found.len(), 1, "{node}");
            *found.first().unwrap()
        };
        for number in [0, 7_777, 19_999] {
            let tool = asset_node("big", "tool", &format!("t{number}"));
            let owner = tool.replacen("asset", "steward", 1);
            assert_eq!(place(&tool), place(&owner));
        }
        let (tool, prompt, template) = (
            place(&asset_node("big", "tool", "t19999")),
            place(&asset_node("big", "prompt", "p")),
            place(&asset_node("big", "template", "p")),
        );
        assert!(0 < tool && tool < prompt && prompt < template);
        // The connector comes first, and its lineage to the tools last.
        let root = &places[&connector_node("big")];
        assert_eq!(*root.first().unwrap(), 0);
        assert!(root.iter().skip(1).all(|place| *place > template));
    }

    // spec: MEDULLA-TYPED-PACKS-R106.19
    #[test]
    fn a_small_change_of_a_large_catalog_is_one_part() {
        let catalog = catalog();
        let cut = parts("big", &catalog[1..4], &catalog[5..8]);
        assert_eq!(cut, vec![(catalog[1..4].to_vec(), catalog[5..8].to_vec())]);
    }
}
