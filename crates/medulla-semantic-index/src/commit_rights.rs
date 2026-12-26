//! The rights of a request, asked where its commits start (MEDULLA-IDENTITY-R760.29).
//!
//! The scope of a request ([`crate::unreadable::Watched`]) carries one [`RightsAtCommit`]. It
//! goes with a commit to whatever thread makes it, and it keeps what the request stored so far,
//! so that a refusal in the middle of a request says which steps stand.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use parking_lot::Mutex;

/// The end of the refusal of a write whose caller lost a right that another try may do without.
pub const JUDGED_ANEW: &str =
    ". Sent again, the request is judged on the rights the caller holds now";

/// The rights a request was admitted on.
pub trait CommitRights: Send + Sync {
    /// Whether the caller still holds them now. A refusal names its code.
    fn still_stand(&self) -> Result<(), String>;
}

struct Held {
    rights: Arc<dyn CommitRights>,
    /// The request ended the rights itself, as its last step but the commit.
    settled: AtomicBool,
    refused: Mutex<Option<String>>,
    /// The places the request stored something in, with the number of its commits there.
    stored: Mutex<BTreeMap<String, u64>>,
    doubles: Mutex<Doubles>,
}

impl Held {
    fn new(rights: Arc<dyn CommitRights>) -> Arc<Self> {
        Arc::new(Self {
            rights,
            settled: AtomicBool::new(false),
            refused: Mutex::default(),
            stored: Mutex::default(),
            doubles: Mutex::default(),
        })
    }

    fn ask(&self) -> Result<(), String> {
        if self.settled.load(Ordering::Acquire) {
            return Ok(());
        }
        self.rights.still_stand().inspect_err(|refusal| {
            *self.refused.lock() = Some(refusal.clone());
        })
    }
}

/// The places whose writes a second request with the same content would store once more.
#[derive(Default)]
struct Doubles {
    staged: BTreeSet<String>,
    stored: BTreeSet<String>,
}

/// The refusal of a write that reached a store without saying whose work it is.
pub const WORK_UNNAMED: &str =
    "INTERNAL: a write reached the store that names neither the request nor the work of the \
     engine it belongs to; nothing was changed";

/// Whose work a commit is.
#[derive(Clone, Default)]
enum Work {
    /// Nobody said. No commit of such work passes.
    #[default]
    Unnamed,
    /// The engine's own work, by the name it started under.
    Engine(Arc<str>),
    /// The work of a front that knows its callers by one configured credential alone.
    Front(Arc<str>),
    /// A request that was admitted on no right the store can take away.
    Admitted,
    /// A request that was admitted to read. No commit of it passes.
    Reading,
    /// A request that was admitted to read and is answered in the turn of a writer, on the rights
    /// it was admitted on. No commit of it passes.
    Turn(Option<Arc<Held>>),
    /// A request, with the rights it was admitted on.
    Held(Arc<Held>),
}

/// The question whether the rights of a request still stand, to be asked where its commit
/// starts, on whatever thread that is.
#[derive(Clone, Default)]
pub struct RightsAtCommit(Work);

impl RightsAtCommit {
    /// The engine's own work `name`: it has no caller whose rights could end.
    pub(crate) fn engine(name: &str) -> Self {
        Self(Work::Engine(name.into()))
    }

    /// The work of the front `name`, for whoever holds its configured credential.
    pub(crate) fn front(name: &str) -> Self {
        Self(Work::Front(
            format!("front {name}, configured credential").into(),
        ))
    }

    /// The rights of a request: `None` for one admitted on no right the store can take away.
    pub(crate) fn request(rights: Option<Arc<dyn CommitRights>>) -> Self {
        rights.map_or(Self(Work::Admitted), Self::held)
    }

    fn rights(&self) -> Option<&Arc<Held>> {
        match &self.0 {
            Work::Held(held) | Work::Turn(Some(held)) => Some(held),
            Work::Unnamed
            | Work::Engine(_)
            | Work::Front(_)
            | Work::Admitted
            | Work::Reading
            | Work::Turn(None) => None,
        }
    }

    /// A request that was admitted to read.
    pub(crate) fn reading() -> Self {
        Self(Work::Reading)
    }

    /// A request that was admitted to read in the turn of a writer.
    pub(crate) fn reading_in_turn(rights: Option<Arc<dyn CommitRights>>) -> Self {
        Self(Work::Turn(rights.map(Held::new)))
    }

    /// Whether nobody said whose work this is.
    pub fn is_unnamed(&self) -> bool {
        matches!(self.0, Work::Unnamed)
    }

    /// Whether a commit of this work is refused whatever its caller may do.
    pub fn is_barred(&self) -> bool {
        matches!(self.0, Work::Unnamed | Work::Reading | Work::Turn(_))
    }

    pub(crate) fn held(rights: Arc<dyn CommitRights>) -> Self {
        Self(Work::Held(Held::new(rights)))
    }

