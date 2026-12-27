//! The cancellation scope of one served native request (EH-536).
//!
//! A client that gives up on a request — its own deadline expired, so it closed
//! the connection — used to leave the engine running the abandoned work to the
//! end: a ConnectorPack import kept its tenant's pack lock and every later pack
//! operation for that tenant queued behind it. The transport now gives every
//! dispatched request a [`RequestCancel`] and trips it when the connection's
//! peer closes or the server dispatch deadline expires; long-running handlers
//! read it with [`current`] and stop:
//!
//! * waits (a pack lock) race it and give up with [`CANCELLED`];
//! * CPU-bound work runs through [`interruptible`], which installs it as the
//!   `medulla_semantic_index::interrupt` probe the reasoning step loops poll, and discards the
//!   result of an interrupted run.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

/// Error prefix a cancelled request reports (nobody is normally left to read it).
pub const CANCELLED: &str =
    "CANCELLED: the request was abandoned (client disconnected or deadline expired)";

/// What a request answers when it needed vectors that can not be read
/// (MEDULLA-DURABLE-KERNEL-R895.1).
pub const VECTORS_UNREADABLE: &str = medulla_semantic_index::unreadable::REFUSAL;

/// Run `request` and say whether it must be refused because it read vectors that can not be
/// read. A commit after such a read refuses, so a refused request committed nothing.
pub async fn watched<F: Future>(request: F) -> (F::Output, bool) {
    medulla_semantic_index::unreadable::Watched::new(request).await
}

/// [`watched`], with every commit of `request` held against `rights` (MEDULLA-IDENTITY-R760.29).
pub async fn watched_on<F: Future>(
    rights: Option<Arc<dyn medulla_semantic_index::commit_rights::CommitRights>>,
    request: F,
) -> (F::Output, bool) {
    medulla_semantic_index::unreadable::Watched::new(request)
        .on_rights(rights)
        .await
}

/// Run `write`, a step of the running request, with each commit held against `rights` too, beside
/// those the request was admitted on.
pub async fn also_on<F: Future>(
    rights: Arc<dyn medulla_semantic_index::commit_rights::CommitRights>,
    write: F,
) -> F::Output {
    struct Both {
        request: medulla_semantic_index::commit_rights::RightsAtCommit,
        also: Arc<dyn medulla_semantic_index::commit_rights::CommitRights>,
    }
    impl medulla_semantic_index::commit_rights::CommitRights for Both {
        fn still_stand(&self) -> Result<(), String> {
            self.request.ask()?;
            self.also.still_stand()
        }
    }
    let request = medulla_semantic_index::unreadable::rights_at_commit();
    let both = Both {
        request,
        also: rights,
    };
    watched_on(Some(Arc::new(both)), write).await.0
}

/// What a served request was admitted to (MEDULLA-IDENTITY-R760.29).
pub enum Admitted {
    /// To write, on the rights the store holds for its caller, when there are any.
    ToWrite(Option<Arc<dyn medulla_semantic_index::commit_rights::CommitRights>>),
    /// To read: a commit of it is refused.
    ToRead,
    /// To read in the turn of a writer, on the rights the store holds for its caller, when there
    /// are any: a commit of it is refused.
    ToReadInTurn(Option<Arc<dyn medulla_semantic_index::commit_rights::CommitRights>>),
    /// A replicated apply. It was admitted where it was proposed.
    Replicated,
}

/// The name a replica writes under while it applies a committed entry of the consensus log.
const REPLICATED_APPLY: &str = "replicated apply";

/// Run `apply`, which applies committed entries of the consensus log. The rights of a proposer
/// are asked before its entry is proposed; afterwards every replica stores the entry alike
/// (MEDULLA-IDENTITY-R760.29). Nothing a client sends may choose this: only the state machine
/// calls it, and `governance_guard` counts its callers.
pub async fn apply_of_the_log<F: Future>(apply: F) -> F::Output {
    engine_work(REPLICATED_APPLY, apply).await
}

/// [`watched`], with every commit of `request` held against what it was admitted to.
pub async fn watched_as<F: Future>(admitted: Admitted, request: F) -> (F::Output, bool) {
    use medulla_semantic_index::unreadable::Watched;
    match admitted {
        Admitted::ToWrite(rights) => Watched::new(request).on_rights(rights).await,
        Admitted::ToRead => Watched::new(request).on_reading().await,
        Admitted::ToReadInTurn(rights) => Watched::new(request).on_reading_in_turn(rights).await,
        Admitted::Replicated => Watched::engine(REPLICATED_APPLY, request).await,
    }
}

/// The running statement turned out to read only: it reads one image of every graph to its end
/// (MEDULLA-DURABLE-KERNEL-R064.10).
pub fn read_one_image() {
    medulla_semantic_index::unreadable::read_one_image();
}

/// The running request waited for a change: what it reads from here on is as the graphs are now
/// (MEDULLA-DURABLE-KERNEL-R064.10).
pub fn read_anew() {
    medulla_semantic_index::unreadable::read_anew();
}

/// Ask the rights of the running request for the last time, before it ends them itself.
pub fn settle_rights() -> Result<(), String> {
    medulla_semantic_index::unreadable::settle_rights()
}

