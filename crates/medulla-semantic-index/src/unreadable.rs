//! Stored data that is there and can not be read: what one request, job or worker pass met.
//!
//! A row (MEDULLA-DURABLE-KERNEL-R086.13): [`note_row`] keeps that the work took a row for
//! absent which is there. From then on [`admit_commit`] refuses every commit of that work.
//!
//! A vector store (MEDULLA-DURABLE-KERNEL-R895.1): the graph of such a store opens. The store is marked, so it refuses a write and it does not
//! serialize, and no image of it can replace the stored bytes. A read of it returns nothing,
//! which a caller could take for "nothing found". So a request runs in a [`Watched`] scope that
//! keeps a note of such a read: the request answers [`REFUSAL`] in place of its result, and
//! [`admit_commit`] refuses a commit that would store something derived from that read.
//!
//! The rights of the caller (MEDULLA-IDENTITY-R760.29): the scope also carries what the request
//! was admitted on ([`CommitRights`]), and a commit is refused when that no longer stands.

use crate::commit_rights::{CommitRights, RightsAtCommit};
use crate::kept_images::Kept;
use std::cell::RefCell;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::{Arc, OnceLock};
use std::task::{Context, Poll};

/// What a request that needs the vectors of such a graph answers.
pub const REFUSAL: &str = "ENGINE_UNAVAILABLE: the stored vectors of this graph can not be read; \
     they are kept as they are, and no vector of this graph is searched or written";

/// The refusal of a write that met a damaged row. It names no row: the caller may not be
/// allowed to know it. The log names it.
pub const ROW_DAMAGED: &str =
    "GRAPH_UNREADABLE: a stored record this change depends on can not be read; nothing was changed";

/// The refusal of a write that met a row the store did not give.
pub const ROW_UNAVAILABLE: &str = "BUSY: the store did not give a record this change depends on; \
     nothing was changed, try again";

/// The refusal of a write that met a row of a store an I/O error closed: trying again does not help.
pub const ROW_FAULTED: &str = "STORAGE_FAULT_LATCHED: a store this change depends on can not be \
     read since an I/O error; nothing was changed; repair the storage, then start the engine again";

static FOUND: AtomicU64 = AtomicU64::new(0);

/// How a stored row could not be read. The stronger one is kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub enum RowFault {
    /// The store failed. The same read may pass later.
    Unavailable = 1,
    /// The row does not decode. Only a removal or a replacement helps.
    Damaged = 2,
    /// The store is closed since an I/O error. Only a repair and a new start help.
    Faulted = 3,
}

/// The rows one piece of work could not read. Work inside it shares them.
#[derive(Default)]
struct Rows {
    fault: AtomicU8,
    refused: AtomicBool,
}

impl Rows {
    fn refusal(&self) -> Option<&'static str> {
        match self.fault.load(Ordering::Acquire) {
            0 => None,
            fault if fault == RowFault::Unavailable as u8 => Some(ROW_UNAVAILABLE),
            fault if fault == RowFault::Faulted as u8 => Some(ROW_FAULTED),
            _ => Some(ROW_DAMAGED),
        }
    }
}

/// What one request did so far.
#[derive(Default)]
struct Notes {
    /// The scope only says whose work runs. What that work meets is noted nowhere: a loop that
    /// lives as long as the engine would refuse every commit after its first damaged row.
    only_names: bool,
    read: AtomicBool,
    committed: AtomicBool,
    rows: Arc<Rows>,
    rights: RightsAtCommit,
    /// Of a request that only reads: the images it began with.
    kept: OnceLock<Arc<Kept>>,
}

impl Notes {
    /// The notes of work that starts inside the current one: vectors of its own, the same rows
    /// and the same rights.
    fn inner() -> Arc<Self> {
        let outer = noting();
        Arc::new(Self {
            rows: outer
                .as_ref()
                .map(|outer| Arc::clone(&outer.rows))
                .unwrap_or_default(),
            rights: rights_at_commit(),
            kept: outer.map(|outer| outer.kept.clone()).unwrap_or_default(),
            ..Self::default()
        })
    }

    /// The scope of the engine's own work, which only names it.
    fn naming(rights: RightsAtCommit) -> Arc<Self> {
        Arc::new(Self {
            only_names: true,
            rights,
            ..Self::default()
        })
    }

    /// A request that committed before it read keeps its answer: the commit stands.
    fn refuses(&self) -> bool {
        self.read.load(Ordering::Acquire) && !self.committed.load(Ordering::Acquire)
    }
}

