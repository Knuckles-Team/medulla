//! Crash-injected and racing proofs of the commit-before-ack fence
//! (MEDULLA-OBJECT-STORAGE-BACKEND-R003[.1]).
//!
//! All proving state is the object root: a crash between the segment upload
//! and the `HEAD` conditional put leaves `HEAD` whole at the prior version
//! with the unacked write absent, and two racing publishers fence to one
//! `HEAD`. Every store here is a test fixture of the loopback object store;
//! no production type is added.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use async_trait::async_trait;
use futures_util::stream::BoxStream;
use object_store::memory::InMemory;
use object_store::path::Path as ObjPath;
use object_store::{ObjectStore, ObjectStoreExt, PutMode, PutOptions, Result as OsResult};
use rmp_serde::to_vec_named;
use sha2::{Digest as _, Sha256};

// spec: MEDULLA-OBJECT-STORAGE-BACKEND-R003[.1]
use crate::object_store_backend::ObjectStoreBackend;
use medulla_direct_state::hold::EngineHold;
use medulla_protocol_types_result_contract::support_04::GraphType;
use medulla_storage_backend_spec::{DurabilityClass, StorageBackendSpec};
use medulla_storage_recovery::commit_name::CommitName;
use medulla_storage_recovery::object::commit::{CommitRefusal, GraphBootstrap, RootBase};
use medulla_storage_recovery::object::fetch::{ObjectHead, SegmentHeader, VersionManifest};

const TENANT: &str = "t";
const GRAPH: &str = "g";
/// Digest of an empty snapshot segment (the bootstrapped snapshot of v0).
const EMPTY_SHA256: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
const ROOT: &str = "obj-root";

/// Version zero of the test graph: its identity, no data, no snapshot.
fn bootstrap() -> GraphBootstrap<'static> {
    GraphBootstrap {
        graph_name: GRAPH.to_string(),
        graph_type: GraphType::Global,
        owner: None,
        incarnation_id: None,
        event: medulla_types_contract::object_root_machine::ObjectRootEvent::Commit,
        graph_version: 0,
        left_behind_at: None,
        seal_key_id: None,
        commit: named(1),
        holds: &|_, _| Ok(true),
        base: &|| Ok(RootBase::default()),
    }
}

fn named(version: u64) -> CommitName {
    CommitName {
        batch_id: format!("commit-{version}"),
        committed_at_ms: version,
    }
}

/// The graph with its version before the commit.
fn at(graph_version: u64) -> GraphBootstrap<'static> {
    GraphBootstrap {
        graph_version,
        ..bootstrap()
    }
}

fn base() -> String {
    format!("{ROOT}/{TENANT}/{GRAPH}")
}

fn head_bytes(version: u64) -> Vec<u8> {
    serde_json::to_vec(&ObjectHead {
        version,
        manifest: format!("manifests/{version:020}.json"),
    })
    .unwrap()
}

/// A crash injected as object-store failure: puts at the injected step error
/// while the fault is armed. `fail_manifest=true` crashes a publish after
/// the segment upload (between steps 2 and 3); `fail_head=true` crashes it
/// after the create-only manifest put (between steps 3 and 4). Somewhere a
/// store in production code: this is the exact window the row's evidence
/// names, and no production type is added for it.
#[derive(Debug)]
struct CrashyStore {
    inner: InMemory,
    fault: AtomicBool,
    fail_manifest: bool,
    fail_head: bool,
    /// The put of `HEAD` lands, and only its answer is lost.
    head_lands: bool,
    /// The first commit after the bootstrap stops at its manifest.
    fail_first_commit: bool,
}

fn crash_error() -> object_store::Error {
    object_store::Error::Generic {
        store: "crashy",
        source: Box::new(std::io::Error::other("crash between publish steps")),
    }
}

impl CrashyStore {
    fn new(fail_manifest: bool, fail_head: bool) -> Arc<Self> {
        Arc::new(Self {
            inner: InMemory::new(),
            fault: AtomicBool::new(false),
            fail_manifest,
            fail_head,
            head_lands: false,
            fail_first_commit: false,
        })
    }

    fn losing_the_answer_of_head() -> Arc<Self> {
        Arc::new(Self {
            inner: InMemory::new(),
            fault: AtomicBool::new(false),
            fail_manifest: false,
            fail_head: true,
            head_lands: true,
            fail_first_commit: false,
        })
    }

    fn arm(&self) {
        self.fault.store(true, Ordering::SeqCst);
    }

    fn disarm(&self) {
        self.fault.store(false, Ordering::SeqCst);
    }
}

impl std::fmt::Display for CrashyStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("crashy-store")
    }
}

#[async_trait]
impl ObjectStore for CrashyStore {
    async fn put_opts(
        &self,
        location: &ObjPath,
        payload: object_store::PutPayload,
        options: PutOptions,
    ) -> OsResult<object_store::PutResult> {
        let p = location.as_ref();
        if self.fault.load(Ordering::SeqCst)
            && ((self.fail_head && p.ends_with("HEAD"))
                || (self.fail_manifest && p.contains("manifests/"))
                || (self.fail_first_commit && p.ends_with("1.json")))
        {
            if self.head_lands {
                self.inner.put_opts(location, payload, options).await?;
            }
            return Err(crash_error());
        }
        self.inner.put_opts(location, payload, options).await
    }

    async fn put_multipart_opts(
        &self,
        location: &ObjPath,
        options: object_store::PutMultipartOptions,
    ) -> OsResult<Box<dyn object_store::MultipartUpload>> {
        self.inner.put_multipart_opts(location, options).await
    }

    async fn get_opts(
        &self,
        location: &ObjPath,
        options: object_store::GetOptions,
    ) -> OsResult<object_store::GetResult> {
        self.inner.get_opts(location, options).await
    }

    fn delete_stream(
        &self,
        locations: BoxStream<'static, OsResult<ObjPath>>,
    ) -> BoxStream<'static, OsResult<ObjPath>> {
        self.inner.delete_stream(locations)
    }

    fn list(
        &self,
        prefix: Option<&ObjPath>,
    ) -> BoxStream<'static, OsResult<object_store::ObjectMeta>> {
        self.inner.list(prefix)
    }

    async fn list_with_delimiter(
        &self,
        prefix: Option<&ObjPath>,
    ) -> OsResult<object_store::ListResult> {
        self.inner.list_with_delimiter(prefix).await
    }

    async fn copy_opts(
        &self,
        from: &ObjPath,
        to: &ObjPath,
        options: object_store::CopyOptions,
    ) -> OsResult<()> {
        self.inner.copy_opts(from, to, options).await
    }
}

fn hex_digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn manifest_bytes(v: u64, parent: Option<u64>, batches: Vec<SegmentHeader>) -> Vec<u8> {
    let mut manifest = VersionManifest {
        schema_version: 3,
        tenant: TENANT.to_string(),
        graph: GRAPH.to_string(),
        version: v,
        parent_version: parent,
        graph_name: GRAPH.to_string(),
        graph_type: GraphType::Global,
        owner: None,
        incarnation_id: None,
        state: medulla_types_contract::object_root_machine::ObjectRootState::Live,
        graph_version: v,
        seal_key_id: None,
        base_commit: None,
        last_commit: (v > 0).then(|| named(v)),
        snapshot: SegmentHeader {
            key: EMPTY_SHA256.to_string(),
            sha256: EMPTY_SHA256.to_string(),
        },
        batches,
        digest: String::new(),
    };
    manifest.digest = manifest.body_digest().unwrap();
    serde_json::to_vec(&manifest).unwrap()
}

/// Bootstrap the whole prior version the fence builds on: snapshot segment,
/// manifest v0 (cumulative journal empty), and `HEAD` at v0.
async fn seed(store: &InMemory) {
    store
        .put(
            &ObjPath::from(format!("{}/segments/{EMPTY_SHA256}.seg", base())),
            Vec::new().into(),
        )
        .await
        .unwrap();
    store
        .put_opts(
            &ObjPath::from(format!("{}/manifests/{:020}.json", base(), 0)),
            manifest_bytes(0, None, Vec::new()).into(),
            PutOptions {
                mode: PutMode::Create,
                ..PutOptions::default()
            },
        )
        .await
        .unwrap();
    store
        .put_opts(
            &ObjPath::from(format!("{}/HEAD", base())),
            head_bytes(0).into(),
            PutOptions {
                mode: PutMode::Create,
                ..PutOptions::default()
            },
        )
        .await
        .unwrap();
}

fn backend(store: Arc<dyn ObjectStore>) -> ObjectStoreBackend {
    ObjectStoreBackend::open(
        &StorageBackendSpec::ObjectStore {
            endpoint: None,
            bucket: None,
            root: None,
            durability: Some(DurabilityClass::ObjectStoreConditionalPut),
            layout_digest: None,
        },
        store,
        ROOT,
    )
    .unwrap()
}

async fn head(store: &InMemory) -> ObjectHead {
    let r = store
        .get(&ObjPath::from(format!("{}/HEAD", base())))
        .await
        .unwrap();
    serde_json::from_slice(&r.bytes().await.unwrap()).unwrap()
}

async fn object_absent(store: &InMemory, path: &str) -> bool {
    store.get(&ObjPath::from(path)).await.is_err()
}

