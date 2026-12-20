//! Runtime worker statistics (MEDULLA-OBSERVE-R006.3).
//!
//! [`RuntimeSampler::snapshot`] reads `Handle::metrics()` and reports, per tokio worker, the
//! busy duration, the busy ratio over the last window and the park count, plus the global
//! queue depth and the worker count. A worker whose busy ratio is at
//! least the spin threshold (`observe.worker_spin_busy_ratio`) across two consecutive windows
//! is flagged `spinning`.
//!
//! A window is the time between two roll points: a snapshot rolls the window when at least
//! the window length has passed since the last roll, so the ratio is exact however often the
//! section is read. Only metrics tokio stabilizes are read: the worker count, the global queue
//! depth, each worker's total busy duration and park count. Metrics that need
//! `tokio_unstable` (local queue depth, blocking-pool counts) are not reported at all.
//!
//! Tokio adds a worker's busy time only when the worker ends a batch of polls, so a task that
//! never yields (the spinning loop this section exists to find) adds nothing while it spins.
//! On Linux the sampler therefore also reads the CPU time of the runtime's worker threads from
//! `/proc/self/task` and reports, per worker, the larger of the two busy ratios. The stable
//! metrics do not name a worker's thread, so threads map to workers in thread-id order (the
//! order tokio starts them); when the process holds more worker threads than this runtime has
//! workers (several runtimes), the busiest threads are reported.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use parking_lot::Mutex;

/// The default window length.
pub const DEFAULT_WINDOW: Duration = Duration::from_secs(1);
/// The default `observe.worker_spin_busy_ratio`.
pub const DEFAULT_SPIN_BUSY_RATIO: f64 = 0.9;

/// One worker's row.
#[derive(Clone, Debug, PartialEq)]
pub struct WorkerRow {
    /// The worker's index.
    pub index: usize,
    /// Total time the worker spent running tasks, in milliseconds.
    pub busy_ms: u64,
    /// The fraction of the last window the worker was busy, in `0.0..=1.0`.
    pub busy_ratio: f64,
    /// How many times the worker parked.
    pub parks: u64,
    /// Busy at or above the spin threshold across two windows.
    pub spinning: bool,
}

/// A reading of the whole runtime.
#[derive(Clone, Debug, PartialEq)]
pub struct RuntimeSnapshot {
    /// One row per worker, ascending by index.
    pub workers: Vec<WorkerRow>,
    /// Tasks in the global queue.
    pub global_queue_depth: usize,
}

/// The thread names (the Linux `comm`, 15 characters at most) of tokio's runtime workers.
const WORKER_THREAD_PREFIXES: [&str; 2] = ["tokio-rt-worker", "tokio-runtime-w"];
/// Linux `USER_HZ`: the unit of the CPU times in `/proc/<pid>/task/<tid>/stat`.
const CLOCK_TICKS_PER_SECOND: f64 = 100.0;

/// Total CPU time (user plus system) of each runtime worker thread, by thread id, ascending.
#[cfg(target_os = "linux")]
fn worker_thread_cpu() -> Vec<(u32, Duration)> {
    let Ok(entries) = std::fs::read_dir("/proc/self/task") else {
        return Vec::new();
    };
    let mut threads = Vec::new();
    for entry in entries.flatten() {
        let Some(tid) = entry
            .file_name()
            .to_str()
            .and_then(|t| t.parse::<u32>().ok())
        else {
            continue;
        };
        let Ok(comm) = std::fs::read_to_string(entry.path().join("comm")) else {
            continue;
        };
        if !WORKER_THREAD_PREFIXES
            .iter()
            .any(|prefix| comm.trim().starts_with(prefix))
        {
            continue;
        }
        let Ok(stat) = std::fs::read_to_string(entry.path().join("stat")) else {
            continue;
        };
        // The command is in parentheses and may hold spaces: the fields count from its end.
        let Some((_, rest)) = stat.rsplit_once(')') else {
            continue;
        };
        let fields: Vec<&str> = rest.split_whitespace().collect();
        // After the command: state is field 0, utime is 11 and stime is 12.
        let ticks = |i: usize| fields.get(i).and_then(|v| v.parse::<f64>().ok());
        if let (Some(user), Some(system)) = (ticks(11), ticks(12)) {
            threads.push((
                tid,
                Duration::from_secs_f64((user + system) / CLOCK_TICKS_PER_SECOND),
            ));
        }
    }
    threads.sort_by_key(|(tid, _)| *tid);
    threads
}

#[cfg(not(target_os = "linux"))]
fn worker_thread_cpu() -> Vec<(u32, Duration)> {
    Vec::new()
}

/// The busy ratio of each runtime worker thread over `wall`, by thread id, ascending.
fn cpu_ratios(
    now: &[(u32, Duration)],
    start: &HashMap<u32, Duration>,
    wall: f64,
) -> Vec<(u32, f64)> {
    now.iter()
        .map(|(tid, cpu)| {
            let before = start.get(tid).copied().unwrap_or(*cpu);
            let ratio = if wall <= 0.0 {
                0.0
            } else {
                (cpu.saturating_sub(before).as_secs_f64() / wall).clamp(0.0, 1.0)
            };
            (*tid, ratio)
        })
        .collect()
}

