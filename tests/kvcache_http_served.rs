//! MEDULLA-DURABLE-KERNEL-R083.4: the served `/kv/<hash>` block routes over a real
//! socket, behind the bearer guard, shared by two clients. The same listener carries the
//! rendition and attention-promotion proofs of MEDULLA-DURABLE-KERNEL-R083.9.

#![cfg(all(feature = "kvcache-server", feature = "redb"))]

use crate::common;
use crate::test_support;

use medulla_server_api_knob_config::knob_config::{self, KnobConfig};
use medulla_server_blob::kv::{KvStateExt, KvStore};
use medulla_wire_msg::kvcache_http::{
    serve_with_security_from, KVCACHE_BACKEND_ENV, KVCACHE_MODEL_ID_HEADER,
    KVCACHE_MODEL_VERSION_HEADER, KVCACHE_PRECISION_HEADER, KVCACHE_SESSION_HEADER,
    KVCACHE_TOKEN_ENV,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const SECRET: &str = "kvcache-http-served-secret";
const TOKEN: &str = "kvcache-http-served-bearer";

/// One response: the status line's code, and the body bytes.
struct Reply {
    status: u16,
    body: Vec<u8>,
}

/// The tier budgets every test here runs under: two 1500-byte blocks fit HOT, two more
/// fit WARM, and the rest spill to the COLD namespace.
const TIER_BYTES: u64 = 4096;

/// The host-memory budget of one attention session in these tests, in bytes.
const SESSION_BYTES: u64 = 16_384;

/// Start the served KV-cache listener over a fresh server state with the durable,
/// tiered backend on a real `kv.redb`; returns its address.
async fn serve() -> String {
    knob_config::install(KnobConfig {
        kvcache_hot_bytes: TIER_BYTES,
        kvcache_warm_bytes: TIER_BYTES,
        kvcache_session_max_bytes: SESSION_BYTES,
        ..KnobConfig::default()
    });
    let state = test_support::durable_state(SECRET, common::current_isolation());
    let dir = std::env::temp_dir().join(format!(
        "medulla-kvcache-served-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    let kv = KvStore::open(Some(dir.to_str().expect("utf-8 temp path"))).expect("open kv store");
    state
        .write()
        .await
        .set_kv_store(Some(std::sync::Arc::new(kv)));
    let addr = test_support::ephemeral_listener_addr().await;
    let listen = addr.clone();
    tokio::spawn(async move {
        let _ = serve_with_security_from(&listen, state, &|name| match name {
            KVCACHE_TOKEN_ENV => Some(TOKEN.to_string()),
            KVCACHE_BACKEND_ENV => Some("durable".to_string()),
            _ => None,
        })
        .await;
    });
    test_support::wait_for_listener_ready(&addr).await;
    addr
}

/// One authenticated request from one client over its own connection.
async fn call(
    addr: &str,
    method: &str,
    hash: &str,
    headers: &[(&str, &str)],
    body: &[u8],
) -> Reply {
    let mut stream = tokio::net::TcpStream::connect(addr).await.expect("connect");
    let mut head = format!(
        "{method} /kv/{hash} HTTP/1.1\r\nhost: x\r\nauthorization: Bearer {TOKEN}\r\n\
         content-length: {}\r\nconnection: close\r\n",
        body.len()
    );
    for (name, value) in headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes()).await.expect("write head");
    stream.write_all(body).await.expect("write body");
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).await.expect("read");
    let split = raw
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .expect("response head");
    let status = String::from_utf8_lossy(&raw[..split])
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse().ok())
        .expect("status code");
    Reply {
        status,
        body: raw[split + 4..].to_vec(),
    }
}

