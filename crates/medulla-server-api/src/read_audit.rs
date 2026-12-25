//! The read and claim audit sink (MEDULLA-IDENTITY-R610.5).
//!
//! A bounded queue feeds one drain task that appends the queued audit lines
//! to their audit chain, in their order. A line that the store does not take is
//! tried again until the store takes it. Until then, and while the queue is full,
//! the sink takes no line, so its caller refuses the read. A stop of the engine
//! waits for the queued lines; the end of the process without a stop loses them.

use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;
use std::time::Duration;

use medulla_types_contract::contract::ServerErrorCode;
use medulla_types_contract::readiness_report::{
    audit_is_refused, note_audit_refused, note_audit_written,
};
use tokio::sync::{mpsc, watch};

/// One audit line: each call appends it to its audit chain, until one succeeds.
pub type ReadAuditWrite =
    Box<dyn Fn() -> Pin<Box<dyn Future<Output = Result<(), String>> + Send>> + Send + Sync>;

/// How long the drain waits before it tries a refused line again: at first, and at most. The
/// wait doubles with each refusal.
const FIRST_PAUSE: Duration = Duration::from_millis(250);
const LONGEST_PAUSE: Duration = Duration::from_secs(30);

/// Append one line. It returns when the store has it.
async fn append(line: ReadAuditWrite) {
    let mut pause = FIRST_PAUSE;
    while let Err(error) = line().await {
        tracing::error!(%error, "read audit append failed; audited reads are refused until one succeeds");
        note_audit_refused(
            &error,
            medulla_kernel::kernel::dispatch_support::authoritative_now_ms(),
        );
        tokio::time::sleep(pause).await;
        pause = (pause * 2).min(LONGEST_PAUSE);
    }
    note_audit_written();
}

/// The bounded read-audit queue and its drain task.
pub struct ReadAuditSink {
    queue: mpsc::Sender<ReadAuditWrite>,
    /// How many lines the sink took, and how many of them are written.
    taken: AtomicU64,
    written: watch::Receiver<u64>,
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

impl ReadAuditSink {
    /// A sink with `depth` queue slots and the drain that empties it.
    fn new(depth: usize) -> (Self, impl Future<Output = ()> + Send) {
        let (queue, mut inbox) = mpsc::channel::<ReadAuditWrite>(depth.max(1));
        let (count, written) = watch::channel(0);
        let sink = Self {
            queue,
            taken: AtomicU64::new(0),
            written,
        };
        let drain = async move {
            while let Some(line) = inbox.recv().await {
                append(line).await;
                count.send_modify(|written| *written += 1);
            }
        };
        (sink, drain)
    }

    /// The process sink, sized by `identity.read_audit_queue_depth`.
    ///
    /// Its drain runs on a dedicated thread with its own runtime, so the sink
    /// outlives whichever runtime first touched it: a drain task spawned on a
    /// caller's runtime dies with that runtime, after which every later read
    /// would be refused `AUDIT_UNAVAILABLE` against a closed queue.
    pub fn global() -> &'static Self {
        SINK.get_or_init(|| {
            let depth = medulla_server_api_knob_config::knob_config::knobs()
                .identity_read_audit_queue_depth;
            let (sink, drain) = Self::new(usize::try_from(depth).unwrap_or(4_096));
            let thread = std::thread::Builder::new()
                .name("medulla-read-audit".to_owned())
                .spawn(move || {
                    match tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()
                    {
                        Ok(runtime) => runtime.block_on(drain),
                        Err(error) => {
                            tracing::error!(%error, "read audit drain runtime failed to start");
                        }
                    }
                });
            if let Err(error) = thread {
                // The inbox dropped with the closure, so every enqueue refuses
                // AUDIT_UNAVAILABLE.
                tracing::error!(%error, "read audit drain thread failed to start");
            }
            sink
        })
    }

    /// Queue one audit line. While the queue is full or closed, or the store refuses the line
    /// before, the answer is `AUDIT_UNAVAILABLE`.
    pub fn enqueue(&self, line: ReadAuditWrite) -> Result<(), ServerErrorCode> {
        if audit_is_refused() {
            return Err(ServerErrorCode::AuditUnavailable);
        }
        self.queue
            .try_send(line)
            .map_err(|_| ServerErrorCode::AuditUnavailable)?;
        self.taken.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }

    async fn settle(&self, limit: Duration) -> bool {
        let taken = self.taken.load(Ordering::SeqCst);
        let mut written = self.written.clone();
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
    use std::sync::atomic::AtomicBool;
    use std::sync::{Arc, Mutex};

    /// Verifies MEDULLA-IDENTITY-R610.5: Evidence: read and claim audit sink
    // spec: MEDULLA-IDENTITY-R610.5
    #[tokio::test]
    async fn full_queue_refuses_with_audit_unavailable() {
        let (sink, _drain) = ReadAuditSink::new(1);
        let line = || -> ReadAuditWrite { Box::new(|| Box::pin(async { Ok(()) })) };
        sink.queue.try_send(line()).unwrap();
        let refused = sink.enqueue(line()).unwrap_err();
        assert_eq!(refused.as_str(), "AUDIT_UNAVAILABLE");
        assert_eq!(sink.taken.load(Ordering::SeqCst), 0);
    }

    // spec: MEDULLA-IDENTITY-R610.5
    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn after_a_refused_line_no_read_is_taken_until_the_store_takes_it() {
        use medulla_types_contract::readiness_report::refused_audits_entry;
        let (sink, drain) = ReadAuditSink::new(8);
        tokio::spawn(drain);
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
        sink.enqueue(line(1)).unwrap();
        while !audit_is_refused() {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        let refused = sink.enqueue(line(2)).unwrap_err();
        assert_eq!(refused.as_str(), "AUDIT_UNAVAILABLE");
        let entry = refused_audits_entry().expect("the refusal is listed");
        assert_eq!(entry.state_text, "failed");
        let reason = entry.reason.expect("a reason");
        assert!(reason.contains("STORAGE_FULL"), "{reason}");
        assert!(!reason.contains("secret-name"), "{reason}");
        assert!(
            !sink.settle(Duration::from_millis(20)).await,
            "a stop does not wait for ever"
        );

        // The store takes lines again: nobody has to do anything, and no line is missing.
        refuses.store(false, Ordering::SeqCst);
        assert!(sink.settle(Duration::from_secs(20)).await);
        sink.enqueue(line(3)).unwrap();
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
        let (sink, drain) = ReadAuditSink::new(8);
        tokio::spawn(drain);
        for _ in 0..5 {
            let written = Arc::clone(&written);
            sink.enqueue(Box::new(move || {
                let written = Arc::clone(&written);
                Box::pin(async move {
                    tokio::time::sleep(Duration::from_secs(6)).await;
                    written.fetch_add(1, Ordering::SeqCst);
                    Ok(())
                })
            }))
            .unwrap();
        }
        assert!(sink.settle(Duration::from_secs(10)).await);
        assert_eq!(written.load(Ordering::SeqCst), 5);
        sink.enqueue(Box::new(|| Box::pin(std::future::pending())))
            .unwrap();
        assert!(!sink.settle(Duration::from_secs(10)).await);
    }
}
