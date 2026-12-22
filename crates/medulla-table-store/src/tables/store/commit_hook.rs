//! Test seam: hold a commit at a boundary while another session runs.

use super::{SqlMutationCrashpoint, TableStore};
use parking_lot::Mutex;

type Hook = Box<dyn FnOnce() + Send>;

/// What runs once when the next commit reaches a boundary. `BeforeCommit` is after the commit
/// recorded its write set and before its rows are committed; `AfterCommitBeforeAck` is after
/// its commit point and before a `BEGIN` can pin its sequence.
#[derive(Default)]
pub(super) struct CommitHook(Mutex<Option<(SqlMutationCrashpoint, Hook)>>);

impl std::fmt::Debug for CommitHook {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("CommitHook")
    }
}

impl CommitHook {
    pub(super) fn run(&self, reached: SqlMutationCrashpoint) {
        let hook = self.0.lock().take_if(|(point, _)| *point == reached);
        if let Some((_, hook)) = hook {
            hook();
        }
    }
}

impl TableStore {
    /// Run `hook` inside the next commit of this store, when it reaches `point`.
    pub fn hold_next_commit_for_test(
        &self,
        point: SqlMutationCrashpoint,
        hook: impl FnOnce() + Send + 'static,
    ) {
        *self.commit_hook.0.lock() = Some((point, Box::new(hook)));
    }
}
