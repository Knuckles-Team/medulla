//! The read and claim audit sink (MEDULLA-IDENTITY-R610.5).
//!
//! Each store file has a bounded queue and one task that appends the queued audit lines to their
//! audit chains, in their order. A chain lies in one store file. A line that the file does not
//! take is tried again until the file takes it. Until then, and while its queue is full, the
//! sink takes no line for that file, so the caller refuses the request; the other files go on.
//! A stop of the engine waits for the queued lines; the end of the process without a stop loses
//! them.

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use medulla_types_contract::contract::ServerErrorCode;
use medulla_types_contract::readiness_report::{note_audit_refused, note_audit_written};
use tokio::runtime::Handle;
use tokio::sync::{mpsc, watch};

/// One audit line: each call appends it to its audit chain, until one succeeds. An error says
/// that the store file did not take it, never that the line itself is refused.
pub(crate) type ReadAuditWrite =
    Box<dyn Fn() -> Pin<Box<dyn Future<Output = Result<(), String>> + Send>> + Send + Sync>;

/// How long the drain waits before it tries a refused line again: at first, and at most. The
/// wait doubles with each refusal.
const FIRST_PAUSE: Duration = Duration::from_millis(250);
const LONGEST_PAUSE: Duration = Duration::from_secs(30);

/// Append one line to store file `store`. It returns when the file has it; `refusing` is set
/// from the first refusal until then.
async fn append(store: usize, refusing: &AtomicBool, line: ReadAuditWrite) {
    let mut pause = FIRST_PAUSE;
    while let Err(error) = line().await {
        tracing::error!(%error, store, "audit append failed; audited requests of this store file are refused until one succeeds");
        refusing.store(true, Ordering::SeqCst);
        note_audit_refused(
            store,
            &error,
            medulla_kernel::kernel::dispatch_support::authoritative_now_ms(),
        );
        tokio::time::sleep(pause).await;
        pause = (pause * 2).min(LONGEST_PAUSE);
    }
    if refusing.swap(false, Ordering::SeqCst) {
        note_audit_written(store);
    }
}

/// The queue of one store file.
struct Lane {
    queue: mpsc::Sender<ReadAuditWrite>,
    /// The file did not take its last line.
    refusing: Arc<AtomicBool>,
}

/// The bounded read-audit queues, one for each store file, and their drain tasks. Only this crate
/// reaches it: `OpenAudit` and `queue_audit` are the ways to queue an audit line.
pub(crate) struct ReadAuditSink {
    /// The queue slots of one store file.
    depth: usize,
    /// Where the drains run; `None` when their thread did not start.
    drains: Option<Handle>,
    lanes: Mutex<HashMap<usize, Lane>>,
    /// How many lines the sink took, and how many of them are written.
    taken: AtomicU64,
    written: watch::Sender<u64>,
}

static SINK: OnceLock<ReadAuditSink> = OnceLock::new();

/// Wait until every line taken before this call is written. `false` when `limit` passes without
/// one more line written (MEDULLA-DURABLE-KERNEL-R006.10).
pub async fn settle(limit: Duration) -> bool {
    match SINK.get() {
        Some(sink) => sink.settle(limit).await,
        None => true,
    }
}

/// A runtime of its own on one thread, which ends with the process.
fn drain_runtime() -> std::io::Result<Handle> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let handle = runtime.handle().clone();
    std::thread::Builder::new()
        .name("medulla-read-audit".to_owned())
        .spawn(move || runtime.block_on(std::future::pending::<()>()))?;
    Ok(handle)
}

impl ReadAuditSink {
    /// A sink with `depth` queue slots for each store file, whose drains run on `drains`.
    fn new(depth: usize, drains: Option<Handle>) -> Self {
        Self {
            depth: depth.max(1),
            drains,
            lanes: Mutex::new(HashMap::new()),
            taken: AtomicU64::new(0),
            written: watch::Sender::new(0),
        }
    }