thread_local! {
    static SCOPE: RefCell<Option<Arc<Notes>>> = const { RefCell::new(None) };
}

/// Puts the outer scope back, also when the work panics.
struct Restore(Option<Arc<Notes>>);

impl Drop for Restore {
    fn drop(&mut self) {
        let outer = self.0.take();
        SCOPE.with(|scope| *scope.borrow_mut() = outer);
    }
}

fn within<T>(notes: Option<Arc<Notes>>, work: impl FnOnce() -> T) -> T {
    let _restore = Restore(SCOPE.with(|scope| scope.replace(notes)));
    work()
}

fn current() -> Option<Arc<Notes>> {
    SCOPE.with(|scope| scope.borrow().clone())
}

/// The running work, when what it meets is noted.
fn noting() -> Option<Arc<Notes>> {
    current().filter(|notes| !notes.only_names)
}

/// Count one graph whose vector store could not be read when it opened.
pub fn count_one() {
    FOUND.fetch_add(1, Ordering::Relaxed);
}

/// How many times this process opened a graph whose vector store could not be read.
pub fn count() -> u64 {
    FOUND.load(Ordering::Relaxed)
}

/// Note that the running request read an unreadable store. Outside a scope there is no note.
pub fn note() {
    if let Some(notes) = noting() {
        notes.read.store(true, Ordering::Release);
    }
}

/// Note that the running work met a stored row it can not read. False outside a scope: then
/// nothing stops a commit of that work.
pub fn note_row(fault: RowFault) -> bool {
    let Some(notes) = noting() else {
        return false;
    };
    notes.rows.fault.fetch_max(fault as u8, Ordering::AcqRel);
    true
}

/// The image of the graph `graph` the running request reads, when the graph has another by now.
pub fn kept_image(graph: u64) -> Option<Arc<dyn std::any::Any + Send + Sync>> {
    SCOPE.with(|scope| scope.borrow().as_ref()?.kept.get()?.image(graph))
}

/// Run `work` on the graphs as they are now, also in a request that reads an older image.
pub fn at_present<T>(work: impl FnOnce() -> T) -> T {
    let present = current().map(|notes| {
        Arc::new(Notes {
            only_names: notes.only_names,
            rows: Arc::clone(&notes.rows),
            rights: notes.rights.clone(),
            ..Notes::default()
        })
    });
    within(present, work)
}

/// The running request waited for a change of a graph: it reads the graphs as they are now.
pub fn read_anew() {
    if let Some(kept) = current().and_then(|notes| notes.kept.get().cloned()) {
        kept.let_go();
    }
}

/// The running request turned out to read only: from here on it reads one image of every graph
/// (MEDULLA-DURABLE-KERNEL-R064.10).
pub fn read_one_image() {
    if let Some(notes) = noting() {
        notes.kept.get_or_init(Kept::begin);
    }
}

/// Refuse a commit of the running work when it met a row it can not read.
pub fn admit_rows() -> Result<(), String> {
    let Some(notes) = noting() else {
        return Ok(());
    };
    let Some(refusal) = notes.rows.refusal() else {
        return Ok(());
    };
    notes.rows.refused.store(true, Ordering::Release);
    Err(refusal.to_string())
}

/// The refusal a commit of the running work got for its rows, if one did. A handler may have
/// wrapped that error, so the request answers with this one.
pub fn refused_for_rows() -> Option<&'static str> {
    let rows = Arc::clone(&noting()?.rows);
    rows.refusal()
        .filter(|_| rows.refused.load(Ordering::Acquire))
}

type TaskName = fn() -> Option<String>;

static ENGINE_TASKS: parking_lot::RwLock<Vec<TaskName>> = parking_lot::RwLock::new(Vec::new());

/// Add a way to tell the name of the engine's own work that runs now: what starts such work lies
/// above this crate, and knows the names.
pub fn name_engine_tasks_by(name: TaskName) {
    let mut names = ENGINE_TASKS.write();
    if !names.iter().any(|known| std::ptr::fn_addr_eq(*known, name)) {
        names.push(name);
    }
}

/// Whose work runs now, for a commit another thread starts: the request, or the engine's own
/// work by its name.
pub fn rights_at_commit() -> RightsAtCommit {
    let rights = current()
        .map(|notes| notes.rights.clone())
        .unwrap_or_default();
    if !rights.is_unnamed() {
        return rights;
    }
    let names = ENGINE_TASKS.read();
    names
        .iter()
        .find_map(|name| name())
        .map(|name| RightsAtCommit::engine(&name))
        .unwrap_or_default()
}