/// The thread ratios as one ratio per worker: in thread-id order when the counts match, else
/// the busiest threads first.
fn per_worker(mut threads: Vec<(u32, f64)>, workers: usize) -> Vec<f64> {
    if threads.len() != workers {
        threads.sort_by(|a, b| b.1.total_cmp(&a.1));
    }
    let mut ratios: Vec<f64> = threads.into_iter().map(|(_, ratio)| ratio).collect();
    ratios.resize(workers, 0.0);
    ratios
}

/// Whether the worker at `index` is spinning: its busy ratio is at least `spin` in the last
/// window and in the one before it. Pure over the two window readings, so the rule is proven
/// with given samples and no clock.
pub fn is_spinning(
    last: Option<&[f64]>,
    previous: Option<&[f64]>,
    index: usize,
    spin: f64,
) -> bool {
    match (last, previous) {
        (Some(last), Some(previous)) => {
            last.get(index).is_some_and(|ratio| *ratio >= spin)
                && previous.get(index).is_some_and(|ratio| *ratio >= spin)
        }
        _ => false,
    }
}

struct State {
    started: Instant,
    cpu_at_start: HashMap<u32, Duration>,
    busy_at_start: Vec<Duration>,
    last: Option<Vec<f64>>,
    previous: Option<Vec<f64>>,
}

/// Samples the runtime and keeps the window state the ratios need.
pub struct RuntimeSampler {
    window: Duration,
    spin_ratio_bits: AtomicU64,
    state: Mutex<Option<State>>,
}

impl Default for RuntimeSampler {
    fn default() -> Self {
        Self::new()
    }
}

impl RuntimeSampler {
    /// A sampler with the default window and spin threshold.
    pub fn new() -> Self {
        Self::with_window(DEFAULT_WINDOW)
    }

    /// A sampler whose window is `window`.
    pub fn with_window(window: Duration) -> Self {
        Self {
            window,
            spin_ratio_bits: AtomicU64::new(DEFAULT_SPIN_BUSY_RATIO.to_bits()),
            state: Mutex::new(None),
        }
    }

    /// Set `observe.worker_spin_busy_ratio`.
    pub fn set_spin_busy_ratio(&self, ratio: f64) {
        self.spin_ratio_bits
            .store(ratio.to_bits(), Ordering::Relaxed);
    }

    fn spin_busy_ratio(&self) -> f64 {
        f64::from_bits(self.spin_ratio_bits.load(Ordering::Relaxed))
    }

    /// Read the runtime behind `handle`.
    pub fn snapshot(&self, handle: &tokio::runtime::Handle) -> RuntimeSnapshot {
        let metrics = handle.metrics();
        let workers = metrics.num_workers();
        let busy: Vec<Duration> = (0..workers)
            .map(|index| metrics.worker_total_busy_duration(index))
            .collect();
        let now = Instant::now();
        let cpu_now = worker_thread_cpu();
        let spin = self.spin_busy_ratio();
        let mut guard = self.state.lock();
        let state = guard.get_or_insert_with(|| State {
            started: now,
            cpu_at_start: cpu_now.iter().copied().collect(),
            busy_at_start: busy.clone(),
            last: None,
            previous: None,
        });
        if state.busy_at_start.len() != workers {
            *state = State {
                started: now,
                cpu_at_start: cpu_now.iter().copied().collect(),
                busy_at_start: busy.clone(),
                last: None,
                previous: None,
            };
        }
        let elapsed = now.duration_since(state.started);
        let ratios_over = |state: &State| -> Vec<f64> {
            let wall = elapsed.as_secs_f64();
            let cpu = per_worker(cpu_ratios(&cpu_now, &state.cpu_at_start, wall), workers);
            busy.iter()
                .zip(&state.busy_at_start)
                .zip(cpu)
                .map(|((now_busy, start_busy), cpu_ratio)| {
                    let tokio_ratio = if wall <= 0.0 {
                        0.0
                    } else {
                        (now_busy.saturating_sub(*start_busy).as_secs_f64() / wall).clamp(0.0, 1.0)
                    };
                    tokio_ratio.max(cpu_ratio)
                })
                .collect()
        };
        if elapsed >= self.window {
            let ratios = ratios_over(state);
            state.previous = state.last.take();
            state.last = Some(ratios);
            state.started = now;
            state.busy_at_start = busy.clone();
            state.cpu_at_start = cpu_now.iter().copied().collect();
        }
        let reported = match &state.last {
            Some(last) => last.clone(),
            None => ratios_over(state),
        };
        let rows = (0..workers)
            .map(|index| {
                let ratio = reported[index];
                let spinning = is_spinning(
                    state.last.as_deref(),
                    state.previous.as_deref(),
                    index,
                    spin,
                );
                WorkerRow {
                    index,
                    busy_ms: busy[index].as_millis() as u64,
                    busy_ratio: ratio,
                    parks: metrics.worker_park_count(index),
                    spinning,
                }
            })
            .collect();
        RuntimeSnapshot {
            workers: rows,
            global_queue_depth: metrics.global_queue_depth(),
        }
    }
}
