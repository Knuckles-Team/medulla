//! The hot-path proofs of a segmented commit (MEDULLA-DURABLE-KERNEL-R879.6): a cut at every
//! segment boundary leaves the version and every row as they were, and a very large delta
//! commits without holding the delta in memory.

use super::*;
use medulla_kernel::graph_delta::{
    GraphRowDelta, SegmentDigest, StagedDeltaHandle, StagedDeltaSource,
    ROW_DELTA_SEGMENTED_ALGORITHM,
};
use medulla_mutation_types::mutation_scope::{DurabilityDomain, MutationSurface};
use medulla_protocol_types::mutation_batch::{
    MutationBatch, MutationOperation, MutationStateDescriptor,
};
use medulla_protocol_types::protocol::Method;
use medulla_store_apply::redb_store::mutation_fixtures::{batch, open_with};
use medulla_store_apply::redb_store::store_mutation::{
    commit_mutation_batch_state_segments, MutationBatchCrashpoint, StateSegmentsCommitInput,
};

const GRAPH: &str = "graph-a";

/// The page cache both tests hold the store to: the 64 MiB of MEDULLA-DURABLE-KERNEL-R879.6.
const CACHE: u64 = 64 * 1024 * 1024;

fn cache_options() -> medulla_storage::StoreOpenOptions {
    medulla_storage::StoreOpenOptions::default()
        .with_cache_bytes(CACHE as usize)
        .unwrap()
}

fn open(path: &std::path::Path) -> Shard {
    open_with(path, cache_options())
}

/// One segment: a delta that adds `nodes` nodes of `pad` bytes each, named by segment and index.
fn segment(index: u32, nodes: u32, pad: usize) -> Vec<u8> {
    let mut after = medulla_graph_core::graph::GraphCore::new().snapshot();
    for node in 0..nodes {
        let properties = rmp_serde::to_vec_named(&serde_json::json!({
            "value": node,
            "pad": "x".repeat(pad),
        }))
        .unwrap();
        after
            .nodes
            .push((node_id(index, node), std::sync::Arc::new(properties)));
    }
    let before = medulla_graph_core::graph::GraphCore::new().snapshot();
    GraphRowDelta::between(&before, &after)
        .unwrap()
        .to_msgpack()
        .unwrap()
}

fn node_id(segment: u32, node: u32) -> String {
    format!("seg-{segment}-{node}")
}

/// Segments built on demand, so a large delta is never resident at once.
struct GeneratedSource {
    next: u32,
    segments: u32,
    nodes: u32,
    pad: usize,
    max_total: u64,
}

impl StagedDeltaSource for GeneratedSource {
    fn next_segment(&mut self) -> Result<Option<Vec<u8>>, String> {
        if self.next == self.segments {
            return Ok(None);
        }
        self.next += 1;
        Ok(Some(segment(self.next, self.nodes, self.pad)))
    }

    fn max_total_bytes(&self) -> u64 {
        self.max_total
    }
}

/// The digest and byte total of the delta, computed one segment at a time.
fn digest_of(segments: u32, nodes: u32, pad: usize) -> (String, u64) {
    let mut digest = SegmentDigest::new();
    for index in 1..=segments {
        digest.push(&segment(index, nodes, pad)).unwrap();
    }
    let bytes = digest.bytes();
    (digest.finish(), bytes)
}

fn source(segments: u32, nodes: u32, pad: usize) -> StagedDeltaHandle {
    source_with_max(segments, nodes, pad, u64::MAX)
}

fn source_with_max(segments: u32, nodes: u32, pad: usize, max_total: u64) -> StagedDeltaHandle {
    std::sync::Arc::new(std::sync::Mutex::new(Box::new(GeneratedSource {
        next: 0,
        segments,
        nodes,
        pad,
        max_total,
    })))
}

/// A batch that names the segmented delta of `segments` segments by its digest.
fn segmented_batch(name: &str, digest: &str, source_version: u64) -> MutationBatch {
    let mut staged = batch(name, name);
    staged.authoritative_state = Some(MutationStateDescriptor {
        algorithm: ROW_DELTA_SEGMENTED_ALGORITHM.into(),
        digest: digest.into(),
        source_graph_version: source_version,
        target_graph_version: source_version + 1,
    });
    staged.operations = vec![MutationOperation {
        ordinal: 0,
        surface: MutationSurface::Query,
        domain: DurabilityDomain::GraphSnapshot,
        method: Method::ApplyMutation {
            event_type: "authoritative_state_operation".into(),
            query: "sha256:segmented".into(),
            idempotency_key: None,
        },
    }]
    .into();
    staged
        .reseal_envelope(medulla_method_contract::contract::Digest256::from_bytes(
            [1_u8; 32],
        ))
        .unwrap();
    staged
}