// spec: MEDULLA-OBJECT-STORAGE-BACKEND-R003.1
// Crash between steps 2 and 3 (segment uploaded, manifest and HEAD not):
// the unacked write stays absent from the whole prior version and a reopened
// publisher resumes exactly where the fence left off.
#[tokio::test]
async fn commit_before_ack_and_partial_publish() {
    let crashy = CrashyStore::new(true, false);
    seed(&crashy.inner).await;
    let backend = backend(crashy.clone());

    // One acked commit: steps 2–4 complete; the ack carried the new HEAD.
    let batch_a = to_vec_named(&["batch-a-rows"]).unwrap();
    let ack_a = backend
        .commit_mutation_batch(TENANT, GRAPH, &batch_a, None, &bootstrap())
        .await
        .unwrap();
    assert_eq!(ack_a.version, 1);
    assert_eq!(head(&crashy.inner).await.version, 1);

    // Crash after the segment upload of a second batch: the publish refuses
    // (the caller was never acked), HEAD stays whole at the prior version,
    // and the unacked write is absent from it: no manifest that would
    // include it, no HEAD naming it.
    let batch_b = to_vec_named(&["batch-b-rows"]).unwrap();
    crashy.arm();
    let refusal = backend
        .commit_mutation_batch(TENANT, GRAPH, &batch_b, None, &bootstrap())
        .await
        .unwrap_err();
    assert_eq!(refusal.wire_code(), "OBJECT_HEAD_MISSING");
    assert_eq!(head(&crashy.inner).await.version, 1);
    assert!(
        object_absent(
            &crashy.inner,
            &format!("{}/manifests/{:020}.json", base(), 2)
        )
        .await
    );

    // Restart: the crash clears and a reopened publisher retries the same
    // commit. It lands with the whole prior version as its parent and is
    // acked at exactly the next version of the fence.
    crashy.disarm();
    let ack_b = backend
        .commit_mutation_batch(TENANT, GRAPH, &batch_b, None, &bootstrap())
        .await
        .unwrap();
    assert_eq!(ack_b.version, 2);
    assert_eq!(head(&crashy.inner).await.version, 2);
    assert!(
        !object_absent(
            &crashy.inner,
            &format!("{}/segments/{}.seg", base(), hex_digest(&batch_b))
        )
        .await
    );
}

// spec: MEDULLA-OBJECT-STORAGE-BACKEND-R003
// Crash between steps 3 and 4 (create-only manifest landed, HEAD fence not):
// HEAD stays whole at the prior version, and the retry that re-fences on it
// loses the next version's create to the orphan and refuses OBJECT_PUBLISH_STALE —
// the node must discard its local commit and re-fetch HEAD before publishing.
#[tokio::test]
async fn a_manifest_without_its_head_is_passed_over() {
    let crashy = CrashyStore::new(false, true);
    seed(&crashy.inner).await;
    let backend = backend(crashy.clone());

    let batch = to_vec_named(&["late-rows"]).unwrap();
    crashy.arm();
    let refusal = backend
        .commit_mutation_batch(TENANT, GRAPH, &batch, None, &bootstrap())
        .await
        .unwrap_err();
    assert_eq!(refusal.wire_code(), "OBJECT_HEAD_MISSING");
    assert_eq!(head(&crashy.inner).await.version, 0);
    assert!(
        !object_absent(
            &crashy.inner,
            &format!("{}/manifests/{:020}.json", base(), 1)
        )
        .await
    );

    crashy.disarm();
    let ack = backend
        .commit_mutation_batch(TENANT, GRAPH, &batch, None, &bootstrap())
        .await
        .unwrap();
    assert_eq!(ack.version, 2);
    assert_eq!(head(&crashy.inner).await.version, 2);
}

// spec: MEDULLA-OBJECT-STORAGE-BACKEND-R003
// `HEAD` moved and the answer was lost: the commit reads `HEAD`, finds its own manifest and is
// acknowledged, and the next commit goes on from there. A root that another engine moved refuses
// and says what to do.
#[tokio::test]
async fn a_head_that_moved_without_an_answer_is_recognised() {
    let crashy = CrashyStore::losing_the_answer_of_head();
    seed(&crashy.inner).await;
    let backend = backend(crashy.clone());
    let batch = to_vec_named(&["rows"]).unwrap();
    crashy.arm();
    for version in 1..=2 {
        let ack = backend
            .commit_mutation_batch(TENANT, GRAPH, &batch, Some(version), &at(version - 1))
            .await
            .unwrap();
        assert_eq!(ack.version, version);
        assert_eq!(head(&crashy.inner).await, ack);
    }
    let refused = backend
        .commit_mutation_batch(TENANT, GRAPH, &batch, Some(2), &at(1))
        .await
        .unwrap_err();
    assert_eq!(refused.wire_code(), "OBJECT_PUBLISH_STALE");
    assert!(format!("{refused:?}").contains("start this engine again"));
}

// spec: MEDULLA-OBJECT-STORAGE-BACKEND-R003
// Two publishers racing the same fence: the ones that lose the conditional
// put refuse OBJECT_PUBLISH_STALE and never advance HEAD, the root has
// exactly one HEAD document, and the graph version advances once per
// fence-win.
#[tokio::test]
async fn racy_conditional_puts_fence_one_head() {
    let store = Arc::new(InMemory::new());
    seed(&store).await;
    let backend = backend(store.clone());

    let batch = to_vec_named(&["raced-rows"]).unwrap();
    let root = bootstrap();
    let (ra, rb) = tokio::join!(
        backend.commit_mutation_batch(TENANT, GRAPH, &batch, None, &root),
        backend.commit_mutation_batch(TENANT, GRAPH, &batch, None, &root)
    );
    match (ra, rb) {
        (Ok(_), Err(CommitRefusal::PublishStale { .. }))
        | (Err(CommitRefusal::PublishStale { .. }), Ok(_)) => {
            // One fence-win: HEAD advanced exactly one version.
            assert_eq!(head(&store).await.version, 1);
        }
        (Ok(a), Ok(b)) => {
            // The second publisher read the first one's fresh HEAD before the
            // fence and legitimately published the next version.
            let mut versions = vec![a.version, b.version];
            versions.sort_unstable();
            assert_eq!(versions, vec![1, 2]);
            assert_eq!(head(&store).await.version, 2);
        }
        _ => panic!("the fence must let exactly the winner advance HEAD"),
    }
    assert!(head(&store).await.version >= 1);
}

// spec: MEDULLA-OBJECT-STORAGE-BACKEND-R003
#[tokio::test]
async fn undeclared_durability_class_refuses_open() {
    let err = ObjectStoreBackend::open(
        &StorageBackendSpec::ObjectStore {
            endpoint: None,
            bucket: None,
            root: None,
            durability: None,
            layout_digest: None,
        },
        Arc::new(InMemory::new()),
        ROOT,
    )
    .unwrap_err();
    assert_eq!(err.wire_code(), "OBJECT_DURABILITY_UNDECLARED");
}

// spec: MEDULLA-OBJECT-STORAGE-BACKEND-R004
// Two nodes over one shared root: each fetches the `HEAD` version in one pass and reads
// identical state, and a commit by either node is read by the other. The root is the only
// shared state; the store layer adds no second consensus.
#[tokio::test]
async fn two_nodes_read_identical_state() {
    use medulla_storage_recovery::object::fetch::ObjectFetcher;

    let store = Arc::new(InMemory::new());
    seed(&store).await;
    let node_a = backend(store.clone());
    let node_b = backend(store.clone());
    let reader_a = ObjectFetcher::new(store.clone(), ROOT);
    let reader_b = ObjectFetcher::new(store.clone(), ROOT);

    let batch_one = to_vec_named(&["node-a-rows"]).unwrap();
    let batch_two = to_vec_named(&["node-a-more-rows"]).unwrap();
    assert_eq!(
        node_a
            .commit_mutation_batch(TENANT, GRAPH, &batch_one, None, &bootstrap())
            .await
            .unwrap()
            .version,
        1
    );
    assert_eq!(
        node_a
            .commit_mutation_batch(TENANT, GRAPH, &batch_two, None, &bootstrap())
            .await
            .unwrap()
            .version,
        2
    );

    // A node with no local copy fetches `HEAD` and its segments and sees the same version.
    let head_a = reader_a.head(TENANT, GRAPH).await.unwrap();
    let head_b = reader_b.head(TENANT, GRAPH).await.unwrap();
    assert_eq!(head_a, head_b);
    assert_eq!(head_a.version, 2);
    let state_a = reader_a
        .materialize(TENANT, GRAPH, head_a.version)
        .await
        .unwrap();
    let state_b = reader_b
        .materialize(TENANT, GRAPH, head_b.version)
        .await
        .unwrap();
    assert_eq!(state_a, state_b);
    assert_eq!(state_a.batches.len(), 2);
    assert_eq!(state_a.batches[0].bytes, batch_one);
    assert_eq!(state_a.batches[1].bytes, batch_two);

    // The second node commits next on the same root; the first node reads it.
    let batch_three = to_vec_named(&["node-b-rows"]).unwrap();
    assert_eq!(
        node_b
            .commit_mutation_batch(TENANT, GRAPH, &batch_three, None, &bootstrap())
            .await
            .unwrap()
            .version,
        3
    );
    let head_a = reader_a.head(TENANT, GRAPH).await.unwrap();
    assert_eq!(head_a.version, 3);
    let state_a = reader_a
        .materialize(TENANT, GRAPH, head_a.version)
        .await
        .unwrap();
    let state_b = reader_b.materialize(TENANT, GRAPH, 3).await.unwrap();
    assert_eq!(state_a, state_b);
    assert_eq!(state_a.batches.len(), 3);
}

