//! The one rule for the order in which the steps of a plan start
//! (MEDULLA-DECISION-ENGINE-R134.111.23).
//!
//! A step is ready when every step it depends on has ended. A free place takes
//! the ready step with the best rank. The rank is the longest remaining way to
//! the end of the plan, the step itself included; equal ways go by step id. The
//! length of a step is its duration times its weight where every step has them,
//! else each step counts one.
//!
//! [`start_order`] gives the ranks a runner orders its ready steps by, and
//! [`timetable`] simulates that runner for a number of places. Both are pure:
//! they start nothing and store nothing.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap};

use serde::{Deserialize, Serialize};

/// Most steps one request may carry. It bounds the size of a request only; how large a plan may
/// be is a value of the decision policy.
pub const MAX_PLAN_STEPS: usize = 10_000;

/// Most places a timetable is computed for.
pub const MAX_PLACES: u16 = MAX_PLAN_STEPS as u16;

/// What the length of a step is taken from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum StepLengthBasis {
    /// Every step states its duration.
    Durations,
    /// At least one step states none, so each step counts one.
    EqualLengths,
}

/// One step as the order reads it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct OrderedStep {
    /// The id of the step, unique in its plan.
    pub step_id: String,
    /// The steps that must have ended before this one starts.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub depends_on: Vec<String>,
    /// The expected duration in milliseconds, positive when present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u32>,
    /// The priority weight; absent counts one. It moves the rank, not the time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub priority_weight: Option<u32>,
}

/// The start rank of one step; zero starts first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct StepRank {
    /// The step.
    pub step_id: String,
    /// Its place in the order of the ready steps.
    pub rank: u16,
}

/// The start ranks of a plan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct StartOrder {
    /// What the length of a step was taken from.
    pub basis: StepLengthBasis,
    /// One rank per step, best first.
    pub ranks: Vec<StepRank>,
}

/// When one step runs, in milliseconds or, with equal lengths, in rounds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct StepTime {
    /// The step.
    pub step_id: String,
    /// Its start rank.
    pub rank: u16,
    /// When it starts.
    pub start: u64,
    /// When it ends.
    pub end: u64,
}

/// The steps that start together.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct StartRound {
    /// When they start.
    pub start: u64,
    /// The steps, best rank first.
    pub step_ids: Vec<String>,
    /// How many steps run from this instant on, these included.
    pub running: u16,
}

/// The run of a plan with a number of places.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct StepTimetable {
    /// Whether `start` and `end` are milliseconds or rounds of equal length.
    pub basis: StepLengthBasis,
    /// The places it was computed for.
    pub places: u16,
    /// Every step in the order of its start.
    pub steps: Vec<StepTime>,
    /// The steps that start together, in the order of time.
    pub rounds: Vec<StartRound>,
    /// The longest way through the plan, first step to last.
    pub critical_chain: Vec<String>,
    /// The position in `rounds` of the first one with the most running steps.
    pub widest_round: u16,
    /// When the last step ends.
    pub total: u64,
}

/// Why no order exists.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum OrderRefusal {
    /// The id is empty or named twice.
    #[error("the step id `{0}` is empty or named twice")]
    StepId(String),
    /// A dependency is not a step of the plan.
    #[error("step {step} depends on the unknown step {dependency}")]
    UnknownDependency {
        /// The step that names it.
        step: String,
        /// The name that is no step.
        dependency: String,
    },
    /// A step names the same dependency twice.
    #[error("step {step} names the dependency {dependency} twice")]
    RepeatedDependency {
        /// The step that names it.
        step: String,
        /// The repeated name.
        dependency: String,
    },
    /// The steps wait for each other.
    #[error("the steps form a cycle through {0}")]
    Cycle(String),
    /// A duration of zero.
    #[error("step {0} has a duration of zero")]
    ZeroDuration(String),
    /// No place, or more than [`MAX_PLACES`].
    #[error("{0} places; a timetable is for 1 to {MAX_PLACES}")]
    Places(u16),
    /// More steps than a rank can name.
    #[error("the plan has more than 65535 steps")]
    TooManySteps,
}

