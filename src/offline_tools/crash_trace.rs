//! `medulla-server --crash-trace` — panic on purpose, before any server setup, and exit 101
//! (MEDULLA-CONTRACT-R060.6).
//!
//! `scripts/check_shipped_server.py` runs it on the finished file of a release and resolves the
//! printed crash line with the symbol file, so a release whose crashes nobody can read is refused.

/// The function the resolved trace must name.
#[inline(never)]
fn crash_trace_probe() -> ! {
    panic!("a crash on purpose, to check that the trace of this build resolves")
}

pub(crate) fn run() -> ! {
    std::hint::black_box(crash_trace_probe as fn() -> !)()
}