/// Refuse the write of the running request when its caller lost a right while it waited. A store
/// asks this once the write is its turn, before the first row (MEDULLA-IDENTITY-R760.29).
#[track_caller]
pub fn admit_rights() -> Result<(), String> {
    medulla_semantic_index::unreadable::admit_rights()
}

/// The end of a refusal that another try may get past.
pub const JUDGED_ANEW: &str = medulla_semantic_index::commit_rights::JUDGED_ANEW;

/// Note that the running request stored something in `place`.
pub fn note_stored(place: &str) {
    medulla_semantic_index::unreadable::note_stored(place);
}

/// Why a commit of the running request was refused for its rights, with what it stored before.
pub fn refused_for_rights() -> Option<String> {
    medulla_semantic_index::unreadable::refused_for_rights()
}

/// The rights `agent` is admitted on now (MEDULLA-IDENTITY-R760.29). `context` is the signed
/// request it sent; a login of a wire has none.
#[cfg(feature = "security")]
pub async fn admitted_rights(
    state: &tokio::sync::RwLock<crate::state::ServerState>,
    agent: &str,
    context: Option<&medulla_server_api_knob_config::authority_context::VerifiedRequestContext>,
) -> Option<Arc<dyn medulla_semantic_index::commit_rights::CommitRights>> {
    use medulla_isolation::rbac_persist::kept_rights::ActingDelegation;
    let acting = context.filter(|context| context.acting_host().is_some());
    let delegation = acting.and_then(|context| {
        Some(ActingDelegation {
            id: context.delegation_claim()?.to_string(),
            tenant: context.tenant().to_string(),
            scopes: &medulla_capabilities::scopes::ScopeRegistry,
        })
    });
    let now_ms = medulla_kernel::kernel::dispatch_support::authoritative_now_ms();
    state
        .read()
        .await
        .isolation
        .admitted_rights(agent, delegation, now_ms)
}

tokio::task_local! {
    /// The caller of the running request and the rights it held before it was judged.
    static HELD_BEFORE: (String, Option<Arc<dyn medulla_semantic_index::commit_rights::CommitRights>>);
}

/// Judge and answer `request` of `agent`, whose rights were `rights` before the first judgement:
/// what it loses from then on is noticed at each commit (MEDULLA-IDENTITY-R760.29).
pub async fn judged_after<F: Future>(
    agent: String,
    rights: Option<Arc<dyn medulla_semantic_index::commit_rights::CommitRights>>,
    request: F,
) -> F::Output {
    HELD_BEFORE.scope((agent, rights), request).await
}

/// What `caller` was admitted on: the rights it held before the running request was
/// judged, or those it holds now when nothing judged it before.
pub async fn held_when_judged(
    state: &tokio::sync::RwLock<crate::state::ServerState>,
    caller: &medulla_server_api_knob_config::authority_context::VerifiedRequestContext,
) -> Option<Arc<dyn medulla_semantic_index::commit_rights::CommitRights>> {
    let before = HELD_BEFORE
        .try_with(|(agent, rights)| (agent == caller.agent_id()).then(|| rights.clone()));
    if let Ok(Some(rights)) = before {
        return rights;
    }
    admitted_rights(state, caller.agent_id(), Some(caller)).await
}

/// A build without the policy store admits nobody on a stored right.
#[cfg(not(feature = "security"))]
pub async fn admitted_rights(
    _state: &tokio::sync::RwLock<crate::state::ServerState>,
    _agent: &str,
    _context: Option<&medulla_server_api_knob_config::authority_context::VerifiedRequestContext>,
) -> Option<Arc<dyn medulla_semantic_index::commit_rights::CommitRights>> {
    None
}

/// Run `work`, whose result is stored, and refuse it if it read vectors that can not be read.
pub fn refuse_unreadable<T>(work: impl FnOnce() -> T) -> Result<T, String> {
    medulla_semantic_index::unreadable::refuse_if_read(work)
}

/// The refusal that a commit of the running request got because the request met a stored row it
/// can not read (MEDULLA-DURABLE-KERNEL-R086.13).
pub fn refused_for_rows() -> Option<&'static str> {
    medulla_semantic_index::unreadable::refused_for_rows()
}

/// Run `work`, the engine's own, under `name`: it has no caller whose rights could end
/// (MEDULLA-IDENTITY-R760.29).
pub async fn engine_work<F: Future>(name: &str, work: F) -> F::Output {
    medulla_semantic_index::unreadable::Watched::engine(name, work)
        .await
        .0
}

/// Run `work` of the front `name`, which knows its callers by the credential the server is
/// configured with and by nothing else (MEDULLA-IDENTITY-R760.29).
pub fn front_work<T>(name: &str, work: impl FnOnce() -> T) -> T {
    medulla_semantic_index::unreadable::as_front(name, work)
}