/// The checked steps by position, their positions in an order in which every
/// dependency comes first, and the steps that wait for each.
struct Checked<'a> {
    steps: &'a [OrderedStep],
    topological: Vec<usize>,
    dependencies: Vec<Vec<usize>>,
    dependents: Vec<Vec<usize>>,
    basis: StepLengthBasis,
}

fn checked(steps: &[OrderedStep]) -> Result<Checked<'_>, OrderRefusal> {
    if steps.len() > usize::from(u16::MAX) {
        return Err(OrderRefusal::TooManySteps);
    }
    let mut by_id = BTreeMap::new();
    for (at, step) in steps.iter().enumerate() {
        if step.step_id.trim().is_empty() || by_id.insert(step.step_id.as_str(), at).is_some() {
            return Err(OrderRefusal::StepId(step.step_id.clone()));
        }
        if step.duration_ms == Some(0) {
            return Err(OrderRefusal::ZeroDuration(step.step_id.clone()));
        }
    }
    let mut dependencies = vec![Vec::new(); steps.len()];
    let mut dependents = vec![Vec::new(); steps.len()];
    for (at, step) in steps.iter().enumerate() {
        let mut seen = BTreeSet::new();
        for name in &step.depends_on {
            let Some(&dependency) = by_id.get(name.as_str()) else {
                return Err(OrderRefusal::UnknownDependency {
                    step: step.step_id.clone(),
                    dependency: name.clone(),
                });
            };
            if !seen.insert(dependency) {
                return Err(OrderRefusal::RepeatedDependency {
                    step: step.step_id.clone(),
                    dependency: name.clone(),
                });
            }
            dependencies[at].push(dependency);
            dependents[dependency].push(at);
        }
    }
    let mut open: Vec<usize> = dependencies.iter().map(Vec::len).collect();
    let mut topological: Vec<usize> = (0..steps.len()).filter(|at| open[*at] == 0).collect();
    let mut next = 0;
    while let Some(&at) = topological.get(next) {
        next += 1;
        for &waiting in &dependents[at] {
            open[waiting] -= 1;
            if open[waiting] == 0 {
                topological.push(waiting);
            }
        }
    }
    if topological.len() != steps.len() {
        // The first id in the order of names that still waits: the same for
        // every order the steps are given in.
        let stuck = by_id
            .iter()
            .find(|(_, at)| open[**at] > 0)
            .map(|(id, _)| (*id).to_string())
            .unwrap_or_default();
        return Err(OrderRefusal::Cycle(stuck));
    }
    let basis = if !steps.is_empty() && steps.iter().all(|step| step.duration_ms.is_some()) {
        StepLengthBasis::Durations
    } else {
        StepLengthBasis::EqualLengths
    };
    Ok(Checked {
        steps,
        topological,
        dependencies,
        dependents,
        basis,
    })
}