// spec: MEDULLA-OBJECT-STORAGE-BACKEND-R002.2
// Secret references resolve through the lookup the composition hands down (the process
// environment in a deployed engine); each refusal names its code and happens before any request
// to the store. The test hands its own table, so it touches no process state.
#[test]
fn client_resolves_secret_refs_from_the_lookup() {
    use crate::object_store_backend::resolve_object_store_client_with;
    use medulla_storage_backend_spec::SecretRef;
    use std::collections::BTreeMap;

    fn spec(case: &str, with_root: bool) -> StorageBackendSpec {
        StorageBackendSpec::ObjectStore {
            endpoint: Some(SecretRef(format!("R2_2_{case}_ENDPOINT"))),
            bucket: Some(SecretRef(format!("R2_2_{case}_BUCKET"))),
            root: with_root.then(|| SecretRef(format!("R2_2_{case}_ROOT"))),
            durability: Some(DurabilityClass::ObjectStoreConditionalPut),
            layout_digest: None,
        }
    }
    fn table(case: &str, endpoint: &str) -> BTreeMap<String, String> {
        BTreeMap::from([
            (format!("R2_2_{case}_ENDPOINT"), endpoint.to_string()),
            (format!("R2_2_{case}_BUCKET"), "bucket-a".to_string()),
            (format!("R2_2_{case}_ROOT"), "root-a/prefix".to_string()),
        ])
    }
    fn resolve(
        spec: &StorageBackendSpec,
        table: &BTreeMap<String, String>,
    ) -> Result<String, crate::object_store_backend::ObjectStoreOpenRefusal> {
        resolve_object_store_client_with(spec, &|name| table.get(name).cloned())
            .map(|(_client, root)| root)
    }

    assert_eq!(
        resolve(&spec("OK", true), &table("OK", "http://127.0.0.1:9000")).unwrap(),
        "root-a/prefix"
    );

    assert!(resolve(
        &spec("HTTPS", true),
        &table("HTTPS", "https://s3.example.invalid")
    )
    .is_ok());

    let mut unset = table("UNSET", "http://127.0.0.1:9000");
    unset.remove("R2_2_UNSET_BUCKET");
    let err = resolve(&spec("UNSET", true), &unset).unwrap_err();
    assert_eq!(err.wire_code(), "OBJECT_STORE_SECRET_UNRESOLVED");
    assert_eq!(
        err,
        crate::object_store_backend::ObjectStoreOpenRefusal::SecretUnresolved { field: "bucket" }
    );

    let err = resolve(
        &spec("PLAIN", true),
        &table("PLAIN", "http://s3.example.invalid:9000"),
    )
    .unwrap_err();
    assert_eq!(err.wire_code(), "OBJECT_STORE_PLAIN_HTTP_REFUSED");

    let err = resolve(
        &spec("PG", true),
        &table("PG", "postgres://db.example.invalid/x"),
    )
    .unwrap_err();
    assert_eq!(err.wire_code(), "EXTERNAL_PLACEMENT_FORBIDDEN");

    let err = resolve(
        &spec("NOROOT", false),
        &table("NOROOT", "http://127.0.0.1:9000"),
    )
    .unwrap_err();
    assert_eq!(err.wire_code(), "OBJECT_STORE_SECRET_UNRESOLVED");
}

// spec: MEDULLA-OBJECT-STORAGE-BACKEND-R002
// The first publish of a graph with no `HEAD` bootstraps version zero, the cold open
// lists the graph, and the head version materializes the published batch.
#[tokio::test]
async fn first_publish_bootstraps_and_the_cold_open_lists_the_graph() {
    let store = Arc::new(InMemory::new());
    let backend = backend(store.clone());
    let segment = to_vec_named(&["batch-a-rows"]).unwrap();
    let ack = backend
        .commit_mutation_batch(TENANT, GRAPH, &segment, None, &bootstrap())
        .await
        .unwrap();
    assert_eq!(ack.version, 1);
    let fetcher = medulla_storage_recovery::object::fetch::ObjectFetcher::new(store.clone(), ROOT);
    assert_eq!(fetcher.graphs(TENANT).await.unwrap(), [GRAPH.to_string()]);
    let version = fetcher.materialize(TENANT, GRAPH, 1).await.unwrap();
    assert!(version.snapshot.bytes.is_empty());
    assert_eq!(version.batches.len(), 1);
    assert_eq!(version.batches[0].bytes, segment);
}

// spec: MEDULLA-OBJECT-STORAGE-BACKEND-R003
// A graph that already holds data bootstraps version zero from its owner-table
// snapshot, and the manifest records the graph's name, type and version, which the
// read path returns as written (no inference).
#[tokio::test]
async fn bootstrap_writes_the_snapshot_the_graph_type_and_the_graph_version() {
    let store = Arc::new(InMemory::new());
    let backend = backend(store.clone());
    let segment = to_vec_named(&["batch-b-rows"]).unwrap();
    let snapshot = b"owner-table-dump".to_vec();
    let last = CommitName {
        batch_id: "batch:seven".to_string(),
        committed_at_ms: 7,
    };
    let with_data = GraphBootstrap {
        graph_name: "named-graph".to_string(),
        graph_type: GraphType::Commons,
        owner: None,
        incarnation_id: None,
        event: medulla_types_contract::object_root_machine::ObjectRootEvent::Commit,
        graph_version: 7,
        left_behind_at: None,
        seal_key_id: None,
        commit: named(1),
        holds: &|_, _| Ok(true),
        base: &|| {
            Ok(RootBase {
                rows: snapshot.clone(),
                commit: Some(last.clone()),
            })
        },
    };
    let ack = backend
        .commit_mutation_batch(TENANT, GRAPH, &segment, Some(8), &with_data)
        .await
        .unwrap();
    assert_eq!(ack.version, 1);
    let fetcher = medulla_storage_recovery::object::fetch::ObjectFetcher::new(store, ROOT);
    let zero = fetcher.materialize(TENANT, GRAPH, 0).await.unwrap();
    assert_eq!(zero.snapshot.bytes, snapshot);
    assert_eq!(zero.graph_name, "named-graph");
    assert_eq!(zero.graph_type, GraphType::Commons);
    assert_eq!(zero.graph_version, 7);
    let head = fetcher.materialize(TENANT, GRAPH, 1).await.unwrap();
    assert_eq!(head.snapshot.bytes, snapshot);
    assert_eq!(
        [zero.base_commit, head.base_commit],
        [Some(last.clone()), Some(last)]
    );
    assert_eq!(head.graph_type, GraphType::Commons);
    assert_eq!(head.graph_version, 8);
}

// spec: MEDULLA-OBJECT-STORAGE-BACKEND-R002
#[cfg(feature = "redb")]
#[tokio::test]
async fn restore_refuses_a_root_sealed_under_a_key_the_store_lacks() {
    let store = Arc::new(InMemory::new());
    let backend = backend(store.clone());
    let segment = to_vec_named(&["batch-rows"]).unwrap();
    let sealed = GraphBootstrap {
        graph_name: "sealed-graph".to_string(),
        graph_type: GraphType::Global,
        owner: None,
        incarnation_id: None,
        event: medulla_types_contract::object_root_machine::ObjectRootEvent::Commit,
        graph_version: 0,
        left_behind_at: None,
        seal_key_id: Some("key-a".to_string()),
        commit: named(1),
        holds: &|_, _| Ok(true),
        base: &|| Ok(RootBase::default()),
    };
    backend
        .commit_mutation_batch(
            crate::object_store_backend::OBJECT_ROOT_TENANT,
            GRAPH,
            &segment,
            Some(1),
            &sealed,
        )
        .await
        .unwrap();
    let fetcher = medulla_storage_recovery::object::fetch::ObjectFetcher::new(store, ROOT);
    let head = fetcher
        .materialize(crate::object_store_backend::OBJECT_ROOT_TENANT, GRAPH, 1)
        .await
        .unwrap();
    assert_eq!(head.seal_key_id.as_deref(), Some("key-a"));

    let dir = tempfile::tempdir().unwrap();
    let redb = crate::redb_backend::RedbBackend::open(dir.path().to_string_lossy().to_string(), 64)
        .unwrap();
    let error = backend
        .restore_into(&redb, &EngineHold::default())
        .await
        .unwrap_err();
    assert!(error.starts_with("OBJECT_SEAL_KEY_MISSING"), "{error}");
    assert!(error.contains("key-a"), "{error}");
    assert!(error.contains("does not hold"), "{error}");
}

/// A pinned layout digest of the owner-store lineage: an admitted spec names one.
fn pinned_digest() -> String {
    medulla_storage::pinned_layout_digest(medulla_storage::OwnerLayout::GraphShard).to_string()
}

