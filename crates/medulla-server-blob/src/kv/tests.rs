//! Unit tests for the KV store's owner-write paths.

use super::*;

fn tmp_dir(tag: &str) -> std::path::PathBuf {
    medulla_kernel::kernel::persistence::temp_dir("medulla-kv", tag)
}

/// put → get → scan → delete → cas round-trip over the durable store.
#[test]
fn kv_roundtrip_put_get_scan_delete_cas() {
    let dir = tmp_dir("rt");
    let store = KvStore::open(Some(dir.to_str().unwrap())).unwrap();
    assert!(store.is_durable());

    // put → get
    store.put("ns", "a", b"alpha".to_vec()).unwrap();
    store.put("ns", "ab", b"alphabet".to_vec()).unwrap();
    store.put("ns", "b", b"bravo".to_vec()).unwrap();
    store.put("other", "a", b"x".to_vec()).unwrap();
    assert_eq!(
        store.get("ns", "a").unwrap().as_deref(),
        Some(&b"alpha"[..])
    );
    assert_eq!(store.get("ns", "missing").unwrap(), None);

    // scan(prefix) is namespace-bounded + prefix-bounded + ordered.
    let hits = store.scan("ns", "a", 0).unwrap();
    assert_eq!(
        hits,
        vec![
            ("a".to_string(), b"alpha".to_vec()),
            ("ab".to_string(), b"alphabet".to_vec()),
        ],
        "prefix 'a' in 'ns' matches a, ab — not b, not the other namespace"
    );
    // Empty prefix → whole namespace; limit caps.
    assert_eq!(store.scan("ns", "", 2).unwrap().len(), 2);
    assert_eq!(store.scan("ns", "", 0).unwrap().len(), 3);

    // delete
    assert!(store.delete("ns", "a").unwrap());
    assert!(!store.delete("ns", "a").unwrap());
    assert_eq!(store.get("ns", "a").unwrap(), None);

    // cas: wrong expected fails, right expected swaps; absent-expected create.
    assert!(!store
        .cas("ns", "b", Some(b"WRONG"), Some(b"new".to_vec()))
        .unwrap());
    assert_eq!(
        store.get("ns", "b").unwrap().as_deref(),
        Some(&b"bravo"[..])
    );
    assert!(store
        .cas("ns", "b", Some(b"bravo"), Some(b"BRAVO".to_vec()))
        .unwrap());
    assert_eq!(
        store.get("ns", "b").unwrap().as_deref(),
        Some(&b"BRAVO"[..])
    );
    // create-if-absent: expected None on a non-existent key.
    assert!(store.cas("ns", "fresh", None, Some(b"v".to_vec())).unwrap());
    assert_eq!(
        store.get("ns", "fresh").unwrap().as_deref(),
        Some(&b"v"[..])
    );
    // cas-delete: expected current, new None.
    assert!(store.cas("ns", "fresh", Some(b"v"), None).unwrap());
    assert_eq!(store.get("ns", "fresh").unwrap(), None);

    let _ = std::fs::remove_dir_all(&dir);
}