fn commit(
    db: &Shard,
    staged: &MutationBatch,
    segments: &StagedDeltaHandle,
    crashpoint: Option<MutationBatchCrashpoint>,
) -> Result<(), String> {
    #[cfg(feature = "security")]
    let mut audit = medulla_store::redb_store::audit::AuditTailCache::new();
    commit_mutation_batch_state_segments(
        db,
        StateSegmentsCommitInput {
            graph_fname: GRAPH,
            batch: staged,
            segments,
            result_msgpack: None,
            committed_at_ms: 500,
            write_count: None,
            audited: false,
            crashpoint,
        },
        DurableCrypto::none(),
        #[cfg(feature = "security")]
        &mut audit,
    )
    .map(|_| ())
}

fn present(db: &Shard, segments: u32, nodes: u32) -> usize {
    (1..=segments)
        .flat_map(|index| (0..nodes).map(move |node| node_id(index, node)))
        .filter(|id| {
            read_one_node(db, GRAPH, id, DurableCrypto::none())
                .unwrap()
                .is_some()
        })
        .count()
}

// spec: MEDULLA-DURABLE-KERNEL-R879.2
#[test]
fn a_segmented_commit_applies_all_segments_once_and_a_bad_digest_writes_nothing() {
    const SEGMENTS: u32 = 3;
    const NODES: u32 = 4;
    let path = medulla_store::redb_store::temp_path("medulla-segmented-apply", "three");
    let db = open(&path);
    let before = read_mutation_graph_version(&db, GRAPH).unwrap();
    let (digest, bytes) = digest_of(SEGMENTS, NODES, 16);

    // A digest that is not the segments' digest aborts the one transaction.
    let (wrong, _) = digest_of(SEGMENTS, NODES, 17);
    let bad = segmented_batch("batch-segmented-bad", &wrong, before);
    let error = commit(&db, &bad, &source(SEGMENTS, NODES, 16), None).unwrap_err();
    assert!(error.contains("digest does not match"), "{error}");
    assert_eq!(read_mutation_graph_version(&db, GRAPH).unwrap(), before);
    assert_eq!(present(&db, SEGMENTS, NODES), 0);

    // A total over the source's limit refuses before the segment that crosses it applies.
    let big = segmented_batch("batch-segmented-big", &digest, before);
    let limited = source_with_max(SEGMENTS, NODES, 16, bytes - 1);
    let error = commit(&db, &big, &limited, None).unwrap_err();
    assert!(error.starts_with("STAGED_COMMIT_TOO_LARGE"), "{error}");
    assert_eq!(read_mutation_graph_version(&db, GRAPH).unwrap(), before);
    assert_eq!(present(&db, SEGMENTS, NODES), 0);

    // All three segments apply once and the version advances by one.
    let good = segmented_batch("batch-segmented-good", &digest, before);
    commit(&db, &good, &source(SEGMENTS, NODES, 16), None).unwrap();
    assert_eq!(read_mutation_graph_version(&db, GRAPH).unwrap(), before + 1);
    assert_eq!(present(&db, SEGMENTS, NODES), (SEGMENTS * NODES) as usize);
    // A read after the commit returns the new rows, with the values the segments wrote.
    let row = read_one_node(
        &db,
        GRAPH,
        &node_id(SEGMENTS, NODES - 1),
        DurableCrypto::none(),
    )
    .unwrap()
    .expect("the last row of the last segment is readable after the commit");
    let value: serde_json::Value = rmp_serde::from_slice(&row).unwrap();
    assert_eq!(value["value"], NODES - 1);
    assert_eq!(value["pad"], "x".repeat(16));
    let _ = std::fs::remove_file(path);
}

// spec: MEDULLA-DURABLE-KERNEL-R879.6
#[test]
fn a_segmented_commit_survives_a_cut_at_every_segment_boundary() {
    const SEGMENTS: u32 = 8;
    const NODES: u32 = 4;
    let path = medulla_store::redb_store::temp_path("medulla-segmented-cut", "boundaries");
    let mut db = open(&path);
    let version_before = read_mutation_graph_version(&db, GRAPH).unwrap();
    let (digest, _) = digest_of(SEGMENTS, NODES, 16);
    let staged = segmented_batch("batch-segmented-cut", &digest, version_before);

    let mut cuts = vec![MutationBatchCrashpoint::BeforeRows];
    cuts.extend((1..SEGMENTS).map(MutationBatchCrashpoint::AfterSegment));
    cuts.push(MutationBatchCrashpoint::BeforeCommit);
    for cut in cuts {
        let error = commit(&db, &staged, &source(SEGMENTS, NODES, 16), Some(cut)).unwrap_err();
        assert!(error.contains("injected crash"), "{cut:?}: {error}");
        // The store file is held exclusively, so the cut is a crash: the handle goes away and the
        // store reopens from what is on disk.
        drop(db);
        db = db_reopen(&path, version_before, SEGMENTS, NODES, cut);
    }

    commit(&db, &staged, &source(SEGMENTS, NODES, 16), None).unwrap();
    assert_eq!(
        read_mutation_graph_version(&db, GRAPH).unwrap(),
        version_before + 1
    );
    assert_eq!(present(&db, SEGMENTS, NODES), (SEGMENTS * NODES) as usize);
    let _ = std::fs::remove_file(path);
}