// spec: MEDULLA-DURABLE-KERNEL-R083.4
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn two_consumers_share_one_block_and_a_version_mismatch_refuses() {
    let addr = serve().await;
    let page = b"\x00kv-page\xffshared-by-two-clients".to_vec();
    let model_v1 = [
        (KVCACHE_MODEL_ID_HEADER, "model-a"),
        (KVCACHE_MODEL_VERSION_HEADER, "rev-1"),
    ];
    let model_v2 = [
        (KVCACHE_MODEL_ID_HEADER, "model-a"),
        (KVCACHE_MODEL_VERSION_HEADER, "rev-2"),
    ];

    // Client A puts the block; client B (its own connection) gets the same bytes.
    assert_eq!(
        call(&addr, "PUT", "prefix-1", &model_v1, &page)
            .await
            .status,
        201
    );
    let read = call(&addr, "GET", "prefix-1", &model_v1, b"").await;
    assert_eq!(read.status, 200);
    assert_eq!(read.body, page);

    // A get under another model revision refuses and serves no bytes.
    let refused = call(&addr, "GET", "prefix-1", &model_v2, b"").await;
    assert_eq!(refused.status, 409);
    let body = String::from_utf8_lossy(&refused.body);
    assert!(body.contains("KV_MODEL_VERSION_MISMATCH"), "{body}");
    assert!(!refused.body.windows(page.len()).any(|w| w == page));

    // A put under another revision refuses and leaves the stored block untouched.
    let replaced = call(&addr, "PUT", "prefix-1", &model_v2, b"other bytes").await;
    assert_eq!(replaced.status, 409);
    assert_eq!(
        call(&addr, "GET", "prefix-1", &model_v1, b"").await.body,
        page
    );

    // A half-stated model identity is a bad request, not a silent pass.
    let half = call(
        &addr,
        "GET",
        "prefix-1",
        &[(KVCACHE_MODEL_ID_HEADER, "model-a")],
        b"",
    )
    .await;
    assert_eq!(half.status, 400);
}

/// A page whose consecutive bytes differ, so the warm codec cannot shrink it.
fn page(seed: u8) -> Vec<u8> {
    (0..1500usize)
        .map(|i| (usize::from(seed) * 31 + i * 7) as u8)
        .collect()
}

/// The `/kv/stats` tier counters of the durable backend.
async fn tiers(addr: &str) -> serde_json::Value {
    let reply = call(addr, "GET", "stats", &[], b"").await;
    assert_eq!(reply.status, 200);
    let stats: serde_json::Value = serde_json::from_slice(&reply.body).expect("stats json");
    assert_eq!(stats["backend"], "durable");
    stats["tiers"].clone()
}

// spec: MEDULLA-DURABLE-KERNEL-R083.5
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn over_budget_put_demotes_and_get_promotes() {
    let addr = serve().await;
    for seed in 0..6u8 {
        let put = call(&addr, "PUT", &format!("tier-{seed}"), &[], &page(seed)).await;
        assert_eq!(put.status, 201);
    }
    let after_puts = tiers(&addr).await;
    assert!(after_puts["demotions_to_warm"].as_u64().unwrap() > 0);
    assert!(after_puts["demotions_to_cold"].as_u64().unwrap() > 0);
    assert!(after_puts["cold_entries"].as_u64().unwrap() > 0);
    assert!(after_puts["hot_bytes"].as_u64().unwrap() <= TIER_BYTES);

    // Every block reads back byte-identical from whichever rung it sits on.
    for seed in 0..6u8 {
        let read = call(&addr, "GET", &format!("tier-{seed}"), &[], b"").await;
        assert_eq!(read.status, 200);
        assert_eq!(read.body, page(seed), "block {seed} survived the ladder");
    }
    let after_gets = tiers(&addr).await;
    assert!(
        after_gets["promotions"].as_u64().unwrap() > after_puts["promotions"].as_u64().unwrap(),
        "a hit pages a demoted block back up"
    );
}

// spec: MEDULLA-DURABLE-KERNEL-R083.6
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn version_bump_refreshes_importance_and_central_block_outlives_peripheral() {
    let addr = serve().await;
    // The graph write hook bumps the version and sends the topology: four leaves cite a hub.
    let topology =
        br#"{"edges":[["leaf-0","hub"],["leaf-1","hub"],["leaf-2","hub"],["leaf-3","hub"]]}"#;
    assert_eq!(
        call(&addr, "PUT", "version/1", &[], topology).await.status,
        200
    );
    assert_eq!(call(&addr, "PUT", "hub", &[], &page(99)).await.status, 201);
    for seed in 0..4u8 {
        let put = call(&addr, "PUT", &format!("leaf-{seed}"), &[], &page(seed)).await;
        assert_eq!(put.status, 201);
    }

    // The hub is still HOT: reading it pages nothing up.
    let before_hub = tiers(&addr).await["promotions"].as_u64().unwrap();
    assert_eq!(call(&addr, "GET", "hub", &[], b"").await.body, page(99));
    let after_hub = tiers(&addr).await["promotions"].as_u64().unwrap();
    assert_eq!(after_hub, before_hub, "the central block never left HOT");

    // A peripheral block went down the ladder: reading it pages it back up.
    let mut paged_up = 0;
    for seed in 0..4u8 {
        let before = tiers(&addr).await["promotions"].as_u64().unwrap();
        let read = call(&addr, "GET", &format!("leaf-{seed}"), &[], b"").await;
        assert_eq!(read.body, page(seed));
        paged_up += tiers(&addr).await["promotions"].as_u64().unwrap() - before;
    }
    assert!(
        paged_up > 0,
        "peripheral blocks were demoted and paged back up"
    );

    // A malformed topology refuses instead of silently keeping the old scores.
    assert_eq!(
        call(&addr, "PUT", "version/2", &[], b"not json")
            .await
            .status,
        400
    );
}

