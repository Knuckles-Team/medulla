//! The read and claim audit sink (MEDULLA-IDENTITY-R610.5).
//!
//! A bounded queue feeds one drain task that appends the queued audit writes
//! to the graph audit chain. A full queue refuses the read, so no read goes
//! unaudited.

use std::future::Future;
use std::pin::Pin;
use std::sync::OnceLock;
use std::time::Duration;

use medulla_method_contract::contract::ServerErrorCode;
use tokio::sync::{mpsc, oneshot};

/// One audit write: the future appends the line to the graph audit chain.
pub type ReadAuditWrite = Pin<Box<dyn Future<Output = Result<(), String>> + Send>>;

/// Run one audit write. The read it belongs to was admitted already, so a line the store does not
/// take is reported: in the log and as the entry `audit_chain` of the readiness report.
async fn append(write: ReadAuditWrite) {
    if let Err(error) = write.await {
        tracing::error!(%error, "read audit append failed");
        medulla_method_contract::readiness_report::note_audit_unwritten(
            &error,
            medulla_kernel::kernel::dispatch_support::authoritative_now_ms(),
        );
    }
}

/// The bounded read-audit queue and its drain task.
pub struct ReadAuditSink {
    queue: mpsc::Sender<ReadAuditWrite>,
}

static SINK: OnceLock<ReadAuditSink> = OnceLock::new();

/// Wait until every record queued before this call is written, at most `limit`; `false` when
/// some are not (MEDULLA-DURABLE-KERNEL-R006.10).
pub async fn settle(limit: Duration) -> bool {
    match SINK.get() {
        Some(sink) => sink.settle(limit).await,
        None => true,
    }
}

impl ReadAuditSink {
    /// The queue is worked off in order, so a last entry that answers has every other behind it.
    async fn settle(&self, limit: Duration) -> bool {
        let (done, reached) = oneshot::channel();
        let last: ReadAuditWrite = Box::pin(async move {
            let _ = done.send(());
            Ok(())
        });
        let settled = async { self.queue.send(last).await.is_ok() && reached.await.is_ok() };
        tokio::time::timeout(limit, settled).await.unwrap_or(false)
    }

    /// A sink with `depth` queue slots; spawns its drain task on the current runtime.
    pub fn spawn(depth: usize) -> Self {
        let (queue, mut inbox) = mpsc::channel::<ReadAuditWrite>(depth.max(1));
        tokio::spawn(async move {
            while let Some(write) = inbox.recv().await {
                append(write).await;
            }
        });
        Self { queue }
    }

    /// The process sink, sized by `identity.read_audit_queue_depth`.
    ///
    /// Its drain runs on a dedicated thread with its own runtime, so the sink
    /// outlives whichever runtime first touched it: a drain task spawned on a
    /// caller's runtime dies with that runtime, after which every later read
    /// would be refused `AUDIT_UNAVAILABLE` against a closed queue.
    pub fn global() -> &'static Self {
        SINK.get_or_init(|| {
            let depth = medulla_server_request_context::knob_config::knobs()
                .identity_read_audit_queue_depth;
            let depth = usize::try_from(depth).unwrap_or(4_096).max(1);
            let (queue, mut inbox) = mpsc::channel::<ReadAuditWrite>(depth);
            let drain = std::thread::Builder::new()
                .name("medulla-read-audit".to_owned())
                .spawn(move || {
                    let runtime = match tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()
                    {
                        Ok(runtime) => runtime,
                        Err(error) => {
                            tracing::error!(%error, "read audit drain runtime failed to start");
                            return;
                        }
                    };
                    runtime.block_on(async move {
                        while let Some(write) = inbox.recv().await {
                            append(write).await;
                        }
                    });
                });
            if let Err(error) = drain {
                // The inbox dropped with the closure, so every enqueue refuses
                // AUDIT_UNAVAILABLE: no read goes unaudited.
                tracing::error!(%error, "read audit drain thread failed to start");
            }
            Self { queue }
        })
    }

    /// Queue one audit write. A full or closed queue refuses `AUDIT_UNAVAILABLE`.
    pub fn enqueue(&self, write: ReadAuditWrite) -> Result<(), ServerErrorCode> {
        self.queue
            .try_send(write)
            .map_err(|_| ServerErrorCode::AuditUnavailable)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: MEDULLA-DURABLE-KERNEL-R006.10
    #[tokio::test]
    async fn settling_waits_for_the_records_before_it() {
        use std::sync::{
            atomic::{AtomicUsize, Ordering},
            Arc,
        };
        let written = Arc::new(AtomicUsize::new(0));
        let sink = ReadAuditSink::spawn(8);
        for _ in 0..5 {
            let written = Arc::clone(&written);
            sink.enqueue(Box::pin(async move {
                tokio::time::sleep(Duration::from_millis(5)).await;
                written.fetch_add(1, Ordering::SeqCst);
                Ok(())
            }))
            .unwrap();
        }
        assert!(sink.settle(Duration::from_secs(30)).await);
        assert_eq!(written.load(Ordering::SeqCst), 5);
        sink.enqueue(Box::pin(std::future::pending())).unwrap();
        assert!(!sink.settle(Duration::from_millis(20)).await);
    }

    /// Verifies MEDULLA-IDENTITY-R610.5: Evidence: read and claim audit sink
    // spec: MEDULLA-IDENTITY-R610.5
    #[tokio::test]
    async fn full_queue_refuses_with_audit_unavailable() {
        let (queue, _inbox) = mpsc::channel::<ReadAuditWrite>(1);
        let sink = ReadAuditSink { queue };
        sink.enqueue(Box::pin(async { Ok(()) })).unwrap();
        let refused = sink.enqueue(Box::pin(async { Ok(()) })).unwrap_err();
        assert_eq!(refused.as_str(), "AUDIT_UNAVAILABLE");
    }

    // spec: MEDULLA-IDENTITY-R610.5
    #[tokio::test]
    async fn a_line_the_store_does_not_take_is_counted_in_the_readiness_report() {
        use medulla_method_contract::readiness_report::unwritten_audits_entry;
        assert_eq!(unwritten_audits_entry(), None);
        append(Box::pin(async { Ok(()) })).await;
        assert_eq!(unwritten_audits_entry(), None);
        for _ in 0..2 {
            let refused = "OBJECT_GRAPH_IDENTITY_MISSING: graph secret-name".to_string();
            append(Box::pin(async { Err(refused) })).await;
        }
        let entry = unwritten_audits_entry().expect("the lines are listed");
        assert_eq!(entry.state_text, "failed");
        let reason = entry.reason.expect("a reason");
        assert!(reason.contains("start: 2;"), "{reason}");
        assert!(reason.contains("OBJECT_GRAPH_IDENTITY_MISSING"), "{reason}");
        assert!(!reason.contains("secret-name"), "{reason}");
    }
}
