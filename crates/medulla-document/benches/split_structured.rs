//! MEDULLA-INGEST-WORKER-R920.7: split 64 MiB of mixed blocks (headings, paragraphs,
//! list items, table rows, code) with `split_structured`, 1 MiB at a time; JSON on stdout.
//! Group `ingest/split_structured`.
//! Run with `cargo bench -p medulla-document --bench split_structured`.
//! Budget per MiB: p50 under 30 ms, p99 under 60 ms; peak memory of one split
//! under 2 times its input.

use medulla_document::structured::{fragments_of_markdown, split_structured, StructuredChunking};
use medulla_method_contract::contract::Digest256;
use std::alloc::{GlobalAlloc, Layout, System};
use std::hint::black_box;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

/// Counts live and peak heap bytes so the run can check its memory budget.
struct PeakAlloc;

static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for PeakAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: forwards the caller's layout contract to the system allocator.
        let ptr = unsafe { System.alloc(layout) };
        if !ptr.is_null() {
            let live = LIVE.fetch_add(layout.size(), Ordering::Relaxed) + layout.size();
            PEAK.fetch_max(live, Ordering::Relaxed);
        }
        ptr
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: `ptr` came from `alloc` above with this same layout.
        unsafe { System.dealloc(ptr, layout) };
        LIVE.fetch_sub(layout.size(), Ordering::Relaxed);
    }
}

#[global_allocator]
static ALLOCATOR: PeakAlloc = PeakAlloc;

const MIB: usize = 1 << 20;
const TOTAL_MIB: usize = 64;
const P50_MS: u128 = 30;
const P99_MS: u128 = 60;

/// About `MIB` bytes of Markdown: a heading, paragraphs, a list and a 40-row table, repeated.
fn one_mib() -> String {
    let mut out = String::with_capacity(MIB + 4096);
    let mut section = 0;
    while out.len() < MIB {
        section += 1;
        out.push_str(&format!("## Section {section}\n\n"));
        for p in 0..4 {
            out.push_str(&format!(
                "Paragraph {p} of section {section} repeats a sentence about quarterly totals. \
                 It is long enough to be a real paragraph.\n\n"
            ));
        }
        for item in 0..8 {
            out.push_str(&format!("- item {item} of section {section}\n"));
        }
        out.push('\n');
        out.push_str("| region | quarter | amount |\n| --- | --- | --- |\n");
        for row in 0..40 {
            out.push_str(&format!(
                "| north {row} | Q{} | {} |\n",
                row % 4 + 1,
                row * 17
            ));
        }
        out.push_str("\n```\nlet total = rows.sum();\n```\n\n");
    }
    out
}

fn percentile(sorted: &[u128], p: f64) -> u128 {
    sorted[((sorted.len() - 1) as f64 * p).round() as usize]
}

fn main() {
    let config = StructuredChunking::default();
    let source = Digest256::sha256(b"bench");
    let mut millis = Vec::new();
    let mut worst_peak = 0usize;
    for _ in 0..TOTAL_MIB {
        let text = one_mib();
        let fragments = fragments_of_markdown(source, &text).expect("fragments");
        let base = LIVE.load(Ordering::Relaxed);
        PEAK.store(base, Ordering::Relaxed);
        let started = Instant::now();
        let chunks = split_structured(&text, &fragments, &config).expect("split");
        black_box(&chunks);
        millis.push(started.elapsed().as_millis());
        worst_peak = worst_peak.max(PEAK.load(Ordering::Relaxed).saturating_sub(base));
    }
    millis.sort_unstable();
    let (p50, p99) = (percentile(&millis, 0.5), percentile(&millis, 0.99));
    println!(
        "{{\"group\":\"ingest/split_structured\",\"mib\":{TOTAL_MIB},\"p50_ms_per_mib\":{p50},\"p99_ms_per_mib\":{p99},\"peak_bytes\":{worst_peak}}}"
    );
    assert!(p50 < P50_MS, "p50 {p50} ms per MiB");
    assert!(p99 < P99_MS, "p99 {p99} ms per MiB");
    assert!(worst_peak < 2 * (MIB + 4096), "peak {worst_peak} bytes");
}