/// Run `job`, which another task drives, in the scope of the request that made it: its rights,
/// the writer it counts for and its cancellation (MEDULLA-IDENTITY-R760.29).
pub fn carried<F: Future>(job: F) -> impl Future<Output = F::Output> {
    let job = medulla_semantic_index::unreadable::Watched::carried(job);
    let (writer, cancel) = (current_writer(), current());
    let job = CURRENT.scope(cancel, async move { job.await.0 });
    async move {
        match writer {
            Some(writer) => with_writer(writer, job).await,
            None => job.await,
        }
    }
}

/// [`carried`] for a `job` that the caller spawns as a task of its own; it reads the clock of the
/// caller too.
pub fn task<F>(job: F) -> impl Future<Output = F::Output> + Send + 'static
where
    F: Future + Send + 'static,
    F::Output: Send + 'static,
{
    medulla_kernel::kernel::dispatch_support::carry_engine_clock_future(carried(job))
}

/// One request's cancellation flag, awaitable and cheap to clone.
#[derive(Clone)]
pub struct RequestCancel(Arc<tokio::sync::watch::Sender<bool>>);

impl Default for RequestCancel {
    fn default() -> Self {
        Self::new()
    }
}

impl RequestCancel {
    pub fn new() -> Self {
        Self(Arc::new(tokio::sync::watch::channel(false).0))
    }

    pub fn cancel(&self) {
        self.0.send_replace(true);
    }

    pub fn is_cancelled(&self) -> bool {
        *self.0.borrow()
    }

    /// Resolves once [`Self::cancel`] has been called (immediately if it was).
    pub async fn cancelled(&self) {
        let mut watch = self.0.subscribe();
        // The sender lives in `self`, so the channel cannot close under us.
        let _ = watch.wait_for(|cancelled| *cancelled).await;
    }
}

tokio::task_local! {
    static CURRENT: RequestCancel;
}

/// Run one request's dispatch future with `cancel` as its [`current`] scope.
pub async fn scope<F: Future>(cancel: RequestCancel, dispatch: F) -> F::Output {
    CURRENT.scope(cancel, dispatch).await
}

/// The running request's cancellation; a never-cancelled one outside a served
/// request (in-process callers, background tasks).
pub fn current() -> RequestCancel {
    CURRENT
        .try_with(RequestCancel::clone)
        .unwrap_or_else(|_| RequestCancel::new())
}

tokio::task_local! {
    static WRITER: String;
}

/// Run one counted write's dispatch future with `principal` as its [`current_writer`]
/// (MEDULLA-IDENTITY-R700.7). The durable backend reads it where the write commits, so the
/// write-day bump rides that commit's own transaction.
pub async fn with_writer<F: Future>(principal: String, dispatch: F) -> F::Output {
    WRITER.scope(principal, dispatch).await
}

/// Box one hop of a deep async dispatch chain. `make` builds the hop's future inside this
/// function, so the future's full unresumed state lives in this frame, which is gone when it
/// returns, and the caller keeps one pointer instead of the future. Awaiting a hop's future
/// directly keeps that future in the caller's frame; at opt-level 0 a chain of such hops
/// overflowed a 2 MiB test-thread stack.
#[inline(never)]
pub fn hop<'a, T, F, Fut>(make: F) -> Pin<Box<dyn Future<Output = T> + Send + 'a>>
where
    F: FnOnce() -> Fut,
    Fut: Future<Output = T> + Send + 'a,
{
    Box::pin(make())
}

/// The verified principal of the counted write now committing; `None` outside one.
pub fn current_writer() -> Option<String> {
    WRITER.try_with(String::clone).ok()
}

/// Run blocking `work` interruptibly on behalf of `cancel`'s request. An
/// interrupted run's result is partial by construction, so once `cancel` has
/// tripped the result is discarded and [`CANCELLED`] is returned instead.
pub fn interruptible<T>(cancel: &RequestCancel, work: impl FnOnce() -> T) -> Result<T, String> {
    let probe = cancel.clone();
    let output = medulla_semantic_index::interrupt::scoped(move || probe.is_cancelled(), work);
    if cancel.is_cancelled() {
        return Err(CANCELLED.to_string());
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn cancelled_resolves_for_a_cancel_before_or_after_the_wait() {
        let early = RequestCancel::new();
        early.cancel();
        early.cancelled().await;

        let late = RequestCancel::new();
        let waiter = tokio::spawn({
            let late = late.clone();
            async move { late.cancelled().await }
        });
        tokio::task::yield_now().await;
        assert!(!waiter.is_finished());
        late.cancel();
        waiter.await.unwrap();
        assert!(late.is_cancelled());
    }

    #[tokio::test]
    async fn current_is_the_scoped_request_and_fresh_outside_one() {
        assert!(!current().is_cancelled());
        let cancel = RequestCancel::new();
        cancel.cancel();
        assert!(scope(cancel, async { current().is_cancelled() }).await);
    }

    #[test]
    fn an_interrupted_run_reports_cancelled_not_its_partial_result() {
        let cancel = RequestCancel::new();
        assert_eq!(interruptible(&cancel, || 7), Ok(7));
        let tripped = cancel.clone();
        let outcome = interruptible(&cancel, move || {
            tripped.cancel();
            medulla_semantic_index::interrupt::requested()
        });
        assert_eq!(outcome, Err(CANCELLED.to_string()));
    }
}