const MODEL: [(&str, &str); 2] = [
    (KVCACHE_MODEL_ID_HEADER, "model-a"),
    (KVCACHE_MODEL_VERSION_HEADER, "rev-1"),
];

/// A `q8` stand-in of `len` bytes for block `index`; the engine stores renditions opaque.
fn rendition(index: usize, len: usize, salt: u8) -> Vec<u8> {
    (0..len)
        .map(|i| (index * 37 + i * 11) as u8 ^ salt)
        .collect()
}

fn block_hash(index: usize) -> String {
    format!("blk-{index:02}")
}

/// The attention report of `masses` (block index, mass) over `blocks` blocks.
fn report_body(
    step: u64,
    capacity: u32,
    blocks: usize,
    masses: &[(usize, f64)],
    resident: &[usize],
) -> Vec<u8> {
    serde_json::json!({
        "model_id": "model-a",
        "model_version": "rev-1",
        "step": step,
        "capacity_blocks": capacity,
        "resident": resident.iter().map(|&i| block_hash(i)).collect::<Vec<_>>(),
        "blocks": (0..blocks)
            .map(|i| {
                let mass = masses.iter().find(|(m, _)| *m == i).map_or(0.0, |(_, v)| *v);
                serde_json::json!({ "hash": block_hash(i), "mass": mass })
            })
            .collect::<Vec<_>>(),
    })
    .to_string()
    .into_bytes()
}

fn error_code(reply: &Reply) -> String {
    serde_json::from_slice::<serde_json::Value>(&reply.body).expect("error json")["error"]
        .as_str()
        .expect("error code")
        .to_string()
}

async fn promotions(addr: &str) -> u64 {
    tiers(addr).await["promotions"].as_u64().unwrap()
}

