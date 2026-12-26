//! Imports of packs that are ready at the same time share one durable commit.
//!
//! The first import that finds nobody committing commits for all that wait, itself included; the
//! others wait for their answer. While it commits, further imports gather for the next commit,
//! so a commit is never delayed to wait for company (MEDULLA-TYPED-PACKS-R041.6).

use std::collections::BTreeMap;

use medulla_catalog_types::connector_pack::joined_import::{
    JoinedImportEvent, JoinedImportState, JOINED_IMPORT_MACHINE,
};
use medulla_catalog_types::connector_pack::PackImportResult;
use medulla_method_contract::transition_refused::TransitionRefused;
use parking_lot::{Condvar, Mutex};

use super::admitted::PackWriteJob;
use crate::agent_library::AgentLibraryStore;

type Job = Box<dyn PackWriteJob<PackImportResult>>;
type Answer = Result<PackImportResult, String>;

/// How many imports one commit holds at most. Each batch has its own write budget; this bounds
/// what one transaction keeps in memory and how long another write of the library waits.
const JOINED_AT_MOST: usize = 16;

/// The imports of one library that are not answered yet, or whose answer nobody took.
#[derive(Default)]
pub(crate) struct JoinedImports {
    state: Mutex<State>,
    answered: Condvar,
}

/// One import. What it carries follows from where it stands: a waiting one its write, an
/// answered one its answer.
struct Import {
    state: JoinedImportState,
    job: Option<Job>,
    answer: Option<Answer>,
}

impl Import {
    /// Move the import by `event`.
    fn step(&mut self, event: JoinedImportEvent) -> Result<(), TransitionRefused> {
        self.state = self.state.apply(event)?;
        Ok(())
    }
}

#[derive(Default)]
struct State {
    next_ticket: u64,
    /// By ticket, so the oldest comes first.
    imports: BTreeMap<u64, Import>,
    /// How many imports the last commit was given.
    #[cfg(any(test, feature = "test-support"))]
    last_commit: usize,
    /// A test holds the next commit back.
    #[cfg(any(test, feature = "test-support"))]
    held: bool,
}

impl State {
    /// Whether an import may commit now: one commit at a time.
    fn free(&self) -> bool {
        #[cfg(any(test, feature = "test-support"))]
        if self.held {
            return false;
        }
        let mut imports = self.imports.values();
        !imports.any(|import| import.state == JoinedImportState::Committing)
    }

    /// Take the oldest waiting imports of one tenant, in their order.
    fn take(&mut self) -> Result<Vec<(u64, Job)>, TransitionRefused> {
        let mut taken = Vec::new();
        let mut tenant = None;
        for (ticket, import) in &mut self.imports {
            let Some(of) = import.job.as_ref().map(|job| &job.context().tenant_id) else {
                continue;
            };
            if taken.len() == JOINED_AT_MOST || tenant.get_or_insert_with(|| of.clone()) != of {
                continue;
            }
            import.step(JoinedImportEvent::Take)?;
            taken.extend(import.job.take().map(|job| (*ticket, job)));
        }
        Ok(taken)
    }

    /// Answer an import that a commit took.
    fn answer(&mut self, ticket: u64, answer: Option<Answer>) {
        let Some(import) = self.imports.get_mut(&ticket) else {
            return;
        };
        let event = if answer.is_some() {
            JoinedImportEvent::Answer
        } else {
            JoinedImportEvent::Abandon
        };
        let abandoned = || {
            Err(
                "the joined commit of this import ended without an answer; repeat the import"
                    .to_string(),
            )
        };
        // An import that is answered keeps the first answer; the machine refuses another one.
        if import.step(event).is_ok() {
            import.answer = Some(answer.unwrap_or_else(abandoned));
        }
    }

    /// Hand the answer of an import out. It is forgotten then.
    fn hand_out(&mut self, ticket: u64) -> Option<Answer> {
        let answer = self.imports.get_mut(&ticket)?.answer.take()?;
        self.imports.remove(&ticket);
        Some(answer)
    }
}

/// The turn of one committing import. Dropped without answers, by a panic, it says so to the
/// imports it had taken, so none of them waits for ever.
struct Turn<'a> {
    imports: &'a JoinedImports,
    /// The import whose caller commits. A panic takes the caller, so nobody asks for its answer.
    own: u64,
    tickets: Vec<u64>,
    answers: Vec<Answer>,
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        let mut answers = std::mem::take(&mut self.answers).into_iter();
        let mut state = self.imports.state.lock();
        for ticket in &self.tickets {
            state.answer(*ticket, answers.next());
        }
        if std::thread::panicking() {
            state.hand_out(self.own);
        }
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
        let import = Import {
            state: JOINED_IMPORT_MACHINE.initial,
            job: Some(job),
            answer: None,
        };
        state.imports.insert(ticket, import);
        loop {
            if let Some(answer) = state.hand_out(ticket) {
                return answer;
            }
            if !state.free() {
                imports.answered.wait(&mut state);
                continue;
            }
            let taken = state.take().map_err(|refused| refused.to_string())?;
            let (tickets, jobs): (Vec<u64>, Vec<Job>) = taken.into_iter().unzip();
            #[cfg(any(test, feature = "test-support"))]
            {
                state.last_commit = jobs.len();
            }
            drop(state);
            let mut turn = Turn {
                imports,
                own: ticket,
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
        let state = self.0.state.lock();
        let waiting = |import: &&Import| import.state == JoinedImportState::Waiting;
        state.imports.values().filter(waiting).count()
    }
}

#[cfg(any(test, feature = "test-support"))]
impl Drop for HeldImports<'_> {
    fn drop(&mut self) {
        self.0.state.lock().held = false;
        self.0.answered.notify_all();
    }
}

#[cfg(any(test, feature = "test-support"))]
impl AgentLibraryStore {
    /// Let imports gather until the answer is dropped. The caller makes sure none commits.
    pub fn hold_joined_imports(&self) -> HeldImports<'_> {
        let mut state = self.joined_imports.state.lock();
        assert!(state.free(), "an import commits already");
        state.held = true;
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
