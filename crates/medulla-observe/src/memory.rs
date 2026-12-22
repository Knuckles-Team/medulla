//! Memory the allocator keeps after the engine freed it (MEDULLA-DURABLE-KERNEL-R086.15).
//!
//! glibc keeps freed memory in one arena per group of threads. After a large load the process
//! then stays much larger than what it holds. [`GiveBack::when_due`] returns the free pages to
//! the system, but only after the process grew by a quarter, and by at least [`MIN_GROWTH`],
//! since the last time. A steady server never pays for it.
//!
//! The call holds the lock of one arena at a time. A thread that allocates from that arena waits
//! meanwhile, so it belongs in a background sweep and never in a request.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// The least growth in bytes since the last time that makes giving back worth its cost.
pub const MIN_GROWTH: u64 = 256 * 1024 * 1024;

/// What one call gave back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GivenBack {
    /// Resident bytes before the call.
    pub before: u64,
    /// Resident bytes after the call.
    pub after: u64,
    /// How long the call took.
    pub took: Duration,
}

/// Decides when memory is given back. The process has one; tests build their own.
#[derive(Debug, Default)]
pub struct GiveBack {
    /// Resident bytes after the last call, or the smallest size seen since.
    floor: AtomicU64,
}

impl GiveBack {
    /// One that has not given anything back.
    pub const fn new() -> Self {
        Self {
            floor: AtomicU64::new(0),
        }
    }

    /// Whether a process of `resident` bytes grew enough since the last time.
    fn due(&self, resident: u64) -> bool {
        let floor = self
            .floor
            .fetch_min(resident, Ordering::Relaxed)
            .min(resident);
        resident - floor >= MIN_GROWTH.max(floor / 4)
    }

    /// Give the free pages back when the process grew enough since the last time. `None` when
    /// it did not, or on a system without glibc. Blocking: call it off the async workers.
    pub fn when_due(&self) -> Option<GivenBack> {
        let before = resident_bytes()?;
        if !self.due(before) {
            return None;
        }
        let started = Instant::now();
        if !release_free_pages() {
            return None;
        }
        let took = started.elapsed();
        let after = resident_bytes()?;
        self.floor.store(after, Ordering::Relaxed);
        Some(GivenBack {
            before,
            after,
            took,
        })
    }
}

/// The resident bytes of this process, or `None` where the system does not tell them.
fn resident_bytes() -> Option<u64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let line = status.lines().find_map(|l| l.strip_prefix("VmRSS:"))?;
    let kib: u64 = line.split_whitespace().next()?.parse().ok()?;
    kib.checked_mul(1024)
}

/// Return the free pages of every arena to the system. `false` where the allocator has no such call.
#[cfg(all(feature = "profiler", target_os = "linux", target_env = "gnu"))]
#[allow(unsafe_code)]
fn release_free_pages() -> bool {
    // SAFETY: `malloc_trim` takes no pointer, is thread-safe and touches only pages the
    // allocator holds as free.
    unsafe { libc::malloc_trim(0) };
    true
}

/// Return the free pages of every arena to the system. `false` where the allocator has no such call.
#[cfg(not(all(feature = "profiler", target_os = "linux", target_env = "gnu")))]
fn release_free_pages() -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIB: u64 = 1024 * 1024;

    // spec: MEDULLA-DURABLE-KERNEL-R086.15
    #[test]
    fn a_process_that_did_not_grow_enough_keeps_its_memory() {
        let give_back = GiveBack::default();
        give_back.floor.store(400 * MIB, Ordering::Relaxed);
        assert!(!give_back.due(655 * MIB));
        assert!(give_back.due(656 * MIB));
        // A larger process has to grow by a quarter.
        give_back.floor.store(4_000 * MIB, Ordering::Relaxed);
        assert!(!give_back.due(4_999 * MIB));
        assert!(give_back.due(5_000 * MIB));
        // A process that became smaller by itself counts from there.
        assert!(!give_back.due(1_000 * MIB));
        assert!(give_back.due(1_256 * MIB));
    }

    // spec: MEDULLA-DURABLE-KERNEL-R086.15
    #[cfg(all(feature = "profiler", target_os = "linux", target_env = "gnu"))]
    #[test]
    fn freed_memory_goes_back_to_the_system_once() {
        let give_back = GiveBack::default();
        give_back
            .floor
            .store(resident_bytes().expect("resident"), Ordering::Relaxed);
        // Small blocks come from the arena; the last one stays, so the arena cannot shrink alone.
        let mut blocks: Vec<Vec<u8>> = (0..400_000).map(|_| vec![1_u8; 1_000]).collect();
        let last = blocks.pop();
        drop(blocks);
        let given = give_back.when_due().expect("the process grew");
        assert!(given.after + 256 * MIB < given.before, "{given:?}");
        assert_eq!(give_back.when_due(), None);
        assert_eq!(last.map(|block| block.len()), Some(1_000));
    }
}
