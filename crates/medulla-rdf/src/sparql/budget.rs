//! What one read may hold in memory (MEDULLA-FEDERATED-QUERY-R768.4).

use std::cell::Cell;

use super::{Binding, Solution};

/// The refusal of a read that would hold more than its budget.
pub const READ_TOO_LARGE: &str = "SPARQL_READ_TOO_LARGE";
/// The budget of a read whose caller sets none: the default of the setting [`READ_MAX_SETTING`].
pub const READ_MAX_BYTES: u64 = 1 << 30;
/// The setting that holds the budget of a read.
pub const READ_MAX_SETTING: &str = "sparql.read_max_bytes";

/// The bytes that the steps of one query hold together.
pub(super) struct ReadBudget {
    limit: u64,
    held: Cell<u64>,
    steps: Cell<u64>,
}

/// The end of a query nobody waits for. The caller that asked for it drops the text.
const ENDED: &str = "the query was ended";
/// How much work is done between two looks at the request.
const LOOK_AFTER: u64 = 1_024;

impl ReadBudget {
    pub(super) fn of(limit: u64) -> Self {
        Self {
            limit,
            held: Cell::new(0),
            steps: Cell::new(0),
        }
    }

    /// Count `work` more, a solution handed on or two compared, and end the query when its request
    /// is over.
    pub(super) fn go_on(&self, work: usize) -> Result<(), String> {
        let done = self.steps.get();
        let now = done.wrapping_add(work as u64);
        self.steps.set(now);
        match done / LOOK_AFTER != now / LOOK_AFTER
            && medulla_semantic_index::interrupt::requested()
        {
            true => Err(ENDED.to_string()),
            false => Ok(()),
        }
    }

    /// What all steps hold now.
    #[cfg(test)]
    pub(super) fn now(&self) -> u64 {
        self.held.get()
    }

    /// What `step` holds; it counts until the answer is dropped.
    pub(super) fn share(&self, step: &'static str) -> Share<'_> {
        Share {
            budget: self,
            step,
            bytes: Cell::new(0),
        }
    }
}

/// The part of the budget one step holds.
pub(super) struct Share<'b> {
    budget: &'b ReadBudget,
    step: &'static str,
    bytes: Cell<u64>,
}

impl Share<'_> {
    /// Count `bytes` more, or refuse the query.
    pub(super) fn hold(&self, bytes: usize) -> Result<(), String> {
        self.budget.go_on(1)?;
        let held = self.budget.held.get().saturating_add(bytes as u64);
        if held > self.budget.limit {
            return Err(format!(
                "{READ_TOO_LARGE}: {} would take the memory of this query above {} bytes (setting {READ_MAX_SETTING})",
                self.step, self.budget.limit
            ));
        }
        self.budget.held.set(held);
        self.bytes.set(self.bytes.get() + bytes as u64);
        Ok(())
    }

    /// Count what is held until the query ends.
    pub(super) fn until_the_end(self) {
        std::mem::forget(self);
    }

    pub(super) fn hold_solution(&self, solution: &Solution) -> Result<(), String> {
        self.hold(solution_bytes(solution))
    }
}

impl Drop for Share<'_> {
    fn drop(&mut self) {
        let held = self.budget.held.get();
        self.budget.held.set(held.saturating_sub(self.bytes.get()));
    }
}

/// The bytes of a map with its terms, as the allocator hands them out.
pub(super) fn solution_bytes(solution: &Solution) -> usize {
    let places = match solution.capacity() {
        0 => 0,
        entries => (entries * 8 / 7).next_power_of_two(),
    };
    let entry = std::mem::size_of::<(String, Binding)>() + 1;
    let terms: usize = solution
        .iter()
        .map(|(name, term)| text_bytes(name) + term_bytes(term))
        .sum();
    std::mem::size_of::<Solution>() + places * entry + terms
}

/// The bytes a term holds beside its own place.
pub(super) fn term_bytes(term: &Binding) -> usize {
    match term {
        Binding::Iri(text) | Binding::Blank(text) => text_bytes(text),
        Binding::Literal(literal) => {
            text_bytes(&literal.lexical)
                + text_bytes(&literal.datatype)
                + literal.language.as_deref().map_or(0, text_bytes)
        }
        Binding::Triple(terms) => {
            std::mem::size_of_val(&**terms) + terms.iter().map(term_bytes).sum::<usize>()
        }
    }
}

/// The bytes of a text and of the block that holds it.
pub(super) fn text_bytes(text: &str) -> usize {
    text.len() + 16
}