/// A durable put survives a store close + reopen (persistence across reopen).
#[test]
fn kv_persists_across_reopen() {
    let dir = tmp_dir("reopen");
    {
        let store = KvStore::open(Some(dir.to_str().unwrap())).unwrap();
        store.put("cfg", "version", b"42".to_vec()).unwrap();
    }
    // Reopen the SAME file — the value is still there.
    let store = KvStore::open(Some(dir.to_str().unwrap())).unwrap();
    assert_eq!(
        store.get("cfg", "version").unwrap().as_deref(),
        Some(&b"42"[..]),
        "durable KV value must survive reopen"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn kv_rejects_adopting_a_private_adapter_file() {
    let dir = tmp_dir("physical-identity");
    {
        let store = KvStore::open(Some(dir.to_str().unwrap())).unwrap();
        store.put("ns", "key", b"value".to_vec()).unwrap();
    }

    // A file stamped for the main KV authority cannot be reopened as either
    // private adapter authority.  This is the storage manifest's adoption
    // refusal, before any logical scope or row is touched.
    for private_name in ["epistemic-graph:redis-kv", "epistemic-graph:s3-index"] {
        let err = match KvStore::open_named(Some(dir.to_str().unwrap()), private_name) {
            Ok(_) => panic!("a file must not be adopted under another physical identity"),
            Err(err) => err,
        };
        assert!(
            err.contains("manifest") || err.contains("identity"),
            "wrong-store refusal should name the physical authority boundary: {err}"
        );
    }

    // The correct physical identity remains reopenable after each failed
    // adoption attempt, and the durable row was not modified by those probes.
    let store = KvStore::open(Some(dir.to_str().unwrap())).unwrap();
    assert_eq!(
        store.get("ns", "key").unwrap().as_deref(),
        Some(&b"value"[..])
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// The in-memory backend (no persist dir) honors the same contract (ephemeral).
#[test]
fn kv_in_memory_roundtrip() {
    let store = KvStore::open(None).unwrap();
    assert!(!store.is_durable());
    store.put("ns", "k", b"v".to_vec()).unwrap();
    assert_eq!(store.get("ns", "k").unwrap().as_deref(), Some(&b"v"[..]));
    assert!(store
        .cas("ns", "k", Some(b"v"), Some(b"v2".to_vec()))
        .unwrap());
    assert_eq!(store.scan("ns", "", 0).unwrap().len(), 1);
    assert!(store.delete("ns", "k").unwrap());
}

/// REVIEW-root-c2-6bee2377 P0-1, the served-write half.
///
/// Both writers observe the same scope version, so under the retired
/// `{event}:v{version}` batch id they built BYTE-IDENTICAL maintenance batches;
/// `commit::begin` checks idempotency before the version expectation, so the
/// loser replayed the winner's record and `put` returned `Ok(())` for a write
/// that never happened — a success ack on the S3 and Redis wire surfaces.
/// Every key must be present with its own value.
#[test]
fn concurrent_puts_all_land() {
    let dir = tmp_dir("concurrent-put");
    let store = Arc::new(KvStore::open(Some(dir.to_str().unwrap())).unwrap());
    let writers = 8;
    std::thread::scope(|scope| {
        for index in 0..writers {
            let store = Arc::clone(&store);
            scope.spawn(move || {
                store
                    .put("ns", &format!("k{index}"), format!("v{index}").into_bytes())
                    .expect("a concurrent put must not fail");
            });
        }
    });
    for index in 0..writers {
        assert_eq!(
            store.get("ns", &format!("k{index}")).unwrap(),
            Some(format!("v{index}").into_bytes()),
            "put of k{index} was swallowed"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// The same race on `cas`, where the swallowed write is worse: the loser
/// returned the WINNER's `swapped` bool, so a compare-and-swap reported success
/// without swapping. Exactly one contender may win a race for one key, and the
/// stored value must be that winner's.
#[test]
fn concurrent_cas_has_exactly_one_winner() {
    let dir = tmp_dir("concurrent-cas");
    let store = Arc::new(KvStore::open(Some(dir.to_str().unwrap())).unwrap());
    store.put("ns", "k", b"base".to_vec()).unwrap();
    let contenders = 8;
    let winners: Vec<usize> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..contenders)
            .map(|index| {
                let store = Arc::clone(&store);
                scope.spawn(move || {
                    store
                        .cas(
                            "ns",
                            "k",
                            Some(b"base"),
                            Some(format!("w{index}").into_bytes()),
                        )
                        .expect("a concurrent cas must not fail")
                })
            })
            .collect();
        handles
            .into_iter()
            .enumerate()
            .filter_map(|(index, handle)| handle.join().unwrap().then_some(index))
            .collect()
    });
    assert_eq!(
        winners.len(),
        1,
        "compare-and-swap on one key must have exactly one winner, got {winners:?}"
    );
    assert_eq!(
        store.get("ns", "k").unwrap(),
        Some(format!("w{}", winners[0]).into_bytes()),
        "the stored value must be the winner's"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

struct Lost(std::sync::atomic::AtomicBool);

impl medulla_semantic_index::commit_rights::CommitRights for Lost {
    fn still_stand(&self) -> Result<(), String> {
        match self.0.load(std::sync::atomic::Ordering::Acquire) {
            true => Err("WRITE_CONFLICT: lost".to_string()),
            false => Ok(()),
        }
    }
}

/// A write that waits behind another writer of the file is asked for its rights when it is its
/// turn, not before the wait.
// spec: MEDULLA-IDENTITY-R760.29
#[test]
fn a_key_written_after_a_wait_needs_the_rights_its_caller_holds_then() {
    use medulla_kernel::test_rendezvous::recv_within;
    use medulla_server_request_identity::authority_context::VerifiedRequestContext;

    let dir = tmp_dir("kept-rights");
    let store = KvStore::open(Some(dir.to_str().unwrap())).unwrap();
    let Backend::Redb(durable) = &store.backend else {
        panic!("the store is durable");
    };
    let batch = |namespace: &str| {
        let context = VerifiedRequestContext::verified_for_test_in_tenant("alice", "acme");
        let authority = CarrierAuthority::from_verified(&context).unwrap();
        let method = Method::KvPut {
            namespace: namespace.to_string(),
            key: "k".to_string(),
            value: b"v".to_vec(),
            shared: false,
        };
        compile_kv_batch(&store, 1, &authority, ("owner", namespace), &method).unwrap()
    };
    let (first, second) = (batch("first"), batch("second"));
    let put_second = || {
        durable.admit_batch(&second.0, second.1, |write| {
            write_kv_row(write, "second", "k", Some(b"v"))
        })
    };
    let rights = Arc::new(Lost(std::sync::atomic::AtomicBool::new(false)));
    let (inside, entered) = std::sync::mpsc::sync_channel(1);
    let (release, released) = std::sync::mpsc::sync_channel::<()>(1);
    let first = &first;
    let refused = std::thread::scope(|scope| {
        scope.spawn(move || {
            medulla_semantic_index::unreadable::as_engine("first writer", || {
                durable.admit_batch(&first.0, first.1, |write| {
                    inside.send(()).unwrap();
                    recv_within(&released, "the test releasing the first writer");
                    write_kv_row(write, "first", "k", Some(b"v"))
                })
            })
            .unwrap();
        });
        recv_within(&entered, "the first writer holding the file");
        let waiting = scope.spawn(|| {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .build()
                .unwrap();
            let write =
                medulla_server_api::request_scope::watched_on(Some(rights.clone()), async {
                    put_second()
                });
            runtime.block_on(write).0
        });
        std::thread::sleep(std::time::Duration::from_millis(50));
        rights.0.store(true, std::sync::atomic::Ordering::Release);
        release.send(()).unwrap();
        waiting.join().unwrap()
    });
    assert_eq!(refused, Err("WRITE_CONFLICT: lost".to_string()));
    assert_eq!(store.get("second", "k").unwrap(), None);
    assert_eq!(store.get("first", "k").unwrap(), Some(b"v".to_vec()));
    // The refusal is no answer the store keeps: the same write stands once it is allowed.
    put_second().unwrap();
    assert_eq!(store.get("second", "k").unwrap(), Some(b"v".to_vec()));
    let _ = std::fs::remove_dir_all(&dir);
}