/// Reopen the store after a cut: the version and every row are those before the commit.
fn db_reopen(
    path: &std::path::Path,
    version_before: u64,
    segments: u32,
    nodes: u32,
    cut: MutationBatchCrashpoint,
) -> Shard {
    let reopened = Shard::open_with(path, cache_options()).unwrap();
    assert_eq!(
        read_mutation_graph_version(&reopened, GRAPH).unwrap(),
        version_before,
        "{cut:?}"
    );
    assert_eq!(present(&reopened, segments, nodes), 0, "{cut:?}");
    reopened
}

/// The peak resident set of this process in bytes, from `VmHWM`.
fn peak_resident_bytes() -> u64 {
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    let line = status
        .lines()
        .find(|line| line.starts_with("VmHWM:"))
        .expect("VmHWM is reported");
    let kib: u64 = line
        .split_whitespace()
        .nth(1)
        .and_then(|value| value.parse().ok())
        .expect("VmHWM is a number");
    kib * 1024
}

/// Reset the peak resident set to the current one, so the peak read after is this test's own.
fn reset_peak() {
    std::fs::write("/proc/self/clear_refs", "5").expect("the peak resident set resets");
}

/// The environment variable that marks the process that takes the measurement.
const PEAK_CHILD: &str = "MEDULLA_SEGMENTED_PEAK_CHILD";

/// The peak resident set is a property of the whole process, so a sibling test running on
/// another thread of the same binary would move it. The test therefore runs its measurement in
/// a process of its own: it starts this test binary again for this one test, and the child
/// takes the reading. Under a runner that already gives each test a process the child is the
/// only test of its process either way. The parent proves the child ran exactly one test.
fn run_peak_measurement_in_own_process(test_name: &str) {
    let name = format!(
        "{}::{test_name}",
        module_path!()
            .split_once("::")
            .map(|(_, module)| module)
            .expect("the test module has a crate prefix")
    );
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .env(PEAK_CHILD, "1")
        .args(["--exact", &name, "--test-threads", "1", "--nocapture"])
        .output()
        .expect("the measurement process starts");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "the measurement process failed:\n{stdout}\n{stderr}"
    );
    assert!(
        stdout.contains("1 passed"),
        "the measurement process did not run {name}:\n{stdout}"
    );
}

// spec: MEDULLA-DURABLE-KERNEL-R879.6
#[test]
fn a_delta_of_three_hundred_mib_commits_inside_a_bounded_cache() {
    if std::env::var_os(PEAK_CHILD).is_none() {
        run_peak_measurement_in_own_process(
            "a_delta_of_three_hundred_mib_commits_inside_a_bounded_cache",
        );
        return;
    }
    const SEGMENTS: u32 = 75;
    const NODES: u32 = 64;
    // 64 nodes of 64 KiB make segments of about 4 MiB: 75 of them are 300 MiB.
    const PAD: usize = 64 * 1024;
    let path = medulla_store::redb_store::temp_path("medulla-segmented-memory", "three-hundred");
    let db = open(&path);
    let version_before = read_mutation_graph_version(&db, GRAPH).unwrap();
    let (digest, delta_bytes) = digest_of(SEGMENTS, NODES, PAD);
    assert!(delta_bytes >= 300 * 1024 * 1024, "{delta_bytes}");
    let staged = segmented_batch("batch-segmented-memory", &digest, version_before);

    reset_peak();
    let before = peak_resident_bytes();
    commit(&db, &staged, &source(SEGMENTS, NODES, PAD), None).unwrap();
    let after = peak_resident_bytes();

    assert_eq!(
        read_mutation_graph_version(&db, GRAPH).unwrap(),
        version_before + 1
    );
    let growth = after.saturating_sub(before);
    let bound = CACHE + delta_bytes / 4;
    assert!(
        growth <= bound,
        "peak growth {growth} bytes exceeds {bound} bytes (cache {CACHE} + 25% of the {delta_bytes}-byte delta)"
    );
    let _ = std::fs::remove_file(path);
}
