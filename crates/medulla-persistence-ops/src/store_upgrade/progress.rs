//! Progress lines of a check or an upgrade that takes long.

use std::sync::mpsc;
use std::time::{Duration, Instant};

use super::discover::StoreFile;

/// How long a step may stay silent.
const SILENCE: Duration = Duration::from_secs(10);

/// Run `work` on `store`. A line says what starts and how large the store is, another one follows
/// every ten seconds, and the last one says how long it took.
pub(super) fn told<T>(
    doing: &str,
    store: &StoreFile,
    say: fn(&str),
    work: impl FnOnce() -> T,
) -> T {
    let mib = std::fs::metadata(&store.path).map_or(0, |file| file.len()) / (1024 * 1024);
    let name = &store.name;
    say(&format!("store migration: {doing} {name} ({mib} MiB)"));
    let started = Instant::now();
    let done = std::thread::scope(|scope| {
        let (finished, wait) = mpsc::sync_channel::<()>(1);
        scope.spawn(move || {
            while wait.recv_timeout(SILENCE) == Err(mpsc::RecvTimeoutError::Timeout) {
                let seconds = started.elapsed().as_secs();
                say(&format!(
                    "store migration: {doing} {name}, {seconds} s so far"
                ));
            }
        });
        let done = work();
        drop(finished);
        done
    });
    let seconds = started.elapsed().as_secs_f64();
    say(&format!(
        "store migration: {doing} {name} took {seconds:.1} s"
    ));
    done
}