impl Checked<'_> {
    /// The length of a step for its rank.
    fn length(&self, at: usize) -> u128 {
        match self.basis {
            StepLengthBasis::EqualLengths => 1,
            StepLengthBasis::Durations => {
                u128::from(self.steps[at].duration_ms.unwrap_or(1))
                    * u128::from(self.steps[at].priority_weight.unwrap_or(1))
            }
        }
    }

    /// The time a step takes, which its weight does not change.
    fn time(&self, at: usize) -> u64 {
        match self.basis {
            StepLengthBasis::EqualLengths => 1,
            StepLengthBasis::Durations => u64::from(self.steps[at].duration_ms.unwrap_or(1)),
        }
    }

    /// The longest way from the start of each step to the end of the plan.
    fn remaining(&self) -> Vec<u128> {
        let mut remaining = vec![0u128; self.steps.len()];
        for &at in self.topological.iter().rev() {
            let after = self.dependents[at]
                .iter()
                .map(|next| remaining[*next])
                .max()
                .unwrap_or(0);
            remaining[at] = self.length(at) + after;
        }
        remaining
    }

    /// The steps from the best rank to the last.
    fn ranked(&self) -> Vec<usize> {
        let remaining = self.remaining();
        let mut order: Vec<usize> = (0..self.steps.len()).collect();
        order.sort_by(|a, b| {
            remaining[*b]
                .cmp(&remaining[*a])
                .then_with(|| self.steps[*a].step_id.cmp(&self.steps[*b].step_id))
        });
        order
    }

    /// The longest way through the plan; equal ways go by the ids along them.
    fn critical_chain(&self) -> Vec<String> {
        let remaining = self.remaining();
        let best = |among: &mut dyn Iterator<Item = usize>| {
            among.min_by(|a, b| {
                remaining[*b]
                    .cmp(&remaining[*a])
                    .then_with(|| self.steps[*a].step_id.cmp(&self.steps[*b].step_id))
            })
        };
        let mut chain = Vec::new();
        let mut roots = (0..self.steps.len()).filter(|at| self.dependencies[*at].is_empty());
        let mut at = best(&mut roots);
        while let Some(step) = at {
            chain.push(self.steps[step].step_id.clone());
            at = best(&mut self.dependents[step].iter().copied());
        }
        chain
    }
}

/// The start rank of every step.
pub fn start_order(steps: &[OrderedStep]) -> Result<StartOrder, OrderRefusal> {
    let checked = checked(steps)?;
    Ok(StartOrder {
        basis: checked.basis,
        ranks: checked
            .ranked()
            .into_iter()
            .enumerate()
            .map(|(rank, at)| StepRank {
                step_id: steps[at].step_id.clone(),
                rank: rank as u16,
            })
            .collect(),
    })
}

