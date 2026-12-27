//! The most work one call of a graph algorithm may ask for (MEDULLA-FEDERATED-QUERY-R770).
//!
//! The limits come from the configuration. Every door to an algorithm asks here before it starts,
//! and a call over a limit is refused with the limit in the answer. Nothing is cut short in
//! silence.

use std::sync::OnceLock;

use medulla_graph_core::graph::GraphView;

/// The limits one process applies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorkLimits {
    /// Most rounds of an algorithm, and most columns of an embedding it makes.
    pub rounds: usize,
    /// Most steps of a shortest-path centrality: nodes times nodes and edges together.
    pub path_steps: u64,
    /// Most matches one pattern search returns.
    pub matches: usize,
    /// Most steps one pattern search takes.
    pub match_steps: usize,
    /// Most nodes of a pattern. The search goes one level deeper for each.
    pub pattern_nodes: usize,
    /// Most bytes one mining call holds.
    pub mining_bytes: u64,
    /// Most steps one mining call takes.
    pub mining_steps: u64,
}

impl Default for WorkLimits {
    fn default() -> Self {
        Self {
            rounds: 10_000,
            path_steps: 10_000_000_000,
            matches: 100_000,
            match_steps: 100_000_000,
            pattern_nodes: 256,
            mining_bytes: 512 << 20,
            mining_steps: 200_000_000_000,
        }
    }
}

static INSTALLED: OnceLock<WorkLimits> = OnceLock::new();

/// Set the limits of this process, once at startup.
pub fn install_work_limits(limits: WorkLimits) {
    let _ = INSTALLED.set(limits);
}

/// The limits of this process.
pub fn work_limits() -> WorkLimits {
    INSTALLED.get().copied().unwrap_or_default()
}

/// Admit `asked` of `what`; `setting` is the one that holds `most`.
fn within(asked: u64, most: u64, what: &str, setting: &str) -> Result<(), String> {
    if asked <= most {
        return Ok(());
    }
    Err(format!(
        "ALGORITHM_LIMIT_EXCEEDED: the call asks for {asked} {what}, more than {most} \
         ({setting})"
    ))
}

impl WorkLimits {
    /// Admit `rounds`, which the caller gave as `name`.
    pub fn admit_rounds(&self, rounds: usize, name: &str) -> Result<(), String> {
        within(
            rounds as u64,
            self.rounds as u64,
            name,
            "graph.algorithm_rounds",
        )
    }

    /// Admit a centrality that walks from every one of `nodes` over `edges`.
    pub fn admit_paths(&self, nodes: usize, edges: usize) -> Result<(), String> {
        let steps = (nodes as u64).saturating_mul((nodes as u64).saturating_add(edges as u64));
        within(
            steps,
            self.path_steps,
            "steps over nodes and edges",
            "graph.path_steps",
        )
    }

    /// [`Self::admit_paths`] of a whole graph.
    pub fn admit_paths_of(&self, view: &GraphView) -> Result<(), String> {
        self.admit_paths(view.node_map.len(), view.graph.edge_count())
    }

    /// Admit a pattern search; `0` asks for the engine's own number.
    pub fn admit_match(
        &self,
        pattern_nodes: usize,
        matches: usize,
        steps: usize,
    ) -> Result<(), String> {
        within(
            pattern_nodes as u64,
            self.pattern_nodes as u64,
            "pattern nodes",
            "graph.pattern_nodes",
        )?;
        within(
            matches as u64,
            self.matches as u64,
            "matches",
            "graph.pattern_matches",
        )?;
        within(
            steps as u64,
            self.match_steps as u64,
            "match steps",
            "graph.pattern_steps",
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: MEDULLA-FEDERATED-QUERY-R770
    #[test]
    fn a_call_at_a_limit_runs_and_one_over_it_is_refused_with_the_limit() {
        let limits = WorkLimits {
            rounds: 10,
            path_steps: 60,
            matches: 5,
            match_steps: 50,
            pattern_nodes: 3,
            ..WorkLimits::default()
        };
        assert_eq!(limits.admit_rounds(10, "iterations"), Ok(()));
        assert_eq!(limits.admit_paths(6, 4), Ok(()));
        assert_eq!(limits.admit_match(3, 5, 50), Ok(()));
        assert_eq!(limits.admit_match(3, 0, 0), Ok(()));
        for refused in [
            limits.admit_rounds(11, "iterations"),
            limits.admit_paths(6, 5),
            limits.admit_paths(usize::MAX, usize::MAX),
            limits.admit_match(4, 5, 50),
            limits.admit_match(3, 6, 50),
            limits.admit_match(3, 5, 51),
        ] {
            let refused = refused.unwrap_err();
            assert!(
                refused.starts_with("ALGORITHM_LIMIT_EXCEEDED: ") && refused.contains("(graph."),
                "{refused}"
            );
        }
    }
}