/// A secret lookup over a fixed table: what a test hands the startup open instead of mutating
/// the process environment.
fn secrets<'a>(table: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
    move |name| {
        table
            .iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| (*value).to_string())
    }
}

// spec: MEDULLA-OBJECT-STORAGE-BACKEND-R002.4
// The startup open reads the setting once and refuses before any effect.
#[test]
fn open_from_setting_refuses_before_the_listener() {
    use crate::object_store_backend::open_from_setting;

    let spec = format!(
        r#"{{"variant":"object_store","endpoint":"R2_4_ENDPOINT","bucket":"R2_4_BUCKET","root":"R2_4_ROOT","durability":"object_store_conditional_put","layout_digest":"{}"}}"#,
        pinned_digest()
    );
    let spec = spec.as_str();
    let none = secrets(&[]);

    // Unset, empty and `local` are the redb default: nothing is opened.
    assert!(open_from_setting(None, &none).unwrap().is_none());
    for setting in ["", "local"] {
        assert!(
            open_from_setting(Some(setting), &none).unwrap().is_none(),
            "{setting:?}"
        );
    }

    // A spec whose secret variables are unset refuses naming the field, never a value.
    let refusal = open_from_setting(Some(spec), &none).expect_err("an unset secret refuses");
    assert!(
        refusal.starts_with("OBJECT_STORE_SECRET_UNRESOLVED"),
        "{refusal}"
    );

    // An unknown variant and an unreadable body are `STORAGE_BACKEND_UNKNOWN`.
    for setting in [r#"{"variant":"tape_library"}"#, "{"] {
        let refusal = open_from_setting(Some(setting), &none).expect_err("an unknown spec refuses");
        assert!(refusal.starts_with("STORAGE_BACKEND_UNKNOWN"), "{refusal}");
    }

    // A resolvable spec opens: the same function the listener waits on.
    let resolvable = secrets(&[
        ("R2_4_ENDPOINT", "http://127.0.0.1:9"),
        ("R2_4_BUCKET", "bucket-a"),
        ("R2_4_ROOT", "root-a"),
    ]);
    assert!(open_from_setting(Some(spec), &resolvable)
        .unwrap()
        .is_some());
}

/// One single-node batch of graph `GRAPH_FNAME`, committing at graph version `index + 1`.
#[cfg(feature = "redb")]
fn node_batch(index: u64) -> medulla_protocol_types::mutation_batch::MutationBatch {
    tenant_batch(
        "restore-tenant",
        index,
        medulla_protocol_types::protocol::Method::AddNode {
            node_id: format!("node-{index}"),
            properties_msgpack: rmp_serde::to_vec_named(&serde_json::json!({"n": index})).unwrap(),
        },
    )
}

/// The batch a caller of `tenant` commits onto version `index` of the test graph.
#[cfg(feature = "redb")]
fn tenant_batch(
    tenant: &str,
    index: u64,
    method: medulla_protocol_types::protocol::Method,
) -> medulla_protocol_types::mutation_batch::MutationBatch {
    use medulla_mutation_types::mutation_scope::{
        DurabilityDomain, IncarnationId, LogicalName, MutationOutboxIntent, MutationScopeIdentity,
        MutationSurface, ScopeTenantId, MUTATION_BATCH_VERSION,
    };
    use medulla_protocol_types::mutation_batch::{
        MutationBatch, MutationOperation, VersionExpectation, MUTATION_ACTOR_HEADER,
    };

    let identity = MutationScopeIdentity::graph(
        ScopeTenantId::new(tenant).unwrap(),
        LogicalName::new(GRAPH_FNAME).unwrap(),
        IncarnationId::new("incarnation:test:object-restore").unwrap(),
    );
    let batch_id = format!("b{index}");
    let actor = format!("principal:sha256:{}", "b".repeat(64));
    let mut batch = MutationBatch {
        graph_owner_tenant: None,
        schema_version: MUTATION_BATCH_VERSION,
        batch_id: batch_id.clone(),
        envelope: medulla_store::redb_store::store_graph_names::fixture_operation_envelope(
            &identity, &actor, 17, &batch_id,
        ),
        identity,
        placement_epoch: 1,
        version_expectation: VersionExpectation::Graph(index),
        fencing_token: Some(1),
        authoritative_state: None,
        operations: vec![MutationOperation {
            ordinal: 0,
            surface: MutationSurface::Transaction,
            domain: DurabilityDomain::GraphRows,
            method,
        }]
        .into(),
        outbox: vec![MutationOutboxIntent {
            topic: "projection.restore".to_string(),
            key: batch_id,
            payload: rmp_serde::to_vec_named(&serde_json::json!({"event": index})).unwrap(),
            headers: std::collections::BTreeMap::from([(MUTATION_ACTOR_HEADER.to_string(), actor)]),
        }]
        .into(),
        created_at_ms: 10,
    };
    let schema_digest = batch
        .envelope
        .operation()
        .expect("fixture carries an operation envelope")
        .method_schema_digest;
    batch.reseal_envelope(schema_digest).unwrap();
    batch
}

#[cfg(feature = "redb")]
const GRAPH_FNAME: &str = "restore-graph";

// spec: MEDULLA-OBJECT-STORAGE-BACKEND-R002.5
// Three commits of one engine publish to the root; a fresh local store restores the head into
// itself, every batch present and the graph version installed, and a corrupted segment refuses
// the restore by digest.
#[cfg(feature = "redb")]
#[tokio::test]
async fn restore_materializes_head_into_an_empty_local_store() {
    use futures_util::TryStreamExt;
    use medulla_server_api::api::persistence::PersistenceBackend;

    let store = Arc::new(InMemory::new());
    let source_dir = tempfile::tempdir().unwrap();
    let mut source =
        crate::redb_backend::RedbBackend::open(source_dir.path().to_string_lossy().to_string(), 64)
            .unwrap();
    source
        .register_graph(GRAPH_FNAME, "restore-graph", GraphType::Commons)
        .await
        .unwrap();
    source
        .attach_object_store(Arc::new(backend(store.clone())), Arc::default())
        .unwrap();
    for index in 0..3 {
        PersistenceBackend::commit_mutation_batch(
            &source,
            GRAPH_FNAME,
            &node_batch(index),
            None,
            1_000 + index,
        )
        .await
        .expect("the batch commits and publishes");
    }

    // A fresh store restores the head: every published entry replays, and the graph version
    // is the head's.
    let target_dir = tempfile::tempdir().unwrap();
    let target =
        crate::redb_backend::RedbBackend::open(target_dir.path().to_string_lossy().to_string(), 64)
            .unwrap();
    let applied = backend(store.clone())
        .restore_into(&target, &EngineHold::default())
        .await
        .unwrap();
    assert_eq!(applied, 3);
    for index in 0..3 {
        let record =
            PersistenceBackend::read_mutation_batch(&target, GRAPH_FNAME, &format!("b{index}"))
                .await
                .unwrap();
        assert!(record.is_some(), "batch b{index} is in the restored ledger");
    }
    let (name, graph_type, version) = target.graph_identity(GRAPH_FNAME).unwrap().unwrap();
    assert_eq!(
        (name.as_str(), graph_type, version),
        ("restore-graph", GraphType::Commons, 3)
    );

    // A restore that finds the graph already at the head applies nothing.
    assert_eq!(
        backend(store.clone())
            .restore_into(&target, &EngineHold::default())
            .await
            .unwrap(),
        0
    );

    // A corrupted segment refuses the restore by digest, and the root is never written.
    let segments: Vec<_> = store
        .list(Some(&ObjPath::from(ROOT)))
        .try_collect()
        .await
        .unwrap();
    let segment = segments
        .iter()
        .find(|meta| meta.location.as_ref().contains("/segments/"))
        .expect("the root holds a segment");
    store
        .put(&segment.location, b"corrupted".to_vec().into())
        .await
        .unwrap();
    let damaged_dir = tempfile::tempdir().unwrap();
    let damaged = crate::redb_backend::RedbBackend::open(
        damaged_dir.path().to_string_lossy().to_string(),
        64,
    )
    .unwrap();
    let refusal = backend(store)
        .restore_into(&damaged, &EngineHold::default())
        .await
        .unwrap_err();
    assert!(
        refusal.starts_with("OBJECT_SEGMENT_DIGEST_MISMATCH"),
        "{refusal}"
    );
}

// spec: MEDULLA-IDENTITY-R765.9
// A tenant graph that a store restores from the root names the same owner as its source.
#[cfg(feature = "redb")]
#[tokio::test]
async fn a_restored_tenant_graph_keeps_its_recorded_owner() {
    use medulla_server_api::api::persistence::PersistenceBackend;

    let store = Arc::new(InMemory::new());
    let open = |dir: &tempfile::TempDir| {
        crate::redb_backend::RedbBackend::open(dir.path().to_string_lossy().to_string(), 64)
            .unwrap()
    };
    let (source_dir, target_dir) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut source = open(&source_dir);
    source
        .register_owned_graph(
            GRAPH_FNAME,
            "owned-graph",
            GraphType::Tenant,
            Some("acme".to_string()),
            None,
        )
        .await
        .unwrap();
    source
        .attach_object_store(Arc::new(backend(store.clone())), Arc::default())
        .unwrap();
    for index in 0..2 {
        PersistenceBackend::commit_mutation_batch(
            &source,
            GRAPH_FNAME,
            &node_batch(index),
            None,
            1_000 + index,
        )
        .await
        .expect("the batch commits and publishes");
    }

    let target = open(&target_dir);
    assert_eq!(
        backend(store)
            .restore_into(&target, &EngineHold::default())
            .await
            .unwrap(),
        2
    );
    assert_eq!(
        target.graph_owner(GRAPH_FNAME).unwrap().as_deref(),
        Some("acme")
    );
}

