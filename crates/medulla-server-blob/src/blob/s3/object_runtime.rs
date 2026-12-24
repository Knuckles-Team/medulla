//! The bridge from the sync chunk store to the async object-store client.

use object_store::aws::{AmazonS3Builder, AmazonS3ConfigKey};
use object_store::{ClientConfigKey, RetryConfig};
use std::future::Future;
use std::sync::mpsc::{sync_channel, Receiver, RecvTimeoutError};
use std::time::Duration;

/// Requests one call makes at most: a HEAD, then a PUT or a GET.
const REQUESTS_PER_CALL: u32 = 2;

/// How long a stopped call may take to end. It ends at its next await.
const STOP_GRACE: Duration = Duration::from_secs(5);

/// Why a call has no answer of its own.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum ObjectCallError {
    /// The call did not end within the limit, and it was stopped.
    Deadline {
        operation: &'static str,
        limit: Duration,
    },
    /// The task that ran the call ended without an answer.
    WorkerGone { operation: &'static str },
}

impl std::fmt::Display for ObjectCallError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Deadline { operation, limit } => write!(
                f,
                "blob {operation}: the object store did not answer within {limit:?}"
            ),
            Self::WorkerGone { operation } => {
                write!(f, "blob {operation}: the object-store worker is gone")
            }
        }
    }
}

impl From<ObjectCallError> for String {
    fn from(error: ObjectCallError) -> Self {
        error.to_string()
    }
}

/// The longest a call of `client` under `retry` takes to report its own error: each request
/// starts its last attempt within the retry timeout, after at most one more pause.
pub(super) fn call_limit(
    client: &AmazonS3Builder,
    retry: &RetryConfig,
) -> Result<Duration, String> {
    let attempt = client
        .get_config_value(&AmazonS3ConfigKey::Client(ClientConfigKey::Timeout))
        .map(|timeout| {
            let signed: jiff::SignedDuration = timeout.parse()?;
            Duration::try_from(signed)
        })
        .transpose()
        .map_err(|error: jiff::Error| format!("object-store request timeout: {error}"))?
        .unwrap_or_default();
    let request = retry
        .retry_timeout
        .saturating_add(retry.backoff.max_backoff)
        .saturating_add(attempt);
    Ok(request.saturating_mul(REQUESTS_PER_CALL))
}

/// The runtime that drives the object-store client for the sync `ChunkStore` methods.
///
/// A served call may reach the store from any thread, a runtime worker included (a wire
/// listener's connection task, for one). There a nested `block_on` panics, and so does
/// dropping a runtime that joins its workers. So a call runs as a task on this runtime
/// while its caller waits on a channel, and the runtime is shut down without joining.
pub(super) struct ObjectRuntime {
    runtime: Option<tokio::runtime::Runtime>,
    limit: Duration,
}

impl ObjectRuntime {
    /// Start the runtime; a call may take up to `limit`.
    pub(super) fn start(limit: Duration) -> Result<Self, String> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .thread_name("medulla-blob-s3")
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?;
        Ok(Self {
            runtime: Some(runtime),
            limit,
        })
    }

    /// Run `call` on this runtime and wait for its answer from any thread.
    ///
    /// A call that passes the limit is stopped before this returns, so it sends nothing
    /// more to the store once the caller knows that `operation` failed.
    pub(super) fn wait<T: Send + 'static>(
        &self,
        operation: &'static str,
        call: impl Future<Output = T> + Send + 'static,
    ) -> Result<T, ObjectCallError> {
        let gone = ObjectCallError::WorkerGone { operation };
        let Some(runtime) = &self.runtime else {
            return Err(gone);
        };
        let (answer, answered) = sync_channel(1);
        let task = runtime.spawn(async move {
            // The receiver is gone only when the caller stopped waiting.
            let _ = answer.send(call.await);
        });
        match answered.recv_timeout(self.limit) {
            Ok(value) => Ok(value),
            Err(RecvTimeoutError::Disconnected) => Err(gone),
            Err(RecvTimeoutError::Timeout) => {
                task.abort();
                last_answer(&answered).ok_or(ObjectCallError::Deadline {
                    operation,
                    limit: self.limit,
                })
            }
        }
    }
}

/// Wait for a stopped call to end. It may have finished just before the stop, and then its
/// answer stands.
fn last_answer<T>(answered: &Receiver<T>) -> Option<T> {
    answered.recv_timeout(STOP_GRACE).ok()
}

impl Drop for ObjectRuntime {
    fn drop(&mut self) {
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_background();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: MEDULLA-CONTRACT-R080.1
    /// A call that never ends is refused at the limit with its operation's name, and it is
    /// stopped by then: nothing it would still do can happen after the caller was told.
    #[test]
    fn a_call_that_never_answers_is_stopped_at_the_limit() {
        let limit = Duration::from_millis(50);
        let runtime = ObjectRuntime::start(limit).expect("runtime");
        let (store_answers, store) = tokio::sync::oneshot::channel::<()>();
        let refused = runtime
            .wait("delete", async move {
                let _ = store.await;
            })
            .expect_err("no answer");
        assert_eq!(
            refused,
            ObjectCallError::Deadline {
                operation: "delete",
                limit
            }
        );
        assert!(refused.to_string().contains("blob delete"), "{refused}");
        assert!(
            store_answers.send(()).is_err(),
            "the stopped call no longer waits for the store"
        );
        assert_eq!(runtime.wait("read", async { 7 }), Ok(7), "still serves");
    }

    // spec: MEDULLA-CONTRACT-R080.1
    /// A call whose worker is gone is refused at once with its operation's name.
    #[test]
    fn a_call_whose_worker_is_gone_is_refused() {
        let mut runtime = ObjectRuntime::start(Duration::from_secs(60)).expect("runtime");
        let gone = ObjectCallError::WorkerGone { operation: "write" };
        let died = runtime.wait::<()>("write", async { panic!("the worker dies") });
        assert_eq!(
            died,
            Err(ObjectCallError::WorkerGone { operation: "write" })
        );
        drop(runtime.runtime.take());
        assert_eq!(runtime.wait("write", async {}), Err(gone));
    }

    // spec: MEDULLA-CONTRACT-R080.1
    /// The limit follows the client's own request timeout and retries.
    #[test]
    fn the_limit_is_longer_than_the_client_retries() {
        let retry = RetryConfig::default();
        let default = call_limit(&AmazonS3Builder::new(), &retry).expect("limit");
        assert!(default > retry.retry_timeout * REQUESTS_PER_CALL);
        let key = AmazonS3ConfigKey::Client(ClientConfigKey::Timeout);
        let slow = AmazonS3Builder::new().with_config(key, "10 minutes");
        let slow = call_limit(&slow, &retry).expect("limit");
        assert!(slow > Duration::from_secs(600) * REQUESTS_PER_CALL);
    }
}