    /// Whether a store has nothing to ask when the write is its turn.
    pub fn is_settled(&self) -> bool {
        matches!(self.0, Work::Engine(_) | Work::Front(_) | Work::Admitted)
    }

    /// Refuse the commit when the caller lost a right the request was admitted on, and when
    /// nobody said whose work it is.
    #[track_caller]
    pub fn ask(&self) -> Result<(), String> {
        match &self.0 {
            Work::Unnamed | Work::Reading | Work::Turn(_) => unnamed(),
            Work::Engine(_) | Work::Front(_) | Work::Admitted => Ok(()),
            Work::Held(held) => held.ask(),
        }
    }

    /// [`Self::ask`] for a read that is answered in the turn of the writer and stores nothing.
    #[track_caller]
    pub fn ask_to_read(&self) -> Result<(), String> {
        match &self.0 {
            Work::Turn(held) => held.as_ref().map_or(Ok(()), |held| held.ask()),
            _ => self.ask(),
        }
    }

    /// Ask for the last time: the request ends its rights itself.
    pub(crate) fn settle(&self) -> Result<(), String> {
        self.ask()?;
        if let Some(held) = self.rights() {
            held.settled.store(true, Ordering::Release);
        }
        Ok(())
    }

    /// Note that the commit being made in `place` is not safe to repeat: nothing it writes has a
    /// key a second write would meet.
    pub(crate) fn doubles(&self, place: &str) {
        if let Some(held) = self.rights() {
            held.doubles.lock().staged.insert(place.to_string());
        }
    }

    /// Note a commit of the request in `place`.
    pub fn stored(&self, place: &str) {
        if let Some(held) = self.rights() {
            *held.stored.lock().entry(place.to_string()).or_default() += 1;
            let mut doubles = held.doubles.lock();
            if let Some(place) = doubles.staged.take(place) {
                doubles.stored.insert(place);
            }
        }
    }

    /// The last refusal of a commit, with what the request stored.
    pub(crate) fn refusal(&self) -> Option<String> {
        let held = self.rights()?;
        let refusal = held.refused.lock().clone()?;
        let stored: Vec<String> = held
            .stored
            .lock()
            .iter()
            .map(|(place, commits)| format!("{place} ({commits})"))
            .collect();
        if stored.is_empty() {
            return Some(refusal);
        }
        let doubles: Vec<String> = held.doubles.lock().stored.iter().cloned().collect();
        let warning = match doubles.is_empty() {
            true => String::new(),
            false => format!(
                ". Stored already, and would be stored twice by a new request: {}",
                doubles.join(", ")
            ),
        };
        Some(format!(
            "{refusal}. The request stored other steps, which stand (commits by place): {}{warning}",
            stored.join(", ")
        ))
    }
}

/// The answer to a write of unnamed work, with the place that asked in the log.
#[track_caller]
fn unnamed() -> Result<(), String> {
    let place = std::panic::Location::caller();
    tracing::error!(%place, "{WORK_UNNAMED}");
    #[cfg(any(test, feature = "test-support"))]
    panic!("{WORK_UNNAMED} (asked at {place})");
    #[cfg(not(any(test, feature = "test-support")))]
    Err(WORK_UNNAMED.to_string())
}

/// Whose work it is, as the log names it.
impl std::fmt::Debug for RightsAtCommit {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match &self.0 {
            Work::Unnamed => "unnamed",
            Work::Engine(name) => return write!(formatter, "engine: {name}"),
            Work::Front(name) => name,
            Work::Admitted | Work::Held(_) => "request",
            Work::Reading | Work::Turn(_) => "request that reads",
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Lost;

    impl CommitRights for Lost {
        fn still_stand(&self) -> Result<(), String> {
            Err("WRITE_CONFLICT: lost".to_string())
        }
    }

    // spec: MEDULLA-IDENTITY-R760.29
    #[test]
    fn a_refusal_in_the_middle_of_a_request_names_what_the_request_stored() {
        let rights = RightsAtCommit::held(Arc::new(Lost));
        assert_eq!(rights.refusal(), None);
        assert_eq!(rights.ask(), Err("WRITE_CONFLICT: lost".to_string()));
        assert_eq!(rights.refusal(), Some("WRITE_CONFLICT: lost".to_string()));
        for place in ["graph b", "graph a", "graph b"] {
            rights.stored(place);
        }
        assert_eq!(
            rights.refusal().unwrap(),
            "WRITE_CONFLICT: lost. The request stored other steps, which stand (commits by \
             place): graph a (1), graph b (2)"
        );
        // A write that did not commit is not named; one that did is.
        rights.doubles("time series");
        rights.doubles("SQL tables");
        rights.stored("SQL tables");
        rights.stored("SQL tables");
        assert_eq!(
            rights.refusal().unwrap(),
            "WRITE_CONFLICT: lost. The request stored other steps, which stand (commits by \
             place): SQL tables (2), graph a (1), graph b (2). Stored already, and would be \
             stored twice by a new request: SQL tables"
        );
    }
}
