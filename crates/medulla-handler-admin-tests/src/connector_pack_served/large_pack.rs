//! One connector with one tool for each operation of a large API, from its import to its catalog
//! (MEDULLA-TYPED-PACKS-R106.16, MEDULLA-TYPED-PACKS-R106.19).

use std::time::Instant;

use medulla_catalog_types::connector_pack::overview::PackCatalogProgress;
use medulla_catalog_types::connector_pack::{
    describe::StatementOutcome, ConnectorPackIndex, PackImportResult, PackViolationCode,
};
use medulla_handler_admin::connector_pack_projection::worker::test_access::native_sweep;
use medulla_method_contract::contract::{BoundedVec, ResourceId};
use medulla_persistence_catalog_ledgers::connector_pack::describe::ConnectorPackDescribeExt;
use medulla_persistence_records::agent_library::AgentLibraryStateExt;

use super::agent_library_projection::consumer_standing;
use super::catalog::{describe, served, statement, stored, work, GRAPH};
use super::templates::prompt;
use medulla_handler_admin_test_harness::connector_pack_served::{
    bind, build_pack, head_of, import, imported, ok, skill, tool, Content, Served, ADMIN, TENANT,
};
use medulla_protocol_types::protocol::Method;

/// No connector known today has half as many.
const TOOLS: usize = 25_000;
const NAME: &str = "large-pack";
const NATIVE: &str = "native-component-projection";

/// The tools, the first `changed` of them in a second form, with a skill and a prompt.
fn entries(tools: usize, changed: usize) -> Vec<Content> {
    let mut all: Vec<Content> = (0..tools)
        .map(|at| {
            let version = if at < changed { "Second" } else { "First" };
            let said = format!("{version} form of operation {at} on the records it is made for.");
            tool(NAME, &format!("operation_{at:05}"), &said)
        })
        .collect();
    all.push(skill(NAME, &format!("{NAME}-how"), &[]));
    all.push(prompt(NAME, "clerk", &["operation_00999"]));
    all
}

/// The revision of each tool.
async fn members(served: &Served) -> Vec<u64> {
    let store = served.state.write().await.ensure_agent_library().unwrap();
    store
        .component_heads_with_prefix(TENANT, &format!("mcp:{NAME}/tool/"), usize::MAX)
        .unwrap()
        .iter()
        .map(|entry| entry.entry_revision)
        .collect()
}

/// State the pack and give how many tools its catalog holds.
async fn described(served: &Served, key: &str, index: &ConnectorPackIndex) -> usize {
    let said = describe(served, key, vec![statement(index)]).await;
    assert!(matches!(said[..], [StatementOutcome::Accepted { .. }]));
    work(served).await;
    let store = served.state.write().await.ensure_agent_library().unwrap();
    let connector = ResourceId::new(NAME).unwrap();
    let head = store.described_connector_pack(TENANT, &connector).unwrap();
    let catalog = head.and_then(|head| head.catalog).unwrap();
    assert_eq!(catalog.state(), PackCatalogProgress::Written, "{catalog:?}");
    let held = stored(served).await;
    let version = format!("#packVersion> \"{}\"", index.pack_digest.to_hex());
    assert_eq!(
        held.iter().filter(|line| line.contains(&version)).count(),
        1
    );
    let digest = |line: &&String| {
        line.starts_with(&format!("<urn:arbora:asset:{NAME}:tool:")) && line.contains("#digest>")
    };
    held.iter().filter(digest).count()
}

// spec: MEDULLA-TYPED-PACKS-R106.16
// spec: MEDULLA-TYPED-PACKS-R106.19
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_connector_of_25_000_tools_is_loaded_whole() {
    let (served, _guard) = served().await;
    bind(&served, NAME, ADMIN).await;
    let first = build_pack(NAME, &entries(TOOLS, 0));
    let begin = Instant::now();
    let receipt = imported(&served, &first, None).await;
    let loaded = begin.elapsed();
    assert_eq!(members(&served).await, vec![1; TOOLS]);
    // The server, the tools, the skill and the prompt, named 256 at a time.
    let subscribed = std::sync::atomic::AtomicBool::new(false);
    while native_sweep(&served.state, &subscribed).await.unwrap() {}
    let standing = consumer_standing(&served, "large:events", NATIVE).await;
    let events = (TOOLS + 3).div_ceil(256) as u64;
    assert_eq!(standing, (events, 0, 0));
    let store = served.state.write().await.ensure_agent_library().unwrap();
    let id = format!("{NAME}/clerk");
    let template = store.current_template(TENANT, &id).unwrap().unwrap();
    assert_eq!(template.base.tools.len(), 1);
    let begin = Instant::now();
    assert_eq!(described(&served, "large:first", &first.0).await, TOOLS);
    let shown = begin.elapsed();

    // A changed tool gives a new revision of this tool; the others stay as they are.
    let second = build_pack(NAME, &entries(TOOLS, 50));
    let begin = Instant::now();
    imported(&served, &second, Some(head_of(&receipt))).await;
    let again = begin.elapsed();
    let revisions = members(&served).await;
    assert_eq!(revisions.iter().filter(|at| **at == 2).count(), 50);
    assert_eq!(revisions.len(), TOOLS);
    assert_eq!(described(&served, "large:second", &second.0).await, TOOLS);
    println!("import {loaded:?}, catalog {shown:?}, 50 changed tools {again:?}");
}