/// Refuse a commit of the running request when the caller lost a right the request was admitted
/// on. A store asks this once the write is its turn, before the first row.
#[track_caller]
pub fn admit_rights() -> Result<(), String> {
    rights_at_commit().ask()
}

/// Ask the rights of the running request for the last time: the request ends them itself, and
/// what it began must be able to finish.
#[track_caller]
pub fn settle_rights() -> Result<(), String> {
    rights_at_commit().settle()
}

/// Note that the write the running request makes in `place` is not safe to repeat.
pub fn note_doubles(place: &str) {
    rights_at_commit().doubles(place);
}

/// Note that the running request stored something in `place`.
pub fn note_stored(place: &str) {
    rights_at_commit().stored(place);
}

/// Why a commit of the running request was refused for its rights, with what the request stored
/// before.
pub fn refused_for_rights() -> Option<String> {
    rights_at_commit().refusal()
}

/// Admit one durable commit of the running request, or refuse it because the request read an
/// unreadable store and would store what it derived without the vectors, or because it met an
/// unreadable row.
pub fn admit_commit() -> Result<(), String> {
    admit_rows()?;
    let Some(notes) = noting() else {
        return Ok(());
    };
    if notes.refuses() {
        return Err(REFUSAL.to_string());
    }
    notes.committed.store(true, Ordering::Release);
    Ok(())
}

/// Run `work` on this thread, and refuse its result if it read an unreadable store.
pub fn refuse_if_read<T>(work: impl FnOnce() -> T) -> Result<T, String> {
    let notes = Notes::inner();
    let output = within(Some(Arc::clone(&notes)), work);
    if notes.refuses() {
        note();
        return Err(REFUSAL.to_string());
    }
    Ok(output)
}

/// The scope of the caller, for work that runs elsewhere. The name of the engine's own work
/// goes with it: the other thread does not see the task it came from.
fn handed_over() -> Option<Arc<Notes>> {
    let notes = current();
    let named = notes
        .as_ref()
        .is_some_and(|notes| !notes.rights.is_unnamed());
    if named || rights_at_commit().is_unnamed() {
        return notes;
    }
    Some(Notes::naming(rights_at_commit()))
}

/// Carry the scope of the caller into `work`, which runs on another thread.
pub fn carry<T>(work: impl FnOnce() -> T) -> impl FnOnce() -> T {
    let notes = handed_over();
    move || within(notes, work)
}

/// Run `work` of the front `name`, which knows its callers by one configured credential alone.
pub fn as_front<T>(name: &str, work: impl FnOnce() -> T) -> T {
    let rights = RightsAtCommit::front(name);
    tracing::debug!(work = ?rights, "request of a front");
    within(Some(Notes::naming(rights)), work)
}

/// Run `work` as the engine's own work `name`.
pub fn as_engine<T>(name: &str, work: impl FnOnce() -> T) -> T {
    within(Some(Notes::naming(RightsAtCommit::engine(name))), work)
}

/// A request in its scope. Each poll enters the scope on the thread that runs it, so requests
/// that share a thread do not see each other's notes.
pub struct Watched<F> {
    request: Pin<Box<F>>,
    notes: Option<Arc<Notes>>,
}

impl<F: Future> Watched<F> {
    /// Run `request` in a scope of its own. Inside another one it shares the notes about rows.
    pub fn new(request: F) -> Self {
        Self {
            request: Box::pin(request),
            notes: Some(Notes::inner()),
        }
    }

    /// Hold every commit of the request against `rights`.
    #[must_use]
    pub fn on_rights(self, rights: Option<Arc<dyn CommitRights>>) -> Self {
        self.on(RightsAtCommit::request(rights))
    }

    fn on(mut self, rights: RightsAtCommit) -> Self {
        let notes = self.notes.take();
        let kept = notes
            .as_ref()
            .map(|notes| notes.kept.clone())
            .unwrap_or_default();
        let rows = notes
            .map(|notes| Arc::clone(&notes.rows))
            .unwrap_or_default();
        self.notes = Some(Arc::new(Notes {
            rows,
            rights,
            kept,
            ..Notes::default()
        }));
        self
    }

    /// Admit the request to read only: a commit of it is refused. It reads one image of every
    /// graph (MEDULLA-DURABLE-KERNEL-R064.10).
    #[must_use]
    pub fn on_reading(self) -> Self {
        let request = self.on(RightsAtCommit::reading());
        if let Some(notes) = request.notes.as_ref() {
            notes.kept.get_or_init(Kept::begin);
        }
        request
    }