    /// The process sink, sized by `identity.read_audit_queue_depth`.
    ///
    /// Its drains run on a dedicated thread with its own runtime, so the sink
    /// outlives whichever runtime first touched it: a drain task spawned on a
    /// caller's runtime dies with that runtime, after which every later read
    /// would be refused `AUDIT_UNAVAILABLE` against a closed queue.
    pub(crate) fn global() -> &'static Self {
        SINK.get_or_init(|| {
            let depth = medulla_server_api_knob_config::knob_config::knobs()
                .identity_read_audit_queue_depth;
            let drains = drain_runtime();
            if let Err(error) = &drains {
                tracing::error!(%error, "the read audit drains failed to start");
            }
            Self::new(usize::try_from(depth).unwrap_or(4_096), drains.ok())
        })
    }

    /// The queue of store file `store`, opened at its first line.
    fn open_lane(&'static self, store: usize, drains: &Handle) -> Lane {
        let (queue, mut inbox) = mpsc::channel::<ReadAuditWrite>(self.depth);
        let refusing = Arc::new(AtomicBool::new(false));
        let refused = Arc::clone(&refusing);
        drains.spawn(async move {
            while let Some(line) = inbox.recv().await {
                append(store, &refused, line).await;
                self.written.send_modify(|written| *written += 1);
            }
        });
        Lane { queue, refusing }
    }

    /// Queue one audit line for store file `store`. While the queue of that file is full, or the
    /// file did not take the line before, the answer is `AUDIT_UNAVAILABLE`.
    pub(crate) fn enqueue(
        &'static self,
        store: usize,
        line: ReadAuditWrite,
    ) -> Result<(), ServerErrorCode> {
        let unavailable = ServerErrorCode::AuditUnavailable;
        let drains = self.drains.as_ref().ok_or(unavailable)?;
        let mut lanes = self.lanes.lock().map_err(|_| unavailable)?;
        let lane = lanes
            .entry(store)
            .or_insert_with(|| self.open_lane(store, drains));
        if lane.refusing.load(Ordering::SeqCst) {
            return Err(unavailable);
        }
        // Counted before it is sent, so that a stop never misses it.
        let slot = lane.queue.try_reserve().map_err(|_| unavailable)?;
        self.taken.fetch_add(1, Ordering::SeqCst);
        slot.send(line);
        Ok(())
    }

    async fn settle(&self, limit: Duration) -> bool {
        let taken = self.taken.load(Ordering::SeqCst);
        let mut written = self.written.subscribe();
        while *written.borrow_and_update() < taken {
            if !matches!(
                tokio::time::timeout(limit, written.changed()).await,
                Ok(Ok(()))
            ) {
                return *written.borrow() >= taken;
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sink(depth: usize) -> &'static ReadAuditSink {
        Box::leak(Box::new(ReadAuditSink::new(depth, Some(Handle::current()))))
    }

    /// Verifies MEDULLA-IDENTITY-R610.5: Evidence: read and claim audit sink
    // spec: MEDULLA-IDENTITY-R610.5
    #[tokio::test]
    async fn full_queue_refuses_with_audit_unavailable() {
        let line = || -> ReadAuditWrite { Box::new(|| Box::pin(async { Ok(()) })) };
        let sink = sink(1);
        // The drain does not run before this test waits for something.
        sink.enqueue(0, line()).unwrap();
        let refused = sink.enqueue(0, line()).unwrap_err();
        assert_eq!(refused.as_str(), "AUDIT_UNAVAILABLE");
        assert_eq!(sink.taken.load(Ordering::SeqCst), 1);
        sink.enqueue(1, line()).unwrap();
        assert!(sink.settle(Duration::from_secs(20)).await);

        let without: &ReadAuditSink = Box::leak(Box::new(ReadAuditSink::new(1, None)));
        let refused = without.enqueue(0, line()).unwrap_err();
        assert_eq!(refused.as_str(), "AUDIT_UNAVAILABLE");
    }

    // spec: MEDULLA-IDENTITY-R610.5
    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn after_a_refused_line_no_read_is_taken_until_the_store_takes_it() {
        use medulla_types_contract::readiness_report::refused_audits_entry;
        let sink = sink(8);
        let refuses = Arc::new(AtomicBool::new(true));
        let written = Arc::new(Mutex::new(Vec::new()));
        let line = |index: u32| -> ReadAuditWrite {
            let (refuses, written) = (Arc::clone(&refuses), Arc::clone(&written));
            Box::new(move || {
                let (refuses, written) = (Arc::clone(&refuses), Arc::clone(&written));
                Box::pin(async move {
                    if refuses.load(Ordering::SeqCst) {
                        return Err("STORAGE_FULL: graph secret-name".to_string());
                    }
                    written.lock().unwrap().push(index);
                    Ok(())
                })
            })
        };
        assert_eq!(refused_audits_entry(), None);
        sink.enqueue(3, line(1)).unwrap();
        while refused_audits_entry().is_none() {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        let refused = sink.enqueue(3, line(2)).unwrap_err();
        assert_eq!(refused.as_str(), "AUDIT_UNAVAILABLE");
        // Another store file goes on.
        let other = Arc::new(AtomicBool::new(false));
        let seen = Arc::clone(&other);
        sink.enqueue(
            4,
            Box::new(move || {
                seen.store(true, Ordering::SeqCst);
                Box::pin(async { Ok(()) })
            }),
        )
        .unwrap();
        while !other.load(Ordering::SeqCst) {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        let entry = refused_audits_entry().expect("the refusal is listed");
        assert_eq!(entry.state_text, "failed");
        let reason = entry.reason.expect("a reason");
        assert!(reason.contains("STORAGE_FULL"), "{reason}");
        assert!(reason.contains("store file 3 "), "{reason}");
        assert!(!reason.contains("secret-name"), "{reason}");
        assert!(
            !sink.settle(Duration::from_millis(20)).await,
            "a stop does not wait for ever"
        );

        // The store takes lines again: nobody has to do anything, and no line is missing.
        refuses.store(false, Ordering::SeqCst);
        assert!(sink.settle(Duration::from_secs(20)).await);
        sink.enqueue(3, line(3)).unwrap();
        assert!(sink.settle(Duration::from_secs(20)).await);
        assert_eq!(*written.lock().unwrap(), [1, 3]);
        let entry = refused_audits_entry().expect("the count stays for this run");
        assert_eq!(entry.state_text, "ready");
    }

    /// The limit counts from the last line that was written, so a long queue is written whole.
    // spec: MEDULLA-DURABLE-KERNEL-R006.10
    #[tokio::test(start_paused = true)]
    async fn settling_waits_for_the_records_before_it() {
        let written = Arc::new(AtomicU64::new(0));
        let sink = sink(8);
        for _ in 0..5 {
            let written = Arc::clone(&written);
            sink.enqueue(
                0,
                Box::new(move || {
                    let written = Arc::clone(&written);
                    Box::pin(async move {
                        tokio::time::sleep(Duration::from_secs(6)).await;
                        written.fetch_add(1, Ordering::SeqCst);
                        Ok(())
                    })
                }),
            )
            .unwrap();
        }
        assert!(sink.settle(Duration::from_secs(10)).await);
        assert_eq!(written.load(Ordering::SeqCst), 5);
        sink.enqueue(0, Box::new(|| Box::pin(std::future::pending())))
            .unwrap();
        assert!(!sink.settle(Duration::from_secs(10)).await);
    }
}
