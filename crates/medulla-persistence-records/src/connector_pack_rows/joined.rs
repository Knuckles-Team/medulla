//! Imports of packs that are ready at the same time share one durable commit.
//!
//! The first import that finds nobody committing commits for all that wait, itself included; the
//! others wait for their answer. While it commits, further imports gather for the next commit,
//! so a commit is never delayed to wait for company (MEDULLA-TYPED-PACKS-R041.6).

use std::collections::HashMap;

use medulla_catalog_types::connector_pack::PackImportResult;
use parking_lot::{Condvar, Mutex};

use super::admitted::PackWriteJob;
use crate::agent_library::AgentLibraryStore;

type Job = Box<dyn PackWriteJob<PackImportResult>>;
type Answer = Result<PackImportResult, String>;

/// How many imports one commit holds at most. Each batch has its own write budget; this bounds
/// what one transaction keeps in memory and how long another write of the library waits.
const JOINED_AT_MOST: usize = 16;

/// The imports of one library that wait for a commit, and the answers nobody took yet.
#[derive(Default)]
pub(crate) struct JoinedImports {
    state: Mutex<State>,
    answered: Condvar,
}

#[derive(Default)]
struct State {
    next_ticket: u64,
    waiting: Vec<(u64, Job)>,
    committing: bool,
    answers: HashMap<u64, Answer>,
    /// How many imports the last commit was given.
    #[cfg(any(test, feature = "test-support"))]
    last_commit: usize,
}

impl State {
    /// The oldest waiting imports of one tenant, in their order.
    fn take(&mut self) -> Vec<(u64, Job)> {
        let Some(tenant) = self
            .waiting
            .first()
            .map(|(_, job)| job.context().tenant_id.clone())
        else {
            return Vec::new();
        };
        let mut taken = Vec::new();
        let mut kept = Vec::new();
        for (ticket, job) in std::mem::take(&mut self.waiting) {
            if taken.len() < JOINED_AT_MOST && job.context().tenant_id == tenant {
                taken.push((ticket, job));
            } else {
                kept.push((ticket, job));
            }
        }
        self.waiting = kept;
        taken
    }
}

/// The turn of one committing import. Dropped without answers, by a panic, it says so to the
/// imports it had taken, so none of them waits for ever.
struct Turn<'a> {
    imports: &'a JoinedImports,
    tickets: Vec<u64>,
    answers: Vec<Answer>,
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        let mut answers = std::mem::take(&mut self.answers).into_iter();
        let mut state = self.imports.state.lock();
        for ticket in &self.tickets {
            let answer = answers.next().unwrap_or_else(|| {
                Err(
                    "the joined commit of this import ended without an answer; repeat the import"
                        .to_string(),
                )
            });
            state.answers.insert(*ticket, answer);
        }
        state.committing = false;
        drop(state);
        self.imports.answered.notify_all();
    }
}

impl AgentLibraryStore {
    /// Commit one import, together with those that wait at the same time. The answer comes when
    /// the rows of this import are durable or it was refused.
    pub fn commit_joined_import(&self, job: Box<dyn PackWriteJob<PackImportResult>>) -> Answer {
        let imports = &self.joined_imports;
        let mut state = imports.state.lock();
        let ticket = state.next_ticket;
        state.next_ticket += 1;
        state.waiting.push((ticket, job));
        loop {
            if let Some(answer) = state.answers.remove(&ticket) {
                return answer;
            }
            if state.committing {
                imports.answered.wait(&mut state);
                continue;
            }
            state.committing = true;
            let (tickets, jobs): (Vec<u64>, Vec<Job>) = state.take().into_iter().unzip();
            #[cfg(any(test, feature = "test-support"))]
            {
                state.last_commit = jobs.len();
            }
            drop(state);
            let mut turn = Turn {
                imports,
                tickets,
                answers: Vec::new(),
            };
            turn.answers = self.commit_pack_writes(&jobs);
            drop(turn);
            state = imports.state.lock();
        }
    }
}

/// Holds back the commit of the imports, so that a test decides which of them meet in one.
#[cfg(any(test, feature = "test-support"))]
pub struct HeldImports<'a>(&'a JoinedImports);

#[cfg(any(test, feature = "test-support"))]
impl HeldImports<'_> {
    /// How many imports wait for the commit.
    pub fn waiting(&self) -> usize {
        self.0.state.lock().waiting.len()
    }
}

#[cfg(any(test, feature = "test-support"))]
impl Drop for HeldImports<'_> {
    fn drop(&mut self) {
        self.0.state.lock().committing = false;
        self.0.answered.notify_all();
    }
}

#[cfg(any(test, feature = "test-support"))]
impl AgentLibraryStore {
    /// Let imports gather until the answer is dropped. The caller makes sure none commits.
    pub fn hold_joined_imports(&self) -> HeldImports<'_> {
        let mut state = self.joined_imports.state.lock();
        assert!(!state.committing, "an import commits already");
        state.committing = true;
        drop(state);
        HeldImports(&self.joined_imports)
    }

    /// How many imports the last commit was given.
    pub fn last_joined_commit(&self) -> usize {
        self.joined_imports.state.lock().last_commit
    }
}

#[cfg(test)]
mod tests;
