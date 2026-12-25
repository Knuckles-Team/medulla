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

/// The places whose writes a second request with the same content would store once more.
#[derive(Default)]
struct Doubles {
    staged: BTreeSet<String>,
    stored: BTreeSet<String>,
}

/// The question whether the rights of a request still stand, to be asked where its commit
/// starts, on whatever thread that is.
#[derive(Clone, Default)]
pub struct RightsAtCommit(Option<Arc<Held>>);

impl RightsAtCommit {
    pub(crate) fn held(rights: Arc<dyn CommitRights>) -> Self {
        Self(Some(Arc::new(Held {
            rights,
            settled: AtomicBool::new(false),
            refused: Mutex::default(),
            stored: Mutex::default(),
            doubles: Mutex::default(),
        })))
    }

    /// Whether the work runs for no request that was admitted on rights.
    pub fn is_empty(&self) -> bool {
        self.0.is_none()
    }

    /// Refuse the commit when the caller lost a right the request was admitted on.
    pub fn ask(&self) -> Result<(), String> {
        let Some(held) = &self.0 else {
            return Ok(());
        };
        if held.settled.load(Ordering::Acquire) {
            return Ok(());
        }
        held.rights.still_stand().inspect_err(|refusal| {
            *held.refused.lock() = Some(refusal.clone());
        })
    }

    /// Ask for the last time: the request ends its rights itself.
    pub(crate) fn settle(&self) -> Result<(), String> {
        self.ask()?;
        if let Some(held) = &self.0 {
            held.settled.store(true, Ordering::Release);
        }
        Ok(())
    }

    /// Note that the commit being made in `place` is not safe to repeat: nothing it writes has a
    /// key a second write would meet.
    pub(crate) fn doubles(&self, place: &str) {
        if let Some(held) = &self.0 {
            held.doubles.lock().staged.insert(place.to_string());
        }
    }

    /// Note a commit of the request in `place`.
    pub fn stored(&self, place: &str) {
        if let Some(held) = &self.0 {
            *held.stored.lock().entry(place.to_string()).or_default() += 1;
            let mut doubles = held.doubles.lock();
            if let Some(place) = doubles.staged.take(place) {
                doubles.stored.insert(place);
            }
        }
    }

    /// The last refusal of a commit, with what the request stored.
    pub(crate) fn refusal(&self) -> Option<String> {
        let held = self.0.as_ref()?;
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

impl std::fmt::Debug for RightsAtCommit {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("RightsAtCommit")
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