    /// Admit the request to read in the turn of a writer, on `rights`: a commit of it is refused.
    #[must_use]
    pub fn on_reading_in_turn(self, rights: Option<Arc<dyn CommitRights>>) -> Self {
        self.on(RightsAtCommit::reading_in_turn(rights))
    }

    /// Run `work`, the engine's own, under `name`.
    pub fn engine(name: &str, work: F) -> Self {
        Self {
            request: Box::pin(work),
            notes: Some(Notes::naming(RightsAtCommit::engine(name))),
        }
    }

    /// Run `request`, which another task drives, in the scope of the caller.
    pub fn carried(request: F) -> Self {
        Self {
            request: Box::pin(request),
            notes: handed_over(),
        }
    }
}

impl<F: Future> Future for Watched<F> {
    /// The output, and whether it must be refused.
    type Output = (F::Output, bool);

    fn poll(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Self::Output> {
        let notes = self.notes.clone();
        let step = within(notes.clone(), || self.request.as_mut().poll(context));
        step.map(|output| (output, notes.is_some_and(|notes| notes.refuses())))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commit_rights::WORK_UNNAMED;
    use crate::semantic::SemanticStore;

    // spec: MEDULLA-DURABLE-KERNEL-R895.1
    #[test]
    fn an_unreadable_store_refuses_writes_and_images_and_notes_every_read() {
        let store = SemanticStore::unreadable();
        let mut copy = store.clone();
        assert!(copy.is_unreadable());
        assert!(copy.add_embedding("a".into(), vec![1.0]).is_err());
        assert!(rmp_serde::to_vec_named(&copy).is_err());

        let refused = |read: &dyn Fn()| refuse_if_read(read).is_err();
        assert!(refused(&|| drop(store.semantic_search(&[1.0], 1))));
        assert!(refused(&|| drop(store.semantic_search_filtered(
            &[1.0],
            1,
            |_| true
        ))));
        assert!(refused(&|| drop(store.get_embedding("a"))));
        assert!(refused(&|| drop(store.exact_rank_candidates(
            &[1.0],
            ["a"],
            1
        ))));
        assert!(!refused(&|| drop(SemanticStore::new().get_embedding("a"))));
        assert_ne!(store.generation(), store.generation());
    }

    // spec: MEDULLA-DURABLE-KERNEL-R895.1
    #[test]
    fn a_commit_after_such_a_read_is_refused_and_a_commit_before_it_stands() {
        let read_then_commit = refuse_if_read(|| {
            std::thread::scope(|scope| {
                scope.spawn(carry(note));
            });
            admit_commit()
        });
        assert_eq!(read_then_commit, Err(REFUSAL.to_string()));
        let commit_then_read = refuse_if_read(|| {
            let admitted = admit_commit();
            note();
            admitted
        });
        assert_eq!(commit_then_read, Ok(Ok(())));
        note();
        assert_eq!(admit_commit(), Ok(()), "no scope, no note");
    }

    struct Until(AtomicBool);

    impl CommitRights for Until {
        fn still_stand(&self) -> Result<(), String> {
            match self.0.load(Ordering::Acquire) {
                true => Err("WRITE_CONFLICT: lost".to_string()),
                false => Ok(()),
            }
        }
    }

    fn on_a_thread<T: Send>(work: impl FnOnce() -> T + Send) -> std::thread::Result<T> {
        std::thread::scope(|scope| scope.spawn(work).join())
    }

    fn finished<F: Future>(request: Watched<F>) -> F::Output {
        let mut request = std::pin::pin!(request);
        let waker = std::task::Waker::noop();
        match request.as_mut().poll(&mut Context::from_waker(waker)) {
            Poll::Ready((output, _)) => output,
            Poll::Pending => panic!("the request waits for nothing"),
        }
    }

    // spec: MEDULLA-IDENTITY-R760.29
    #[test]
    fn a_lost_right_refuses_every_commit_of_its_request_on_every_thread_until_it_is_settled() {
        let lost = Arc::new(Until(AtomicBool::new(false)));
        let rights: Arc<dyn CommitRights> = lost.clone();
        let refused = Err("WRITE_CONFLICT: lost".to_string());
        let seen = finished(
            Watched::new(async {
                let held = admit_rights();
                let elsewhere = rights_at_commit();
                lost.0.store(true, Ordering::Release);
                let elsewhere = on_a_thread(move || elsewhere.ask());
                let inner = refuse_if_read(admit_rights);
                let settled = settle_rights();
                (held, admit_rights(), elsewhere.unwrap(), inner, settled)
            })
            .on_rights(Some(Arc::clone(&rights))),
        );
        assert_eq!(
            seen,
            (
                Ok(()),
                refused.clone(),
                refused.clone(),
                Ok(refused.clone()),
                refused
            )
        );
        lost.0.store(false, Ordering::Release);
        let seen = finished(
            Watched::new(async {
                let settled = settle_rights();
                lost.0.store(true, Ordering::Release);
                (settled, admit_rights(), refuse_if_read(admit_rights))
            })
            .on_rights(Some(rights)),
        );
        assert_eq!(seen, (Ok(()), Ok(()), Ok(Ok(()))));
    }

    // spec: MEDULLA-IDENTITY-R760.29
    #[test]
    fn a_commit_says_whose_work_it_is_and_unnamed_work_commits_nothing() {
        let whose = || (admit_rights(), format!("{:?}", rights_at_commit()));
        let named = |name: &str| (Ok(()), name.to_string());
        assert_eq!(as_engine("sweep", whose), named("engine: sweep"));
        let front = named("front S3, configured credential");
        assert_eq!(as_front("S3", whose), front);
        // The name goes along to a thread and to a task, and is not left behind.
        let carried = as_front("S3", || carry(whose));
        assert_eq!(on_a_thread(carried).unwrap(), front);
        let carried = as_engine("sweep", || Watched::carried(async { whose() }));
        assert_eq!(finished(carried), named("engine: sweep"));
        let admitted = Watched::new(async { whose() }).on_rights(None);
        assert_eq!(finished(admitted), named("request"));

        // Work nobody named, on this thread or on one it was not carried to, and a request that
        // was admitted to read. A test ends there; the shipped engine refuses.
        let refused = |work: Box<dyn FnOnce() + Send>| {
            let reason = on_a_thread(work).unwrap_err();
            let reason = reason.downcast::<String>().unwrap();
            assert!(reason.starts_with(WORK_UNNAMED), "{reason}");
        };
        refused(Box::new(|| drop(admit_rights())));
        refused(Box::new(|| {
            as_engine("sweep", || {
                std::thread::scope(|scope| {
                    let lost = scope.spawn(|| drop(admit_rights())).join();
                    std::panic::resume_unwind(lost.unwrap_err());
                })
            })
        }));
        refused(Box::new(|| {
            finished(Watched::new(async { drop(admit_rights()) }).on_reading());
        }));
        // Neither does one that may enter the turn of a writer: it reads there, and that is all.
        let enters = || Watched::new(async { rights_at_commit().ask_to_read() });
        assert_eq!(finished(enters().on_reading_in_turn(None)), Ok(()));
        refused(Box::new(|| {
            let writes = Watched::new(async { drop(admit_rights()) });
            finished(writes.on_reading_in_turn(None));
        }));
        refused(Box::new(move || drop(finished(enters().on_reading()))));
    }

    // spec: MEDULLA-DURABLE-KERNEL-R086.13
    #[test]
    fn work_that_only_has_a_name_goes_on_after_a_damaged_row() {
        as_engine("sweep", || {
            assert!(!note_row(RowFault::Damaged));
            assert_eq!(admit_commit(), Ok(()));
        });
    }

    // spec: MEDULLA-DURABLE-KERNEL-R086.13
    #[test]
    fn an_unreadable_row_refuses_every_later_commit_of_its_work_and_of_the_work_around_it() {
        let commits = refuse_if_read(|| {
            let first = admit_commit();
            assert_eq!(refused_for_rows(), None);
            let inner = refuse_if_read(|| {
                assert!(note_row(RowFault::Unavailable));
                admit_commit()
            });
            let outer = admit_commit();
            assert!(note_row(RowFault::Damaged));
            assert!(note_row(RowFault::Unavailable));
            assert_eq!(admit_commit(), Err(ROW_DAMAGED.to_string()));
            assert_eq!(refused_for_rows(), Some(ROW_DAMAGED));
            (first, inner, outer)
        });
        let busy = Err(ROW_UNAVAILABLE.to_string());
        assert_eq!(commits, Ok((Ok(()), Ok(busy.clone()), busy)));
        assert!(!note_row(RowFault::Damaged), "no scope keeps it");
        assert_eq!(admit_commit(), Ok(()));
    }
}
