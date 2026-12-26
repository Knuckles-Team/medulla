//! Memory the allocator keeps after the engine freed it (MEDULLA-DURABLE-KERNEL-R086.15).
//!
//! glibc keeps freed memory in one arena per group of threads. After a large load the process
//! then stays much larger than what it holds. [`GiveBack::when_due`] returns the free pages to
//! the system once the memory that is freed and still held passes a [`Limit`]. What the last call
//! could not return, because a block in use lies on the same page, does not count again.
//!
//! The call holds the lock of one arena at a time. A thread that allocates from that arena waits
//! meanwhile, so it belongs behind a large piece of work or in a sweep, and never in the path of
//! a request.

use std::sync::{Mutex, PoisonError, TryLockError};
use std::time::{Duration, Instant};

/// How much freed memory the process may hold. The larger of the two counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limit {
    /// Bytes.
    pub bytes: u64,
    /// Percent of the memory in use.
    pub percent: u64,
}

impl Limit {
    fn of(self, in_use: u64) -> u64 {
        self.bytes.max((in_use / 100).saturating_mul(self.percent))
    }
}

/// The memory of the process at one moment.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Usage {
    /// Resident bytes that belong to no file.
    pub resident: u64,
    /// Bytes the allocator has handed out. 0 where the C library does not tell them (glibc before
    /// 2.33): all growth since the last call then counts as freed.
    pub in_use: u64,
}

impl Usage {
    /// Bytes that are freed and still held.
    fn held(self) -> u64 {
        self.resident.saturating_sub(self.in_use)
    }
}

/// What one call gave back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GivenBack {
    /// The memory before the call.
    pub before: Usage,
    /// The memory after the call.
    pub after: Usage,
    /// How long the call took, the look at the memory included.
    pub took: Duration,
}

/// Decides when memory is given back. The process has one; tests build their own.
#[derive(Debug, Default)]
pub struct GiveBack {
    /// Held bytes the last call left, or the least seen since. Locked while a call runs.
    left: Mutex<u64>,
}

impl GiveBack {
    /// One that has not given anything back.
    pub const fn new() -> Self {
        Self {
            left: Mutex::new(0),
        }
    }

    /// Whether `now` holds more freed memory than `limit` allows. Lowers `left` to what is held.
    fn due(left: &mut u64, now: Usage, limit: Limit) -> bool {
        *left = now.held().min(*left);
        now.held() - *left >= limit.of(now.in_use)
    }

    /// Give the free pages back when more than `limit` is freed and still held. `None` when it is
    /// not, when another call is at it, or on a system without glibc. Blocking: call it off the
    /// async workers.
    pub fn when_due(&self, limit: Limit) -> Option<GivenBack> {
        let mut left = match self.left.try_lock() {
            Ok(left) => left,
            Err(TryLockError::Poisoned(poisoned)) => PoisonError::into_inner(poisoned),
            Err(TryLockError::WouldBlock) => return None,
        };
        let started = Instant::now();
        let before = usage()?;
        if !Self::due(&mut left, before, limit) || !release_free_pages() {
            return None;
        }
        let after = usage()?;
        *left = after.held();
        Some(GivenBack {
            before,
            after,
            took: started.elapsed(),
        })
    }
}

/// The memory of this process, or `None` where the system does not tell it.
fn usage() -> Option<Usage> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let line = status.lines().find_map(|l| l.strip_prefix("RssAnon:"))?;
    let kib: u64 = line.split_whitespace().next()?.parse().ok()?;
    Some(Usage {
        resident: kib.checked_mul(1024)?,
        in_use: in_use().unwrap_or(0),
    })
}

/// Bytes the allocator has handed out, over all arenas. The C library is asked for the call when
/// the process runs, because the release is built for a glibc that does not have it.
#[cfg(all(feature = "profiler", target_os = "linux", target_env = "gnu"))]
#[allow(unsafe_code)]
fn in_use() -> Option<u64> {
    type Call = unsafe extern "C" fn() -> libc::mallinfo2;
    static CALL: std::sync::OnceLock<Option<Call>> = std::sync::OnceLock::new();
    let call = (*CALL.get_or_init(|| {
        // SAFETY: the name is a C string, and the symbol, where there is one, is the function of
        // glibc with this signature.
        unsafe {
            let found = libc::dlsym(libc::RTLD_DEFAULT, c"mallinfo2".as_ptr());
            (!found.is_null()).then(|| std::mem::transmute::<*mut libc::c_void, Call>(found))
        }
    }))?;
    // SAFETY: `mallinfo2` takes nothing, returns a plain struct and is thread-safe.
    let info = unsafe { call() };
    u64::try_from(info.uordblks.checked_add(info.hblkhd)?).ok()
}

/// Bytes the allocator has handed out, over all arenas.
#[cfg(not(all(feature = "profiler", target_os = "linux", target_env = "gnu")))]
fn in_use() -> Option<u64> {
    None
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
    const LIMIT: Limit = Limit {
        bytes: 256 * MIB,
        percent: 10,
    };

    fn usage_of(resident: u64, in_use: u64) -> Usage {
        Usage {
            resident: resident * MIB,
            in_use: in_use * MIB,
        }
    }

    // spec: MEDULLA-DURABLE-KERNEL-R086.15
    #[test]
    fn only_freed_memory_above_the_limit_is_given_back() {
        let mut left = 0;
        let mut due =
            |resident, in_use| GiveBack::due(&mut left, usage_of(resident, in_use), LIMIT);
        // Growth that is in use is no reason, whatever its size.
        assert!(!due(2_000, 1_800));
        assert!(due(2_000, 1_700));
        // A larger process may hold a tenth of what it uses.
        assert!(!due(10_700, 10_000));
        assert!(due(11_300, 10_000));
    }

    /// What a call could not return does not make the next one due, until it is less by itself.
    // spec: MEDULLA-DURABLE-KERNEL-R086.15
    #[test]
    fn what_could_not_be_returned_does_not_count_again() {
        let mut left = 500 * MIB;
        let mut due =
            |resident, in_use| GiveBack::due(&mut left, usage_of(resident, in_use), LIMIT);
        assert!(!due(1_500, 1_000));
        assert!(!due(1_700, 1_000));
        assert!(due(1_756, 1_000));
        assert!(!due(1_100, 1_000));
        assert!(due(1_356, 1_000));
    }

    // spec: MEDULLA-DURABLE-KERNEL-R086.15
    #[cfg(all(feature = "profiler", target_os = "linux", target_env = "gnu"))]
    #[test]
    fn freed_memory_goes_back_to_the_system_once() {
        let give_back = GiveBack::default();
        *give_back.left.lock().expect("no call failed") = usage().expect("memory").held();
        // Small blocks come from the arena; the last one stays, so the arena cannot shrink alone.
        let mut blocks: Vec<Vec<u8>> = (0..400_000).map(|_| vec![1_u8; 1_000]).collect();
        let last = blocks.pop();
        assert_eq!(give_back.when_due(LIMIT), None, "the blocks are in use");
        drop(blocks);
        let given = give_back.when_due(LIMIT).expect("the blocks are free");
        let resident = (given.before.resident, given.after.resident);
        assert!(resident.1 + 256 * MIB < resident.0, "{given:?}");
        assert_eq!(give_back.when_due(LIMIT), None);
        assert_eq!(last.map(|block| block.len()), Some(1_000));
    }
}
