//! Which candidates an assembly decides over when more components match than one record holds
//! (MEDULLA-DECISION-ENGINE-R065.1).
//!
//! Every match is ranked and the best are kept; nothing is refused because the library is large
//! and nothing is left out without a word. The ranking reads the request and the components
//! alone, so the commit ranks the same set in the same order.

use std::collections::{BTreeMap, BTreeSet};

use medulla_agent_types::agent_component::AgentComponentEntry;
use medulla_decision_statistical_types::decision::{DecisionErrorCode, MAX_ASSEMBLY_CANDIDATES};
use medulla_decision_types::decision::record::CandidateCut;
use medulla_decision_types::decision::request::{AssemblyRequest, AssemblyRequirements};

/// Every capability the requirements ask for, by itself or through a task.
pub fn required(requirements: &AssemblyRequirements) -> BTreeSet<String> {
    let mapped = requirements
        .task_mappings
        .iter()
        .flat_map(|mapping| mapping.task_iris.iter());
    let of_tasks = requirements
        .tasks
        .iter()
        .chain(mapped)
        .flat_map(|task| medulla_agent_types::agent_ontology::capabilities_for_task(task))
        .map(|capability| (*capability).to_string());
    requirements
        .capabilities
        .iter()
        .cloned()
        .chain(of_tasks)
        .collect()
}

/// The set under construction: what is kept, and the rank of the last one that got in.
struct Kept<'e> {
    entries: &'e [AgentComponentEntry],
    by_id: BTreeMap<&'e str, usize>,
    taken: BTreeSet<usize>,
    seen: BTreeSet<usize>,
    last_rank: u64,
}

impl Kept<'_> {
    /// The component at `index` with every component of the scope it is pinned to.
    fn with_its_pins(&self, index: usize) -> BTreeSet<usize> {
        let mut group = BTreeSet::new();
        let mut open = vec![index];
        while let Some(next) = open.pop() {
            if self.taken.contains(&next) || !group.insert(next) {
                continue;
            }
            for pin in self.entries[next].as_draft().pinned_components() {
                open.extend(self.by_id.get(pin.component_id.as_str()));
            }
        }
        group
    }

    /// Rank the component at `index` next and keep it when it fits with its pins.
    fn rank(&mut self, index: usize) -> bool {
        if !self.seen.insert(index) {
            return true;
        }
        let group = self.with_its_pins(index);
        if self.taken.len() + group.len() > MAX_ASSEMBLY_CANDIDATES {
            return false;
        }
        self.taken.extend(group);
        self.last_rank = self.seen.len() as u64;
        true
    }
}

/// The components of `entries` the question names: its pins, the ends of its wiring and of its
/// replacements.
fn named(request: &AssemblyRequest) -> BTreeSet<&str> {
    let pins = request
        .requirements
        .pins
        .iter()
        .map(|pin| pin.component_id.as_str());
    let wired = request
        .primitive_edges
        .iter()
        .flat_map(|edge| [edge.producer.as_str(), edge.consumer.as_str()]);
    let replaced = request
        .replacements
        .iter()
        .flat_map(|change| [change.old.as_str(), change.new.as_str()]);
    pins.chain(wired).chain(replaced).collect()
}

/// The best [`MAX_ASSEMBLY_CANDIDATES`] of `entries` for `request`, in the order they were given,
/// and what was left out.
///
/// First come the components the question names. Then the ones that add a required capability
/// nothing before them has, the widest first. Then every kind in turn, its best first, so that a
/// kind with many components does not push out one with few. A component is kept with what it is
/// pinned to or not at all. A denied component is never kept in place of another.
pub fn best_candidates(
    entries: Vec<AgentComponentEntry>,
    request: &AssemblyRequest,
) -> Result<(Vec<AgentComponentEntry>, Option<CandidateCut>), String> {
    if entries.len() <= MAX_ASSEMBLY_CANDIDATES {
        return Ok((entries, None));
    }
    let required = required(&request.requirements);
    let denied: BTreeSet<&str> = request
        .requirements
        .denies
        .iter()
        .map(String::as_str)
        .collect();
    let named = named(request);
    let mut order: Vec<(usize, BTreeSet<&str>)> = entries
        .iter()
        .enumerate()
        .filter(|(_, entry)| !denied.contains(entry.component_id.as_str()))
        .map(|(index, entry)| {
            let covers = required
                .iter()
                .map(String::as_str)
                .filter(|wanted| entry.satisfies_capability(wanted))
                .collect();
            (index, covers)
        })
        .collect();
    // The widest first; the entries stand in id order, which settles a tie.
    order.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then(a.0.cmp(&b.0)));
    let mut kept = Kept {
        by_id: entries
            .iter()
            .enumerate()
            .map(|(index, entry)| (entry.component_id.as_str(), index))
            .collect(),
        entries: &entries,
        taken: BTreeSet::new(),
        seen: BTreeSet::new(),
        last_rank: 0,
    };
    for id in &named {
        if let Some(index) = kept.by_id.get(id).copied() {
            if !kept.rank(index) {
                return Err(super::refuse(
                    DecisionErrorCode::CandidateScopeTooLarge,
                    format!(
                        "the question names more components, with what they are pinned to, than \
                         one record holds ({MAX_ASSEMBLY_CANDIDATES})"
                    ),
                ));
            }
        }
    }
    let mut covered: BTreeSet<&str> = BTreeSet::new();
    for (index, covers) in &order {
        if !covers.is_subset(&covered) && kept.rank(*index) {
            covered.extend(covers);
        }
    }
    let mut by_kind: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (index, _) in &order {
        by_kind
            .entry(entries[*index].kind.as_str())
            .or_default()
            .push(*index);
    }
    let deepest = by_kind.values().map(Vec::len).max().unwrap_or(0);
    'ranks: for place in 0..deepest {
        for indexes in by_kind.values() {
            if kept.taken.len() == MAX_ASSEMBLY_CANDIDATES {
                break 'ranks;
            }
            if let Some(index) = indexes.get(place) {
                kept.rank(*index);
            }
        }
    }
    let cut = CandidateCut {
        matched: entries.len() as u64,
        last_rank: kept.last_rank,
    };
    let taken = kept.taken;
    let best = entries
        .into_iter()
        .enumerate()
        .filter(|(index, _)| taken.contains(index))
        .map(|(_, entry)| entry)
        .collect();
    Ok((best, Some(cut)))
}

#[cfg(all(test, feature = "decide"))]
mod tests;