// spec: MEDULLA-OBJECT-STORAGE-BACKEND-R003.3
// The first commit on an empty root writes the snapshot, one batch segment, a create-only manifest
// and a create-only HEAD at version 1; the second publishes at version 2; a root whose next
// manifest was already taken refuses the third with OBJECT_PUBLISH_STALE.
#[tokio::test]
async fn first_commit_bootstraps_head_and_later_commits_publish() {
    let store = Arc::new(InMemory::new());
    let publisher = backend(store.clone());
    let snapshot = b"owner-table-dump".to_vec();
    let last = CommitName {
        batch_id: "batch:seven".to_string(),
        committed_at_ms: 7,
    };
    let with_data = GraphBootstrap {
        graph_name: "named-graph".to_string(),
        graph_type: GraphType::Commons,
        owner: None,
        incarnation_id: None,
        event: medulla_types_contract::object_root_machine::ObjectRootEvent::Commit,
        graph_version: 0,
        left_behind_at: None,
        seal_key_id: None,
        commit: named(1),
        holds: &|_, _| Ok(true),
        base: &|| {
            Ok(RootBase {
                rows: snapshot.clone(),
                commit: Some(last.clone()),
            })
        },
    };
    let first = to_vec_named(&["first-rows"]).unwrap();
    let ack = publisher
        .commit_mutation_batch(TENANT, GRAPH, &first, Some(1), &with_data)
        .await
        .unwrap();
    assert_eq!(ack.version, 1);
    assert_eq!(head(&store).await.version, 1);
    let fetcher = medulla_storage_recovery::object::fetch::ObjectFetcher::new(store.clone(), ROOT);
    let one = fetcher.materialize(TENANT, GRAPH, 1).await.unwrap();
    assert_eq!(one.snapshot.bytes, snapshot);
    assert_eq!(one.batches.len(), 1);
    assert_eq!(one.batches[0].bytes, first);

    let second = to_vec_named(&["second-rows"]).unwrap();
    let ack = publisher
        .commit_mutation_batch(
            TENANT,
            GRAPH,
            &second,
            Some(2),
            &GraphBootstrap {
                graph_version: 1,
                ..with_data.clone()
            },
        )
        .await
        .unwrap();
    assert_eq!(ack.version, 2);
    assert_eq!(head(&store).await.version, 2);
    let two = fetcher.materialize(TENANT, GRAPH, 2).await.unwrap();
    assert_eq!(two.batches.len(), 2);
    assert_eq!(two.batches[1].bytes, second);

    // A manifest of version 3 without its `HEAD` is no version of the root: it is passed over.
    store
        .put(
            &ObjPath::from(format!("{}/manifests/{:020}.json", base(), 3)),
            manifest_bytes(3, Some(2), Vec::new()).into(),
        )
        .await
        .unwrap();
    let third = to_vec_named(&["third-rows"]).unwrap();
    let now = GraphBootstrap {
        graph_version: 2,
        ..with_data.clone()
    };
    let ack = publisher
        .commit_mutation_batch(TENANT, GRAPH, &third, Some(3), &now)
        .await
        .unwrap();
    assert_eq!(ack.version, 4);
    let four = fetcher.materialize(TENANT, GRAPH, 4).await.unwrap();
    assert_eq!((four.parent_version, four.batches.len()), (Some(2), 3));

    // Another engine moved the root: every later commit from here is refused, and none lands.
    for _again in 0..2 {
        let refusal = publisher
            .commit_mutation_batch(TENANT, GRAPH, &third, Some(3), &now)
            .await
            .unwrap_err();
        assert_eq!(refusal.wire_code(), "OBJECT_PUBLISH_STALE");
        assert!(
            format!("{refusal:?}").contains("at version 3"),
            "{refusal:?}"
        );
    }
    assert_eq!(head(&store).await.version, 4);
}

