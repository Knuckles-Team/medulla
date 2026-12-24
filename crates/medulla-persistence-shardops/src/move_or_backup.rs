//! A backup and an online move of a graph exclude each other (`MEDULLA-DURABLE-KERNEL-R862.10.1`): a
//! bundle that holds the state of a move can not be restored.

use std::sync::{Arc, Mutex, MutexGuard};

use medulla_kernel::lock_recovery::LockRecovery;
use medulla_types_contract::contract::ServerErrorCode;

/// The moves and backups that run in this process.
#[derive(Debug, Default)]
struct Running {
    moves: usize,
    backups: usize,
}

/// Lets several moves or several backups run, never a move and a backup together.
#[derive(Debug, Clone, Default)]
pub struct MoveOrBackup(Arc<Mutex<Running>>);

/// A running move. Every task of the move holds a clone.
#[derive(Debug, Clone)]
pub struct RunningMove {
    _held: Arc<Held>,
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

    /// Start a backup, or refuse it while a move runs.
    pub fn start_backup(&self) -> Result<RunningBackup, String> {
        let mut running = self.lock();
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
