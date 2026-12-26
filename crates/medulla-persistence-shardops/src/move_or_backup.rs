//! A backup and an online move of a graph exclude each other (`MEDULLA-DURABLE-KERNEL-R862.10.1`): a
//! bundle that holds the state of a move can not be restored.
//!
//! No stored file is deleted during a backup either (`MEDULLA-DURABLE-KERNEL-R862.17`): the records
//! of the bundle are copied first and the files they name last.

use std::sync::{Arc, Mutex, MutexGuard};

use medulla_kernel::lock_recovery::LockRecovery;
use medulla_method_contract::contract::ServerErrorCode;

/// The moves and backups that run in this process.
#[derive(Debug, Default)]
struct Running {
    moves: usize,
    backups: usize,
    deletions: usize,
}

/// How often a backup looks whether the running deletion of files has ended.
const DELETION_POLL: std::time::Duration = std::time::Duration::from_millis(20);

/// Lets several moves or several backups run, never a move and a backup together.
#[derive(Debug, Clone, Default)]
pub struct MoveOrBackup(Arc<Mutex<Running>>);

/// A running move. Every task of the move holds a clone.
#[derive(Debug, Clone)]
pub struct RunningMove {
    _held: Arc<Held>,
}

/// A running deletion of stored files.
#[derive(Debug)]
pub struct RunningDeletion {
    _held: Held,
}

/// A running backup.
#[derive(Debug)]
pub struct RunningBackup {
    _held: Held,
}

#[derive(Debug)]
struct Held {
    running: MoveOrBackup,
    release: fn(&mut Running),
}

impl Drop for Held {
    fn drop(&mut self) {
        (self.release)(&mut self.running.lock());
    }
}

impl MoveOrBackup {
    fn lock(&self) -> MutexGuard<'_, Running> {
        self.0.lock_recovering("the running moves and backups")
    }

    /// Start a move, or refuse it while a backup runs.
    pub fn start_move(&self) -> Result<RunningMove, String> {
        let mut running = self.lock();
        if running.backups > 0 {
            return Err(format!(
                "{}: a backup is running; repeat the move after it",
                ServerErrorCode::BackupRunning.as_str()
            ));
        }
        running.moves += 1;
        let held = Held {
            running: self.clone(),
            release: |running| running.moves -= 1,
        };
        Ok(RunningMove {
            _held: Arc::new(held),
        })
    }

    /// Start to delete stored files that nothing holds, or refuse it while a backup runs.
    pub fn start_deletion(&self) -> Result<RunningDeletion, String> {
        let mut running = self.lock();
        if running.backups > 0 {
            return Err(format!(
                "{}: a backup is running; repeat the deletion of unused files after it",
                ServerErrorCode::BackupRunning.as_str()
            ));
        }
        running.deletions += 1;
        let held = Held {
            running: self.clone(),
            release: |running| running.deletions -= 1,
        };
        Ok(RunningDeletion { _held: held })
    }

    /// Start a backup, or refuse it while a move runs. It waits for the end of a deletion of files,
    /// which is one transaction.
    pub fn start_backup(&self) -> Result<RunningBackup, String> {
        let mut running = self.lock();
        while running.deletions > 0 {
            drop(running);
            std::thread::sleep(DELETION_POLL);
            running = self.lock();
        }
        if running.moves > 0 {
            return Err("a graph is being moved between shards".to_string());
        }
        running.backups += 1;
        let held = Held {
            running: self.clone(),
            release: |running| running.backups -= 1,
        };
        Ok(RunningBackup { _held: held })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: MEDULLA-DURABLE-KERNEL-R862.17
    #[test]
    fn no_file_is_deleted_while_a_backup_runs() {
        let running = MoveOrBackup::default();
        let deletion = running.start_deletion().unwrap();
        let waiting = running.clone();
        let backup = std::thread::spawn(move || waiting.start_backup());
        std::thread::sleep(DELETION_POLL * 3);
        assert!(!backup.is_finished(), "the backup waits for the deletion");
        drop(deletion);
        let backup =
            medulla_kernel::test_rendezvous::join_bounded(backup, "the waiting backup").unwrap();
        let refused = running.start_deletion().unwrap_err();
        assert!(refused.starts_with("BACKUP_RUNNING"), "{refused}");
        drop(backup);
        assert!(running.start_deletion().is_ok());
    }
}