// spec: MEDULLA-OBJECT-STORAGE-BACKEND-R002.4
// The server reads `MEDULLA_STORAGE_BACKEND` once at startup. Unset, empty or `local` opens
// nothing; an `object_store` spec whose secret variable is unset and a spec of an unknown
// variant each refuse with their wire code, before the listener opens. The test hands the
// setting and the secrets in, so it touches no process state.
#[test]
fn open_from_setting_refuses_an_unset_secret_and_an_unknown_variant_before_the_listener() {
    use crate::object_store_backend::open_from_setting;
    use medulla_storage_backend_spec::SecretRef;

    let none = secrets(&[]);
    assert!(
        open_from_setting(None, &none).unwrap().is_none(),
        "unset opens nothing"
    );
    for local in ["", "local", "  local  "] {
        assert!(
            open_from_setting(Some(local), &none).unwrap().is_none(),
            "{local:?} opens nothing"
        );
    }

    // The bucket variable is unset: the secret reference does not resolve.
    let without_bucket = secrets(&[
        ("R2_4_ENDPOINT", "http://127.0.0.1:9000"),
        ("R2_4_ROOT", "root-a"),
    ]);
    let spec = StorageBackendSpec::ObjectStore {
        endpoint: Some(SecretRef("R2_4_ENDPOINT".into())),
        bucket: Some(SecretRef("R2_4_BUCKET".into())),
        root: Some(SecretRef("R2_4_ROOT".into())),
        durability: Some(DurabilityClass::ObjectStoreConditionalPut),
        layout_digest: Some(pinned_digest()),
    };
    let setting = serde_json::to_string(&spec).unwrap();
    let error =
        open_from_setting(Some(&setting), &without_bucket).expect_err("the unset secret refuses");
    assert!(
        error.starts_with("OBJECT_STORE_SECRET_UNRESOLVED:"),
        "{error}"
    );

    // An unknown variant is not a backend.
    let error = open_from_setting(Some(r#"{"variant":"tape"}"#), &none)
        .expect_err("the unknown variant refuses");
    assert!(error.starts_with("STORAGE_BACKEND_UNKNOWN:"), "{error}");
}

// spec: MEDULLA-OBJECT-STORAGE-BACKEND-R003.3
// The first commit on an empty root bootstraps version zero and publishes version 1: `HEAD`
// names version 1, the manifest holds the snapshot and one batch segment. The second commit
// publishes version 2. A `HEAD` that lost the fence refuses `OBJECT_PUBLISH_STALE` and the
// commit is not acked.
#[tokio::test]
async fn a_crash_between_manifest_and_head_leaves_head_and_the_next_commit_lands() {
    use medulla_storage_recovery::object::fetch::ObjectFetcher;

    let crashy = CrashyStore::new(false, true);
    let backend = backend(crashy.clone());
    let fetcher = ObjectFetcher::new(crashy.clone(), ROOT);

    let first = to_vec_named(&["first-rows"]).unwrap();
    let ack = backend
        .commit_mutation_batch(TENANT, GRAPH, &first, Some(1), &bootstrap())
        .await
        .unwrap();
    assert_eq!(ack.version, 1);
    assert_eq!(head(&crashy.inner).await.version, 1);
    let zero = fetcher.materialize(TENANT, GRAPH, 0).await.unwrap();
    assert!(
        zero.batches.is_empty(),
        "version zero holds the snapshot only"
    );
    let one = fetcher.materialize(TENANT, GRAPH, 1).await.unwrap();
    assert_eq!(one.snapshot.bytes, zero.snapshot.bytes);
    assert_eq!(one.batches.len(), 1);
    assert_eq!(one.batches[0].bytes, first);
    assert_eq!(one.graph_version, 1);

    let second = to_vec_named(&["second-rows"]).unwrap();
    let ack = backend
        .commit_mutation_batch(TENANT, GRAPH, &second, Some(2), &at(1))
        .await
        .unwrap();
    assert_eq!(ack.version, 2);
    let two = fetcher.materialize(TENANT, GRAPH, 2).await.unwrap();
    assert_eq!(two.batches.len(), 2);
    assert_eq!(two.batches[1].bytes, second);

    // A crash between the manifest and `HEAD` leaves an orphan manifest at version 3: the
    // root stays at version 2, and the retry passes the orphan over.
    let third = to_vec_named(&["third-rows"]).unwrap();
    crashy.arm();
    assert_eq!(
        backend
            .commit_mutation_batch(TENANT, GRAPH, &third, Some(3), &at(2))
            .await
            .unwrap_err()
            .wire_code(),
        "OBJECT_HEAD_MISSING"
    );
    crashy.disarm();
    assert_eq!(head(&crashy.inner).await.version, 2);
    let ack = backend
        .commit_mutation_batch(TENANT, GRAPH, &third, Some(3), &at(2))
        .await
        .unwrap();
    assert_eq!(ack.version, 4);
    let four = fetcher.materialize(TENANT, GRAPH, 4).await.unwrap();
    assert_eq!((four.parent_version, four.batches.len()), (Some(2), 3));
}

// spec: MEDULLA-IDENTITY-R765.9
// A graph that is deleted and created again by another tenant has a root of its own: a store that
// restores it holds the second graph alone, under the second owner, and a deleted graph stays
// deleted in a store that restores the root.
#[cfg(feature = "redb")]
#[tokio::test]
async fn a_recreated_tenant_graph_restores_under_its_second_owner() {
    use medulla_protocol_types::protocol::Method;
    use medulla_server_api::api::persistence::PersistenceBackend;

    let store = Arc::new(InMemory::new());
    let open = |dir: &tempfile::TempDir| {
        crate::redb_backend::RedbBackend::open(dir.path().to_string_lossy().to_string(), 64)
            .unwrap()
    };
    let create = || Method::CreateGraph {
        graph_name: GRAPH_FNAME.to_string(),
        graph_type: GraphType::Tenant,
    };
    let node = |id: &str| Method::AddNode {
        node_id: id.to_string(),
        properties_msgpack: rmp_serde::to_vec_named(&serde_json::json!({"id": id})).unwrap(),
    };
    let source_dir = tempfile::tempdir().unwrap();
    let mut source = open(&source_dir);
    source
        .attach_object_store(Arc::new(backend(store.clone())), Arc::default())
        .unwrap();
    let steps = [
        ("acme", create()),
        ("acme", node("first")),
        (
            "acme",
            Method::DeleteGraph {
                graph_name: GRAPH_FNAME.to_string(),
            },
        ),
        ("globex", create()),
        ("globex", node("second")),
    ];
    for (index, (tenant, method)) in steps.into_iter().enumerate() {
        let index = index as u64;
        PersistenceBackend::commit_mutation_batch(
            &source,
            GRAPH_FNAME,
            &tenant_batch(tenant, index, method),
            None,
            1_000 + index,
        )
        .await
        .unwrap_or_else(|error| panic!("step {index} commits and publishes: {error}"));

        let restored_dir = tempfile::tempdir().unwrap();
        let restored = open(&restored_dir);
        backend(store.clone())
            .restore_into(&restored, &EngineHold::default())
            .await
            .unwrap();
        let (nodes, owner) = match index {
            0 => (vec![], Some("acme")),
            1 => (vec!["first"], Some("acme")),
            2 => (vec![], None),
            3 => (vec![], Some("globex")),
            _ => (vec!["second"], Some("globex")),
        };
        for reached in [&source, &restored] {
            assert_eq!(
                reached.graph_owner(GRAPH_FNAME).unwrap().as_deref(),
                owner,
                "owner after step {index}"
            );
            assert_eq!(
                reached.graph_identity(GRAPH_FNAME).unwrap().is_some(),
                owner.is_some(),
                "catalog row after step {index}"
            );
            let mut present = Vec::new();
            for id in ["first", "second"] {
                if PersistenceBackend::read_node(reached, GRAPH_FNAME, id)
                    .await
                    .unwrap()
                    .is_some()
                {
                    present.push(id);
                }
            }
            assert_eq!(present, nodes, "rows after step {index}");
        }
        // The engine that wrote the root starts again on its own store.
        assert_eq!(
            backend(store.clone())
                .restore_into(&source, &EngineHold::default())
                .await
                .unwrap(),
            0,
            "a store at the head applies nothing after step {index}"
        );
    }
}

// spec: MEDULLA-IDENTITY-R765.9
// A store that holds a graph of one tenant refuses a root whose graph of that name belongs to
// another tenant, and keeps its own rows and owner; a root without a recorded owner is no
// contradiction.
#[cfg(feature = "redb")]
#[tokio::test]
async fn a_root_of_another_owner_does_not_replace_a_local_graph() {
    use medulla_server_api::api::persistence::PersistenceBackend;

    let store = Arc::new(InMemory::new());
    let filled = async |dir: &tempfile::TempDir, owner: Option<&str>, nodes: u64, publish: bool| {
        let mut redb =
            crate::redb_backend::RedbBackend::open(dir.path().to_string_lossy().to_string(), 64)
                .unwrap();
        redb.register_owned_graph(
            GRAPH_FNAME,
            GRAPH_FNAME,
            GraphType::Tenant,
            owner.map(str::to_string),
            None,
        )
        .await
        .unwrap();
        if publish {
            redb.attach_object_store(Arc::new(backend(store.clone())), Arc::default())
                .unwrap();
        }
        for index in 0..nodes {
            PersistenceBackend::commit_mutation_batch(
                &redb,
                GRAPH_FNAME,
                &node_batch(index),
                None,
                1_000 + index,
            )
            .await
            .unwrap();
        }
        redb
    };
    let (root_dir, other_dir, silent_dir) = (
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
    );
    let _source = filled(&root_dir, Some("globex"), 3, true).await;

    let other = filled(&other_dir, Some("acme"), 1, false).await;
    let refusal = backend(store.clone())
        .restore_into(&other, &EngineHold::default())
        .await
        .unwrap_err();
    assert!(refusal.starts_with("CONFLICT: "), "{refusal}");
    assert_eq!(
        other.graph_owner(GRAPH_FNAME).unwrap().as_deref(),
        Some("acme")
    );
    assert_eq!(other.graph_identity(GRAPH_FNAME).unwrap().unwrap().2, 1);

    let silent = filled(&silent_dir, None, 0, false).await;
    assert_eq!(
        backend(store.clone())
            .restore_into(&silent, &EngineHold::default())
            .await
            .unwrap(),
        3
    );
    assert_eq!(
        silent.graph_owner(GRAPH_FNAME).unwrap().as_deref(),
        Some("globex")
    );
}

/// A local store with one graph under one incarnation, as a copy has it, and `nodes` of its rows.
#[cfg(feature = "redb")]
async fn copied(dir: &std::path::Path, nodes: u64) -> crate::redb_backend::RedbBackend {
    let redb = crate::redb_backend::RedbBackend::open(dir.to_string_lossy().to_string(), 64);
    filled(redb.unwrap(), nodes).await
}

#[cfg(feature = "redb")]
async fn filled(
    redb: crate::redb_backend::RedbBackend,
    nodes: u64,
) -> crate::redb_backend::RedbBackend {
    use medulla_server_api::api::persistence::PersistenceBackend;
    redb.register_owned_graph(
        GRAPH_FNAME,
        GRAPH_FNAME,
        GraphType::Tenant,
        Some("acme".to_string()),
        Some("incarnation:test:object-restore".to_string()),
    )
    .await
    .unwrap();
    for index in 0..nodes {
        PersistenceBackend::commit_mutation_batch(
            &redb,
            GRAPH_FNAME,
            &node_batch(index),
            None,
            1_000 + index,
        )
        .await
        .unwrap();
    }
    redb
}

#[cfg(feature = "redb")]
async fn add(redb: &crate::redb_backend::RedbBackend, index: u64) -> Result<(), String> {
    use medulla_server_api::api::persistence::PersistenceBackend;
    let version = redb.graph_identity(GRAPH_FNAME)?.map_or(0, |found| found.2);
    let method = medulla_protocol_types::protocol::Method::AddNode {
        node_id: format!("node-{index}"),
        properties_msgpack: rmp_serde::to_vec_named(&serde_json::json!({"n": index})).unwrap(),
    };
    let batch = tenant_batch("restore-tenant", version, method);
    PersistenceBackend::commit_mutation_batch(redb, GRAPH_FNAME, &batch, None, 1_000 + index)
        .await
        .map(|_| ())
}

#[cfg(feature = "redb")]
fn held(dir: &std::path::Path) -> Arc<EngineHold> {
    medulla_direct_state::hold::hold_restored(dir, "restored", 1, 2).unwrap();
    EngineHold::open(dir)
}

#[cfg(feature = "redb")]
fn release(hold: &EngineHold) {
    hold.release(medulla_direct_state::hold::Release {
        at_ms: 3,
        by: "ada".to_string(),
        request: "request-1".to_string(),
        drop_before_ms: None,
    })
    .unwrap();
}

// spec: MEDULLA-DURABLE-KERNEL-R862.26
// A held engine writes nothing to the root: a commit is refused by name, its own bookkeeping stays
// here, and the root is as the first engine left it. After the release the next commit begins the
// root anew, with that bookkeeping, and a store that opens the root has everything.
#[cfg(feature = "redb")]
#[tokio::test]
async fn a_held_engine_leaves_the_root_alone_and_takes_it_over_after_its_release() {
    use medulla_storage_recovery::object::fetch::ObjectFetcher;

    let store = Arc::new(InMemory::new());
    let tenant = crate::object_store_backend::OBJECT_ROOT_TENANT;
    let fetcher = ObjectFetcher::new(store.clone(), ROOT);
    let (first_dir, copy_dir) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut first = copied(first_dir.path(), 0).await;
    first
        .attach_object_store(Arc::new(backend(store.clone())), Arc::default())
        .unwrap();
    add(&first, 0).await.unwrap();
    add(&first, 1).await.unwrap();
    drop(first);
    let before = fetcher.head(tenant, GRAPH_FNAME).await.unwrap();

    let mut copy = copied(copy_dir.path(), 2).await;
    let hold = held(copy_dir.path());
    copy.attach_object_store(Arc::new(backend(store.clone())), hold.clone())
        .unwrap();
    let refused = add(&copy, 2).await.unwrap_err();
    assert!(refused.contains("ENGINE_HELD: "), "{refused}");
    copy.replay_version_bump(GRAPH_FNAME, "own-1")
        .await
        .unwrap();
    copy.replay_version_bump(GRAPH_FNAME, "own-2")
        .await
        .unwrap();
    assert_eq!(copy.graph_identity(GRAPH_FNAME).unwrap().unwrap().2, 4);
    assert_eq!(fetcher.head(tenant, GRAPH_FNAME).await.unwrap(), before);

    // A restart, still held or released, keeps what is only here.
    assert_eq!(copy.object_root_moved(true).await.unwrap(), [""; 0]);
    release(&hold);
    let reopened = EngineHold::open(copy_dir.path());
    let read = backend(store.clone()).restore_into(&copy, &reopened).await;
    assert_eq!(read, Ok(0));

    add(&copy, 2).await.unwrap();
    add(&copy, 3).await.unwrap();
    assert_eq!(
        EngineHold::open(copy_dir.path()).root_version(GRAPH_FNAME),
        None
    );
    let fresh_dir = tempfile::tempdir().unwrap();
    let fresh =
        crate::redb_backend::RedbBackend::open(fresh_dir.path().to_string_lossy().to_string(), 64)
            .unwrap();
    backend(store.clone())
        .restore_into(&fresh, &EngineHold::default())
        .await
        .unwrap();
    assert_eq!(fresh.graph_identity(GRAPH_FNAME).unwrap().unwrap().2, 6);
    use medulla_server_api::api::persistence::PersistenceBackend;
    assert!(fresh
        .read_node_blocking(GRAPH_FNAME, "node-3")
        .unwrap()
        .is_some());
}

// spec: MEDULLA-DURABLE-KERNEL-R862.26
// A restore counts the graph version on by one, as one more commit of the first engine does. Equal
// versions with different content are told apart, and different versions of the same content too.
#[cfg(feature = "redb")]
#[tokio::test]
async fn a_restored_engine_tells_its_own_count_from_a_commit_of_the_first_one() {
    let store = Arc::new(InMemory::new());
    let (first_dir, copy_dir) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut first = copied(first_dir.path(), 0).await;
    first
        .attach_object_store(Arc::new(backend(store.clone())), Arc::default())
        .unwrap();
    add(&first, 0).await.unwrap();

    let mut copy = copied(copy_dir.path(), 1).await;
    copy.replay_version_bump(GRAPH_FNAME, "own-1")
        .await
        .unwrap();
    let hold = held(copy_dir.path());
    copy.attach_object_store(Arc::new(backend(store.clone())), hold.clone())
        .unwrap();
    assert_eq!(copy.object_root_moved(false).await.unwrap(), [""; 0]);

    add(&first, 1).await.unwrap();
    let version = |redb: &crate::redb_backend::RedbBackend| {
        redb.graph_identity(GRAPH_FNAME).unwrap().unwrap().2
    };
    assert_eq!(version(&first), version(&copy));
    let moved = copy.object_root_moved(true).await.unwrap();
    assert!(moved[0].contains("not in this store"), "{moved:?}");
    assert_eq!(hold.root_version(GRAPH_FNAME), None);

    // On a root that has only what the copy has, the next commit lands.
    let own = Arc::new(InMemory::new());
    let first_dir = tempfile::tempdir().unwrap();
    let mut first = copied(first_dir.path(), 0).await;
    first
        .attach_object_store(Arc::new(backend(own.clone())), Arc::default())
        .unwrap();
    add(&first, 0).await.unwrap();
    let copy_dir = tempfile::tempdir().unwrap();
    let mut copy = copied(copy_dir.path(), 1).await;
    copy.replay_version_bump(GRAPH_FNAME, "own-1")
        .await
        .unwrap();
    let hold = held(copy_dir.path());
    copy.attach_object_store(Arc::new(backend(own)), hold.clone())
        .unwrap();
    assert_eq!(copy.object_root_moved(true).await.unwrap(), [""; 0]);
    release(&hold);
    add(&copy, 1).await.unwrap();
    let refused = add(&first, 1).await.unwrap_err();
    assert!(refused.contains("OBJECT_PUBLISH_STALE: "), "{refused}");
}

// spec: MEDULLA-DURABLE-KERNEL-R862.26
// The first engine went on: the release names the graph, and if both engines run all the same,
// only the commits of one of them reach the root. The other one is refused each time.
#[cfg(feature = "redb")]
#[tokio::test]
async fn two_engines_on_one_root_never_mix_their_commits() {
    let store = Arc::new(InMemory::new());
    let (first_dir, copy_dir) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut first = copied(first_dir.path(), 0).await;
    first
        .attach_object_store(Arc::new(backend(store.clone())), Arc::default())
        .unwrap();
    add(&first, 0).await.unwrap();

    let mut copy = copied(copy_dir.path(), 1).await;
    let hold = held(copy_dir.path());
    copy.attach_object_store(Arc::new(backend(store.clone())), hold.clone())
        .unwrap();
    copy.replay_version_bump(GRAPH_FNAME, "own-1")
        .await
        .unwrap();
    assert_eq!(copy.object_root_moved(false).await.unwrap(), [""; 0]);
    // As many versions as the copy moved on by itself: the count alone does not tell.
    add(&first, 1).await.unwrap();
    let moved = copy.object_root_moved(false).await.unwrap();
    assert!(moved[0].contains(GRAPH_FNAME), "{moved:?}");

    release(&hold);
    for _again in 0..2 {
        let refused = add(&copy, 9).await.unwrap_err();
        assert!(refused.contains("OBJECT_PUBLISH_STALE: "), "{refused}");
    }
    let read = backend(store.clone()).restore_into(&copy, &hold).await;
    assert!(read.unwrap_err().starts_with("OBJECT_PUBLISH_STALE: "));
    add(&first, 2).await.unwrap();
}

/// An open of `redb` on the root, as a start of the engine does it.
#[cfg(feature = "redb")]
async fn restart(
    store: &Arc<InMemory>,
    redb: &crate::redb_backend::RedbBackend,
    hold: &EngineHold,
) -> Result<usize, String> {
    backend(store.clone()).restore_into(redb, hold).await
}

// spec: MEDULLA-DURABLE-KERNEL-R862.26
// Two copies of one engine are both released at the same root. One begins the root anew; the other
// one starts again, finds the root at a version it has itself, and does not go on with it.
#[cfg(feature = "redb")]
#[tokio::test]
async fn a_second_copy_does_not_take_the_root_of_the_first_for_its_own() {
    let store = Arc::new(InMemory::new());
    let dirs = [(); 3].map(|()| tempfile::tempdir().unwrap());
    let mut first = copied(dirs[0].path(), 0).await;
    first
        .attach_object_store(Arc::new(backend(store.clone())), Arc::default())
        .unwrap();
    add(&first, 0).await.unwrap();
    let mut copies = Vec::new();
    for (dir, own) in [(&dirs[1], 1), (&dirs[2], 2)] {
        let mut copy = copied(dir.path(), 1).await;
        let hold = held(dir.path());
        copy.attach_object_store(Arc::new(backend(store.clone())), hold.clone())
            .unwrap();
        for count in 0..own {
            copy.replay_version_bump(GRAPH_FNAME, &format!("own-{count}"))
                .await
                .unwrap();
        }
        assert_eq!(copy.object_root_moved(true).await.unwrap(), [""; 0]);
        release(&hold);
        copies.push(copy);
    }
    let [one, other] = copies.try_into().ok().unwrap();
    add(&one, 1).await.unwrap();
    let version = |redb: &crate::redb_backend::RedbBackend| {
        redb.graph_identity(GRAPH_FNAME).unwrap().unwrap().2
    };
    assert_eq!((version(&one), version(&other)), (3, 3));

    for _again in 0..2 {
        let refused = restart(&store, &other, &EngineHold::open(dirs[2].path()))
            .await
            .unwrap_err();
        assert!(refused.starts_with("OBJECT_PUBLISH_STALE: "), "{refused}");
        assert!(refused.contains("not in this store"), "{refused}");
    }
    assert_eq!(
        restart(&store, &one, &EngineHold::open(dirs[1].path())).await,
        Ok(0)
    );
}

// spec: MEDULLA-DURABLE-KERNEL-R862.26
// A restored engine that was released without an object root gets one later, that of the first
// engine, which has committed as often as the restore counted on.
#[cfg(feature = "redb")]
#[tokio::test]
async fn an_object_root_that_is_configured_after_the_release_is_compared_too() {
    let store = Arc::new(InMemory::new());
    let (first_dir, copy_dir) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut first = copied(first_dir.path(), 0).await;
    first
        .attach_object_store(Arc::new(backend(store.clone())), Arc::default())
        .unwrap();
    add(&first, 0).await.unwrap();
    add(&first, 1).await.unwrap();

    let copy = copied(copy_dir.path(), 1).await;
    copy.replay_version_bump(GRAPH_FNAME, "restored")
        .await
        .unwrap();
    release(&held(copy_dir.path()));
    let refused = restart(&store, &copy, &EngineHold::open(copy_dir.path()))
        .await
        .unwrap_err();
    assert!(refused.starts_with("OBJECT_PUBLISH_STALE: "), "{refused}");
    assert!(refused.contains("at version 2"), "{refused}");
}

// spec: MEDULLA-OBJECT-STORAGE-BACKEND-R002.5
// A drain and a version bump have an id of their own in the store that applies them. A start finds
// them again. A maintenance write that does not name the commit is another one.
#[cfg(feature = "redb")]
#[tokio::test]
async fn a_store_that_applied_a_drain_and_a_version_bump_starts_again_on_the_root() {
    let store = Arc::new(InMemory::new());
    let dirs = [(); 2].map(|()| tempfile::tempdir().unwrap());
    let mut first = copied(dirs[0].path(), 0).await;
    first
        .attach_object_store(Arc::new(backend(store.clone())), Arc::default())
        .unwrap();
    let methods = || {
        vec![medulla_protocol_types::protocol::Method::AddNode {
            node_id: "drained".to_string(),
            properties_msgpack: rmp_serde::to_vec_named(&serde_json::json!({"n": 1})).unwrap(),
        }]
    };
    let applied = copied(dirs[1].path(), 0).await;
    let hold = EngineHold::default();
    for step in ["drain", "version bump"] {
        match step {
            "drain" => first
                .replay_drain(GRAPH_FNAME, "drain-1", methods())
                .await
                .unwrap(),
            _ => first
                .replay_version_bump(GRAPH_FNAME, "bump-1")
                .await
                .unwrap(),
        }
        assert_eq!(restart(&store, &applied, &hold).await, Ok(1), "{step}");
        assert_eq!(restart(&store, &applied, &hold).await, Ok(0), "{step}");
    }
    first
        .replay_version_bump(GRAPH_FNAME, "bump-2")
        .await
        .unwrap();
    applied
        .bump_version_as(GRAPH_FNAME, "replay_version_bump/7-1:1")
        .unwrap();
    let refused = restart(&store, &applied, &hold).await;
    assert!(refused.unwrap_err().starts_with("OBJECT_PUBLISH_STALE: "));
}

// spec: MEDULLA-DURABLE-KERNEL-R862.26
// Two copies are released without an object root and both write. One gets a root, which begins
// with its rows. The other one does not go on with it: not at the version the rows stand for, and
// not below it, where the rows would replace what it wrote. An empty store takes the root, and
// finds itself again at the next start.
#[cfg(feature = "redb")]
#[tokio::test]
async fn a_root_that_begins_with_rows_is_only_taken_by_a_store_that_has_them_or_is_empty() {
    let store = Arc::new(InMemory::new());
    let hold = EngineHold::default();
    let dirs = [(); 5].map(|()| tempfile::tempdir().unwrap());
    let mut one = copied(dirs[0].path(), 1).await;
    add(&one, 1).await.unwrap();
    add(&one, 2).await.unwrap();
    one.attach_object_store(Arc::new(backend(store.clone())), Arc::default())
        .unwrap();
    add(&one, 3).await.unwrap();

    let version = |redb: &crate::redb_backend::RedbBackend| {
        redb.graph_identity(GRAPH_FNAME).unwrap().unwrap().2
    };
    for (dir, own) in [(&dirs[1], 2), (&dirs[2], 1)] {
        let other = copied(dir.path(), 1).await;
        for index in 0..own {
            add(&other, 7 + index).await.unwrap();
        }
        for _again in 0..2 {
            let refused = restart(&store, &other, &hold).await.unwrap_err();
            assert!(refused.starts_with("OBJECT_PUBLISH_STALE: "), "{refused}");
            assert!(refused.contains("at version 3"), "{refused}");
            assert_eq!(version(&other), 1 + own);
        }
    }
    let empty = copied(dirs[3].path(), 0).await;
    assert_eq!(restart(&store, &one, &hold).await, Ok(0));
    assert_eq!(restart(&store, &empty, &hold).await, Ok(1));
    assert_eq!(restart(&store, &empty, &hold).await, Ok(0));
    assert_eq!(version(&empty), 4);

    // A start that stopped after the rows and before the entries goes on from there.
    let stopped = copied(dirs[4].path(), 0).await;
    let commit = one.commit_at(GRAPH_FNAME, 3).await.unwrap();
    stopped
        .restore_graph_rows(GRAPH_FNAME, Vec::new(), Vec::new(), Vec::new(), (3, commit))
        .await
        .unwrap();
    assert_eq!(restart(&store, &stopped, &hold).await, Ok(1));
}

// spec: MEDULLA-DURABLE-KERNEL-R862.26
// Two copies of one engine wrote apart from each other when they get the same empty root. One
// begins it. The other one is refused at each commit: at the version the root began at, and at
// the version of the first commit after it.
#[cfg(feature = "redb")]
#[tokio::test]
async fn two_copies_at_one_version_do_not_mix_in_an_empty_root() {
    for (own, began_only) in [(1, true), (2, false)] {
        let store = Arc::new(CrashyStore {
            inner: InMemory::new(),
            fault: AtomicBool::new(began_only),
            fail_manifest: false,
            fail_head: false,
            head_lands: false,
            fail_first_commit: true,
        });
        let dirs = [(); 2].map(|()| tempfile::tempdir().unwrap());
        let mut one = copied(dirs[0].path(), 1).await;
        add(&one, 1).await.unwrap();
        let mut other = copied(dirs[1].path(), 1).await;
        for index in 0..own {
            add(&other, 7 + index).await.unwrap();
        }
        for copy in [&mut one, &mut other] {
            copy.attach_object_store(Arc::new(backend(store.clone())), Arc::default())
                .unwrap();
        }
        assert_eq!(add(&one, 2).await.is_err(), began_only);
        store.disarm();
        for _again in 0..2 {
            let refused = add(&other, 9).await.unwrap_err();
            assert!(refused.contains("OBJECT_PUBLISH_STALE: "), "{refused}");
            assert!(refused.contains("not in this store"), "{refused}");
        }
        add(&one, 3).await.unwrap();
    }
}

// spec: MEDULLA-DURABLE-KERNEL-R862.26
// A copy stops after the first manifest of a root and before its `HEAD`. Another copy at the same
// version begins the root with its own rows, and a store that opens it gets those.
#[cfg(feature = "redb")]
#[tokio::test]
async fn a_first_manifest_without_a_head_is_replaced_by_the_store_that_begins_the_root() {
    let store = CrashyStore::new(false, true);
    let dirs = [(); 3].map(|()| tempfile::tempdir().unwrap());
    let mut stopped = copied(dirs[0].path(), 1).await;
    add(&stopped, 1).await.unwrap();
    stopped
        .attach_object_store(Arc::new(backend(store.clone())), Arc::default())
        .unwrap();
    store.arm();
    add(&stopped, 7).await.unwrap_err();
    store.disarm();

    let mut other = copied(dirs[1].path(), 1).await;
    add(&other, 8).await.unwrap();
    other
        .attach_object_store(Arc::new(backend(store.clone())), Arc::default())
        .unwrap();
    add(&other, 9).await.unwrap();

    let empty = copied(dirs[2].path(), 0).await;
    let hold = EngineHold::default();
    let taken = backend(store.clone()).restore_into(&empty, &hold).await;
    assert_eq!(taken, Ok(1));
    let last = other.commit_at(GRAPH_FNAME, 2).await.unwrap();
    assert!(empty
        .holds_published_commit(GRAPH_FNAME, 2, &last)
        .await
        .unwrap());
    let refused = add(&stopped, 7).await.unwrap_err();
    assert!(refused.contains("OBJECT_PUBLISH_STALE: "), "{refused}");
}

// spec: MEDULLA-DURABLE-KERNEL-R862.26
// A move between shard files counts the graph's version on. A root that begins after it names the
// commit of the move, so the next commit and a start find it.
#[cfg(feature = "redb")]
#[tokio::test]
async fn a_graph_that_was_moved_begins_a_root() {
    let store = Arc::new(InMemory::new());
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().to_string_lossy().to_string();
    let redb = crate::redb_backend::RedbBackend::open_with_shards(folder, 64, 2).unwrap();
    let mut redb = filled(redb, 2).await.with_catalog(Arc::new(
        medulla_persistence_shardops::tenant_catalog::TenantCatalog::in_memory(),
    ));
    let to = (redb.shard_of(GRAPH_FNAME) + 1) % 2;
    redb.reshard_graph(GRAPH_FNAME, to as u32).await.unwrap();
    assert_eq!(redb.shard_of(GRAPH_FNAME), to);
    redb.attach_object_store(Arc::new(backend(store.clone())), Arc::default())
        .unwrap();
    add(&redb, 5).await.unwrap();
    add(&redb, 6).await.unwrap();
    assert_eq!(restart(&store, &redb, &EngineHold::default()).await, Ok(0));
}