/// The next bound a growing connector meets is the size of its index. The refusal says whose pack
/// it is and by how much, no part of it is there afterwards, and the other connectors stand.
// spec: MEDULLA-TYPED-PACKS-R106.16
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_connector_over_the_bound_of_the_index_is_refused_whole() {
    const OTHER: &str = "small-pack";
    let (served, _guard) = served().await;
    for name in [NAME, OTHER] {
        bind(&served, name, ADMIN).await;
    }
    let other = build_pack(OTHER, &[tool(OTHER, "one", "Does one thing.")]);
    imported(&served, &other, None).await;
    let large = build_pack(NAME, &entries(4 * TOOLS, 0));
    let answer = import(&served, &large, None).await;
    let PackImportResult::Rejected { violations, .. } = ok("Import", answer) else {
        panic!("the pack is refused");
    };
    let [refusal] = violations.as_slice() else {
        panic!("one reason: {violations:?}");
    };
    println!("{} tools: {}", 4 * TOOLS, refusal.detail);
    assert_eq!(refusal.code, PackViolationCode::PackTooLarge);
    let bound = medulla_catalog_types::connector_pack::MAX_PACK_INDEX_BYTES.to_string();
    for part in ["index", NAME, bound.as_str()] {
        assert!(refusal.detail.contains(part), "{part}: {}", refusal.detail);
    }
    let mut numbers = refusal
        .detail
        .split(' ')
        .filter_map(|word| word.parse().ok());
    let size: usize = numbers.next().expect("the refusal names the size");
    assert!(size > medulla_catalog_types::connector_pack::MAX_PACK_INDEX_BYTES);
    assert!(members(&served).await.is_empty());
    let store = served.state.write().await.ensure_agent_library().unwrap();
    let kept = store.current_component(TENANT, &format!("mcp:{OTHER}/tool/one"));
    assert!(kept.unwrap().is_some());
}

/// Without a kept lane each evaluation of the large catalog would lose its race.
// spec: MEDULLA-TYPED-PACKS-R106.19
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_large_catalog_is_written_beside_a_steady_stream_of_other_writes() {
    const MANY: usize = 5_000;
    let (served, _guard) = served().await;
    bind(&served, NAME, ADMIN).await;
    let pack = build_pack(NAME, &entries(MANY, 0));
    imported(&served, &pack, None).await;
    let loaded = async {
        let held = described(&served, "stream:large", &pack.0).await;
        assert_eq!(held, MANY);
    };
    let stream = async {
        for number in 0_u64.. {
            let write = Method::AddTriples {
                turtle: String::new(),
                ntriples: format!("<urn:other:{number}> <urn:p:label> \"{number}\" ."),
                nquads: String::new(),
                trig: String::new(),
                replace_named: false,
            };
            let key = format!("stream:{number}");
            let answer = served.call_on(GRAPH, &key, write).await;
            assert!(answer.error.is_none(), "{answer:?}");
        }
    };
    let bound = std::time::Duration::from_secs(300);
    tokio::time::timeout(bound, async {
        tokio::select! { () = loaded => {}, () = stream => {} }
    })
    .await
    .expect("the catalog is written");
}

/// The largest pack that is taken comes close to the bounds of its index, its archive and its
/// record at once. The record is stored twice, and all of it is one write of the store.
// spec: MEDULLA-TYPED-PACKS-R106.16
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pack_just_below_all_its_bounds_is_one_write_of_the_store() {
    use medulla_catalog_types::connector_pack::{
        MAX_PACK_ARCHIVE_BYTES, MAX_PACK_INDEX_BYTES, MAX_PACK_RECORD_BYTES,
    };
    const MANY: usize = 24_000;
    let (served, _guard) = served().await;
    bind(&served, NAME, ADMIN).await;
    let stem = "n".repeat(170);
    let said = "s".repeat(1_080);
    let all: Vec<Content> = (0..MANY)
        .map(|at| {
            let mut entry = tool(NAME, &format!("{stem}_{at:05}"), &said);
            // The index holds what the pack says of a tool beside its body.
            entry.annotations.required_scopes = BoundedVec::new(vec!["s".repeat(370)]).unwrap();
            entry
        })
        .collect();
    let pack = build_pack(NAME, &all);
    let index = rmp_serde::to_vec_named(&pack.0).unwrap().len();
    println!("index {index}, archive {}", pack.1.len());
    imported(&served, &pack, None).await;
    let store = served.state.write().await.ensure_agent_library().unwrap();
    let record = store.connector_pack_record_bytes(TENANT, NAME);
    println!("record {record}");
    assert!(index > MAX_PACK_INDEX_BYTES / 10 * 9, "{index}");
    assert!(pack.1.len() as u64 > MAX_PACK_ARCHIVE_BYTES / 10 * 9);
    assert!(record > MAX_PACK_RECORD_BYTES / 10 * 9, "{record}");
    assert_eq!(members(&served).await.len(), MANY);
}