// spec: MEDULLA-DURABLE-KERNEL-R083.9
// spec: MEDULLA-DURABLE-KERNEL-R083.9.8
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn attention_report_promotes_q8_renditions_and_serves_each_precision() {
    let addr = serve().await;
    let session = [(KVCACHE_SESSION_HEADER, "run-1")];
    let q8_headers = [
        MODEL[0],
        MODEL[1],
        (KVCACHE_PRECISION_HEADER, "q8"),
        session[0],
    ];
    let low_headers = [
        MODEL[0],
        MODEL[1],
        (KVCACHE_PRECISION_HEADER, "k2v1-g128"),
        session[0],
    ];

    // One session puts 64 blocks as q8, then as the low-bit rendition.
    for index in 0..64 {
        let put = call(
            &addr,
            "PUT",
            &block_hash(index),
            &q8_headers,
            &rendition(index, 200, 0),
        )
        .await;
        assert_eq!(put.status, 201, "q8 of block {index}");
    }
    for index in 0..64 {
        let put = call(
            &addr,
            "PUT",
            &block_hash(index),
            &low_headers,
            &rendition(index, 20, 0xA5),
        )
        .await;
        assert_eq!(put.status, 201, "k2v1-g128 of block {index}");
    }
    assert!(
        tiers(&addr).await["demotions_to_cold"].as_u64().unwrap() > 0,
        "the renditions overflow the host rungs, so most q8 copies are demoted"
    );

    // The report peaks on blocks 10 and 40. Capacity 9 holds the sink block, the two
    // recent blocks, both peaks and one neighbour each side of each peak.
    let body = report_body(1, 9, 64, &[(10, 5.0), (40, 4.0)], &[]);
    let reply = call(&addr, "POST", "attention/run-1", &[], &body).await;
    assert_eq!(
        reply.status,
        200,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    let plan: serde_json::Value = serde_json::from_slice(&reply.body).expect("plan json");
    let expected: Vec<String> = [0, 9, 10, 11, 39, 40, 41, 62, 63]
        .into_iter()
        .map(block_hash)
        .collect();
    assert_eq!(plan["step"], 1);
    assert_eq!(plan["promote"], serde_json::json!(expected));
    assert_eq!(plan["demote"], serde_json::json!([]));

    // Each promoted q8 rendition is HOT already (a read pages nothing up) and
    // byte-identical; a q8 rendition that was not promoted sat lower and pages up.
    let before = promotions(&addr).await;
    for hash in &expected {
        let index: usize = hash[4..].parse().unwrap();
        let read = call(&addr, "GET", hash, &q8_headers[..3], b"").await;
        assert_eq!(read.status, 200);
        assert_eq!(read.body, rendition(index, 200, 0), "{hash}");
    }
    assert_eq!(
        promotions(&addr).await,
        before,
        "the promoted renditions are HOT"
    );
    let cold = call(&addr, "GET", &block_hash(5), &q8_headers[..3], b"").await;
    assert_eq!(cold.body, rendition(5, 200, 0));
    assert!(
        promotions(&addr).await > before,
        "an unpromoted rendition pages up"
    );

    // Every precision is served by header; raw was never put, so it is a plain miss.
    let low = call(&addr, "GET", &block_hash(10), &low_headers[..3], b"").await;
    assert_eq!(low.body, rendition(10, 20, 0xA5));
    let raw = call(&addr, "GET", &block_hash(10), &MODEL, b"").await;
    assert_eq!(
        (raw.status, error_code(&raw)),
        (404, "NoSuchBlock".to_string())
    );

    // The same step replays the plan; the stats hold the totals and no session token.
    let again = call(&addr, "POST", "attention/run-1", &[], &body).await;
    assert_eq!(again.body, reply.body);
    let stats: serde_json::Value =
        serde_json::from_slice(&call(&addr, "GET", "stats", &[], b"").await.body).unwrap();
    assert!(
        stats["renditions"]["stored"]["q8"]["count"]
            .as_u64()
            .unwrap()
            >= 64
    );
    assert!(
        stats["renditions"]["stored"]["k2v1-g128"]["count"]
            .as_u64()
            .unwrap()
            >= 64
    );
    assert!(stats["promote"]["reports"].as_u64().unwrap() >= 2);
    assert!(stats["promote"]["sessions"].as_u64().unwrap() >= 1);
    assert!(
        !stats.to_string().contains("run-1"),
        "no session token in the stats"
    );

    // Ending the session answers 204.
    let end = call(&addr, "DELETE", "attention/run-1", &[], b"").await;
    assert_eq!(end.status, 204);
}

// spec: MEDULLA-DURABLE-KERNEL-R083.9.2
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn low_bit_put_without_q8_refuses_and_q8_get_after_demotion_is_byte_identical() {
    let addr = serve().await;
    let q8 = [(KVCACHE_PRECISION_HEADER, "q8")];
    let low = [(KVCACHE_PRECISION_HEADER, "k2v1-g128")];

    // A low-bit put before the q8 rendition refuses and stores nothing.
    let early = call(&addr, "PUT", "rend-0", &low, &page(0)).await;
    assert_eq!(
        (early.status, error_code(&early)),
        (409, "KV_PRECISION_BASE_MISSING".to_string())
    );
    let gone = call(&addr, "GET", "rend-0", &low, b"").await;
    assert_eq!(
        (gone.status, error_code(&gone)),
        (404, "KV_PRECISION_UNAVAILABLE".to_string())
    );

    // Six q8 renditions overflow HOT and WARM; the first one comes back byte-identical
    // from the durable rung, and the low-bit copy stores once the q8 one exists.
    for seed in 0..6u8 {
        let put = call(&addr, "PUT", &format!("rend-{seed}"), &q8, &page(seed)).await;
        assert_eq!(put.status, 201);
    }
    let before = promotions(&addr).await;
    let read = call(&addr, "GET", "rend-0", &q8, b"").await;
    assert_eq!(read.body, page(0));
    assert!(
        promotions(&addr).await > before,
        "the demoted q8 rendition paged up"
    );
    assert_eq!(
        call(&addr, "PUT", "rend-0", &low, &page(7)).await.status,
        201
    );
    assert_eq!(call(&addr, "GET", "rend-0", &low, b"").await.body, page(7));
}

// spec: MEDULLA-DURABLE-KERNEL-R083.9.6
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rendition_and_promotion_refusals_map_to_their_statuses() {
    let addr = serve().await;
    let status_and_code = |reply: Reply| (reply.status, error_code(&reply));

    let unsupported = call(
        &addr,
        "GET",
        "any",
        &[(KVCACHE_PRECISION_HEADER, "q4")],
        b"",
    )
    .await;
    assert_eq!(
        status_and_code(unsupported),
        (400, "KV_PRECISION_UNSUPPORTED".into())
    );
    let unavailable = call(
        &addr,
        "GET",
        "any",
        &[(KVCACHE_PRECISION_HEADER, "q8")],
        b"",
    )
    .await;
    assert_eq!(
        status_and_code(unavailable),
        (404, "KV_PRECISION_UNAVAILABLE".into())
    );
    let base = call(
        &addr,
        "PUT",
        "any",
        &[(KVCACHE_PRECISION_HEADER, "k2v1-g128")],
        b"x",
    )
    .await;
    assert_eq!(
        status_and_code(base),
        (409, "KV_PRECISION_BASE_MISSING".into())
    );

    // Reports: an unparseable body and a bound break are 400s.
    let invalid = call(&addr, "POST", "attention/refuse-1", &[], b"{").await;
    assert_eq!(
        status_and_code(invalid),
        (400, "KV_ATTENTION_REPORT_INVALID".into())
    );
    let negative = report_body(1, 1, 2, &[(0, -1.0)], &[]);
    let invalid = call(&addr, "POST", "attention/refuse-1", &[], &negative).await;
    assert_eq!(
        status_and_code(invalid),
        (400, "KV_ATTENTION_REPORT_INVALID".into())
    );
    let bad_token = call(
        &addr,
        "POST",
        "attention/not%20ok",
        &[],
        &report_body(1, 1, 2, &[], &[]),
    )
    .await;
    assert_eq!(
        status_and_code(bad_token),
        (400, "KV_ATTENTION_REPORT_INVALID".into())
    );

    // A step below the last one is 409, as is another model revision of the session.
    let first = report_body(5, 1, 2, &[(1, 1.0)], &[]);
    assert_eq!(
        call(&addr, "POST", "attention/refuse-1", &[], &first)
            .await
            .status,
        200
    );
    let stale = report_body(4, 1, 2, &[(1, 1.0)], &[]);
    let stale = call(&addr, "POST", "attention/refuse-1", &[], &stale).await;
    assert_eq!(
        status_and_code(stale),
        (409, "KV_ATTENTION_STEP_STALE".into())
    );
    let mut other: serde_json::Value = serde_json::from_slice(&first).unwrap();
    other["step"] = 6.into();
    other["model_version"] = "rev-2".into();
    let mismatch = call(
        &addr,
        "POST",
        "attention/refuse-1",
        &[],
        other.to_string().as_bytes(),
    )
    .await;
    assert_eq!(
        status_and_code(mismatch),
        (409, "KV_MODEL_VERSION_MISMATCH".into())
    );

    // A method the promotion path does not define is a 405.
    assert_eq!(
        call(&addr, "GET", "attention/refuse-1", &[], b"")
            .await
            .status,
        405
    );

    // The session budget refuses the put that would pass it, with 507.
    let headers = [
        (KVCACHE_PRECISION_HEADER, "q8"),
        (KVCACHE_SESSION_HEADER, "budget-1"),
    ];
    let chunk = vec![3u8; 1_500];
    for index in 0..10 {
        let put = call(&addr, "PUT", &format!("budget-{index}"), &headers, &chunk).await;
        assert_eq!(
            put.status, 201,
            "put {index} fits the {SESSION_BYTES} byte budget"
        );
    }
    let over = call(&addr, "PUT", "budget-10", &headers, &chunk).await;
    assert_eq!(
        status_and_code(over),
        (507, "KV_SESSION_BUDGET_EXCEEDED".into())
    );
    let none = call(
        &addr,
        "GET",
        "budget-10",
        &[(KVCACHE_PRECISION_HEADER, "q8")],
        b"",
    )
    .await;
    assert_eq!(none.status, 404, "the refused put stored nothing");
    // Ending the session clears the tally.
    assert_eq!(
        call(&addr, "DELETE", "attention/budget-1", &[], b"")
            .await
            .status,
        204
    );
    assert_eq!(
        call(&addr, "PUT", "budget-10", &headers, &chunk)
            .await
            .status,
        201
    );
}