/// The run of the steps with `places` places: a free place takes the ready step
/// with the best rank, and no place stays free while a step is ready.
pub fn timetable(steps: &[OrderedStep], places: u16) -> Result<StepTimetable, OrderRefusal> {
    if places == 0 || places > MAX_PLACES {
        return Err(OrderRefusal::Places(places));
    }
    let checked = checked(steps)?;
    let order = checked.ranked();
    let mut rank_of = vec![0u16; steps.len()];
    for (rank, at) in order.iter().enumerate() {
        rank_of[*at] = rank as u16;
    }
    let mut open: Vec<usize> = checked.dependencies.iter().map(Vec::len).collect();
    // The ready steps by rank and the running ones by their end.
    let mut ready: BTreeSet<u16> = (0..steps.len())
        .filter(|at| open[*at] == 0)
        .map(|at| rank_of[at])
        .collect();
    let mut running: BinaryHeap<Reverse<(u64, u16)>> = BinaryHeap::new();
    let mut table = StepTimetable {
        basis: checked.basis,
        places,
        steps: Vec::with_capacity(steps.len()),
        rounds: Vec::new(),
        critical_chain: checked.critical_chain(),
        widest_round: 0,
        total: 0,
    };
    let mut now = 0u64;
    loop {
        let mut started = Vec::new();
        while running.len() < usize::from(places) {
            let Some(rank) = ready.pop_first() else { break };
            let at = order[usize::from(rank)];
            let end = now + checked.time(at);
            running.push(Reverse((end, rank)));
            table.total = table.total.max(end);
            table.steps.push(StepTime {
                step_id: steps[at].step_id.clone(),
                rank,
                start: now,
                end,
            });
            started.push(steps[at].step_id.clone());
        }
        if !started.is_empty() {
            table.rounds.push(StartRound {
                start: now,
                step_ids: started,
                running: running.len() as u16,
            });
        }
        let Some(Reverse((end, _))) = running.peek().copied() else {
            break;
        };
        now = end;
        // Everything that ends at this instant frees its place before the next start.
        while let Some(Reverse((end, rank))) = running.peek().copied() {
            if end != now {
                break;
            }
            running.pop();
            for &waiting in &checked.dependents[order[usize::from(rank)]] {
                open[waiting] -= 1;
                if open[waiting] == 0 {
                    ready.insert(rank_of[waiting]);
                }
            }
        }
    }
    let widest = table.rounds.iter().map(|round| round.running).max();
    table.widest_round = table
        .rounds
        .iter()
        .position(|round| Some(round.running) == widest)
        .unwrap_or(0) as u16;
    Ok(table)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(id: &str, depends_on: &[&str], duration_ms: Option<u32>) -> OrderedStep {
        OrderedStep {
            step_id: id.to_string(),
            depends_on: depends_on.iter().map(|id| id.to_string()).collect(),
            duration_ms,
            priority_weight: None,
        }
    }

    fn ranks(steps: &[OrderedStep]) -> Vec<String> {
        start_order(steps)
            .unwrap()
            .ranks
            .into_iter()
            .map(|rank| rank.step_id)
            .collect()
    }

    fn starts(table: &StepTimetable) -> Vec<(u64, Vec<&str>)> {
        table
            .rounds
            .iter()
            .map(|round| {
                (
                    round.start,
                    round.step_ids.iter().map(String::as_str).collect(),
                )
            })
            .collect()
    }

    // spec: MEDULLA-DECISION-ENGINE-R134.111.23
    #[test]
    fn the_longest_remaining_way_starts_first_and_ties_go_by_id() {
        // `z` leads the long way although it is named last.
        let steps = [
            step("a", &[], None),
            step("b", &[], None),
            step("z", &[], None),
            step("mid", &["z"], None),
            step("out", &["a", "b", "mid"], None),
        ];
        assert_eq!(ranks(&steps), ["z", "a", "b", "mid", "out"]);
        let mut turned = steps.to_vec();
        turned.reverse();
        assert_eq!(start_order(&steps), start_order(&turned));
        assert_eq!(
            start_order(&steps).unwrap().basis,
            StepLengthBasis::EqualLengths
        );
    }

    // spec: MEDULLA-DECISION-ENGINE-R134.111.23
    #[test]
    fn durations_and_weights_make_the_way_only_when_every_step_has_a_duration() {
        let mut steps = vec![
            step("a", &[], Some(10)),
            step("b", &[], Some(30)),
            step("out", &["a", "b"], Some(5)),
        ];
        assert_eq!(ranks(&steps), ["b", "a", "out"]);
        steps[0].priority_weight = Some(4);
        assert_eq!(ranks(&steps), ["a", "b", "out"]);
        steps[2].duration_ms = None;
        let order = start_order(&steps).unwrap();
        assert_eq!(order.basis, StepLengthBasis::EqualLengths);
        assert_eq!(ranks(&steps), ["a", "b", "out"]);
    }

    // spec: MEDULLA-DECISION-ENGINE-R134.111.24
    #[test]
    fn equal_lengths_give_the_rounds_for_the_places() {
        let steps = [
            step("a", &[], None),
            step("b", &[], None),
            step("c", &[], None),
            step("d", &["c"], None),
            step("out", &["a", "b", "d"], None),
        ];
        let two = timetable(&steps, 2).unwrap();
        assert_eq!(
            starts(&two),
            [(0, vec!["c", "a"]), (1, vec!["b", "d"]), (2, vec!["out"])]
        );
        assert_eq!(two.total, 3);
        assert_eq!(two.critical_chain, ["c", "d", "out"]);
        assert_eq!(two.widest_round, 0);
        let one = timetable(&steps, 1).unwrap();
        assert_eq!(one.total, 5);
        assert!(one.rounds.iter().all(|round| round.running == 1));
        let wide = timetable(&steps, 256).unwrap();
        assert_eq!(
            starts(&wide),
            [(0, vec!["c", "a", "b"]), (1, vec!["d"]), (2, vec!["out"])]
        );
    }

    // spec: MEDULLA-DECISION-ENGINE-R134.111.24
    #[test]
    fn durations_give_start_and_end_and_a_place_is_taken_as_soon_as_it_is_free() {
        let steps = [
            step("long", &[], Some(100)),
            step("s1", &[], Some(10)),
            step("s2", &[], Some(10)),
            step("s3", &["s1"], Some(10)),
            step("out", &["long", "s2", "s3"], Some(1)),
        ];
        let table = timetable(&steps, 2).unwrap();
        assert_eq!(table.basis, StepLengthBasis::Durations);
        // No fixed rounds: `s2` and `s3` start while `long` still runs.
        assert_eq!(
            starts(&table),
            [
                (0, vec!["long", "s1"]),
                (10, vec!["s2"]),
                (20, vec!["s3"]),
                (100, vec!["out"])
            ]
        );
        assert_eq!(table.total, 101);
        assert_eq!(table.critical_chain, ["long", "out"]);
        assert_eq!(table.rounds[1].running, 2);
    }

    // spec: MEDULLA-DECISION-ENGINE-R134.111.24
    #[test]
    fn the_timetable_never_starts_a_step_early_and_never_leaves_a_place_free() {
        // Forty steps with made-up edges and durations, for several places.
        let id = |n: usize| format!("s{n:02}");
        let steps: Vec<OrderedStep> = (0..40usize)
            .map(|n| OrderedStep {
                step_id: id(n),
                depends_on: (0..n)
                    .filter(|d| (n * 7 + d * 5) % 11 == 0)
                    .map(id)
                    .collect(),
                duration_ms: Some((n as u32 * 37) % 23 + 1),
                priority_weight: Some((n as u32 * 13) % 5 + 1),
            })
            .collect();
        for places in [1u16, 2, 3, 8, 40] {
            let table = timetable(&steps, places).unwrap();
            let at: BTreeMap<&str, &StepTime> = table
                .steps
                .iter()
                .map(|time| (time.step_id.as_str(), time))
                .collect();
            assert_eq!(at.len(), steps.len());
            let ready = |step: &OrderedStep| {
                step.depends_on
                    .iter()
                    .map(|d| at[d.as_str()].end)
                    .max()
                    .unwrap_or(0)
            };
            for step in &steps {
                let time = at[step.step_id.as_str()];
                assert!(time.start >= ready(step));
                // While it waited every place was taken, and each step that
                // started meanwhile had the better rank.
                for other in table.rounds.iter().map(|round| round.start) {
                    if other >= ready(step) && other < time.start {
                        let busy = table
                            .steps
                            .iter()
                            .filter(|t| t.start <= other && t.end > other)
                            .count();
                        assert_eq!(busy, usize::from(places));
                        assert!(table
                            .steps
                            .iter()
                            .filter(|t| t.start == other)
                            .all(|t| t.rank < time.rank));
                    }
                }
            }
        }
    }

    // spec: MEDULLA-DECISION-ENGINE-R134.111.24
    #[test]
    fn a_plan_that_has_no_order_is_refused_by_name() {
        let refused = |steps: &[OrderedStep]| start_order(steps).unwrap_err();
        assert_eq!(
            refused(&[step("a", &["ghost"], None)]),
            OrderRefusal::UnknownDependency {
                step: "a".into(),
                dependency: "ghost".into()
            }
        );
        assert_eq!(
            refused(&[
                step("a", &["b"], None),
                step("b", &["a"], None),
                step("c", &[], None)
            ]),
            OrderRefusal::Cycle("a".into())
        );
        assert_eq!(
            refused(&[step("a", &["a"], None)]),
            OrderRefusal::Cycle("a".into())
        );
        assert_eq!(
            refused(&[step("a", &[], None), step("a", &[], None)]),
            OrderRefusal::StepId("a".into())
        );
        assert_eq!(
            refused(&[step("a", &[], None), step("b", &["a", "a"], None)]),
            OrderRefusal::RepeatedDependency {
                step: "b".into(),
                dependency: "a".into()
            }
        );
        assert_eq!(
            refused(&[step("a", &[], Some(0))]),
            OrderRefusal::ZeroDuration("a".into())
        );
        let one = [step("a", &[], None)];
        assert_eq!(timetable(&one, 0), Err(OrderRefusal::Places(0)));
        assert_eq!(
            timetable(&one, MAX_PLACES + 1),
            Err(OrderRefusal::Places(MAX_PLACES + 1))
        );
    }
}
