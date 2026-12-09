//! Measured peak memory of one clustering run (MEDULLA-CLUSTER-R006.3).
//!
//! A counting global allocator wraps the system allocator. This package has ONE
//! integration-test binary (MEDULLA-CONTRACT-R074), so every test of the package
//! shares one process and runs on its own harness thread; the counting allocator
//! would then also count the concurrent work of the sibling tests. The measurement
//! therefore re-executes this test binary as the sole test of a child process,
//! which restores the exclusivity the probe needs: while the measured run is under
//! way, no other test thread allocates.

use medulla_numeric::cluster::{fit_simple, training_bytes, ClusterConfig, Mode, Rows};
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};

struct Counting;
static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

// SAFETY: every call forwards to `System` unchanged; the counters only observe sizes.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let ptr = System.alloc(layout);
        if !ptr.is_null() {
            let now = LIVE.fetch_add(layout.size(), Ordering::SeqCst) + layout.size();
            PEAK.fetch_max(now, Ordering::SeqCst);
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        System.dealloc(ptr, layout);
        LIVE.fetch_sub(layout.size(), Ordering::SeqCst);
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let out = System.realloc(ptr, layout, new_size);
        if !out.is_null() {
            if new_size >= layout.size() {
                let now = LIVE.fetch_add(new_size - layout.size(), Ordering::SeqCst)
                    + (new_size - layout.size());
                PEAK.fetch_max(now, Ordering::SeqCst);
            } else {
                LIVE.fetch_sub(layout.size() - new_size, Ordering::SeqCst);
            }
        }
        out
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// A well-mixed per-element hash, so the fixture holds far more than `k` distinct rows
/// (a linear congruential pattern repeats every 125 rows at this width).
fn splitmix(seed: u64) -> u64 {
    let mut z = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    (z ^ (z >> 31)) >> 8
}

// spec: MEDULLA-CLUSTER-R006.3

/// Set in the exclusive child, so it measures instead of re-executing.
const EXCLUSIVE_CHILD: &str = "MEDULLA_CLUSTER_MEMORY_EXCLUSIVE";

/// The one test this file contributes to the package's integration binary.
const MEASURED_TEST: &str = "cluster_memory::peak_live_bytes_within_formula";

#[test]
fn peak_live_bytes_within_formula() {
    if std::env::var_os(EXCLUSIVE_CHILD).is_none() {
        // The package's ONE integration binary (MEDULLA-CONTRACT-R074) runs
        // every test of this package on its own harness thread, and the
        // counting allocator counts the concurrent work of all of them.
        // Re-execute this binary as the sole test of a child process, so the
        // probe measures the run alone. The child must have run THIS test: a
        // filter that matches nothing reports "0 measured" and passes, which
        // would be a vacuous gate.
        let exe = std::env::current_exe().expect("the test binary's own path");
        let out = std::process::Command::new(exe)
            .arg("--exact")
            .arg(MEASURED_TEST)
            .arg("--test-threads=1")
            .env(EXCLUSIVE_CHILD, "1")
            .output()
            .expect("the exclusive measurement child could not start");
        let reported = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(
            out.status.success() && reported.contains("1 passed; 0 failed"),
            "the exclusive measurement child did not measure this run alone \
             (exit {:?}): {reported}",
            out.status.code()
        );
        return;
    }
    let (n, dim, k) = (20_000usize, 64usize, 8_192usize);
    let data: Vec<f32> = (0..n * dim)
        .map(|i| (splitmix(i as u64) % 1000) as f32 / 10.0)
        .collect();
    let cfg = ClusterConfig {
        threads: 2,
        labels: false,
        ..ClusterConfig::default()
    };
    // Warm the pool so its one-time allocations are outside the measurement.
    let warm = Rows::new(&data[..100 * dim], 100, dim);
    fit_simple(warm, 4, &cfg).unwrap();

    let plan = medulla_numeric::cluster::plan(n, k, dim, &cfg);
    assert_eq!(plan.mode, Mode::EMeans);
    let formula = training_bytes(k, dim, plan.batch) as usize;
    let before = LIVE.load(Ordering::SeqCst);
    PEAK.store(before, Ordering::SeqCst);
    let out = fit_simple(Rows::new(&data, n, dim), k, &cfg).unwrap();
    let peak = PEAK.load(Ordering::SeqCst) - before;
    assert_eq!(out.centroids.len(), k * dim);
    assert!(
        peak <= formula + 64 * 1024,
        "peak {peak} bytes above formula {formula} + 64 KiB"
    );
}
