//! The store files of this process that refuse every write since an I/O error
//! (MEDULLA-DURABLE-KERNEL-R884.1).
//!
//! The storage layer notes a file here at the failed write. The readiness report and the metrics
//! read the list, so no thread looks at the stores. A noted file stays for the life of the
//! process: only a new start opens it again with a recovery scan.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// The reason code of the readiness blocker, and the code of each refused write.
pub const STORAGE_FAULT_LATCHED: &str = "STORAGE_FAULT_LATCHED";

/// Unix milliseconds of the first fault, by the path of the store file.
static STORAGE_FAULTS: Mutex<BTreeMap<PathBuf, u64>> = Mutex::new(BTreeMap::new());

// Nothing panics while the lock is held, so a poisoned lock is a defect to show.
const STORAGE_FAULTS_POISONED: &str = "the list of storage faults is poisoned";

/// The file name of `path`, which is all that a report, a metric or a refusal shows of it.
pub fn store_file_name(path: &Path) -> String {
    path.file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned())
}

/// Note that the store file at `path` refuses every write from now on. The first note wins.
pub fn note_storage_fault(path: &Path) {
    let since = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis() as u64);
    STORAGE_FAULTS
        .lock()
        .expect(STORAGE_FAULTS_POISONED)
        .entry(path.to_path_buf())
        .or_insert(since);
}

/// What the database answers to a step after the one that met the fault. It names no store.
pub const LATER_FAULT: &str = "Previous I/O error occurred. Please close and re-open the database.";

/// The refusal of every write to the store file `name` after an I/O error, and of a read there that
/// waits for such a write.
pub fn closed_store_refusal(name: &str) -> String {
    format!(
        "{STORAGE_FAULT_LATCHED}: the store '{name}' refuses every write since an I/O error; repair \
         the storage, then start the engine again"
    )
}

/// The answer to a write whose commit to the store file `name` an I/O error ended. The outcome is
/// open: the database can fail after it wrote the new header.
pub fn ended_commit_refusal(name: &str) -> String {
    format!(
        "{STORAGE_FAULT_LATCHED}: an I/O error ended the commit to the store '{name}': it is not \
         known whether this write is kept until the engine starts again; read before you send it \
         again. Every later write is refused"
    )
}

/// The refusal of a request whose nonce a faulted store could not take: the request itself did
/// not begin, so nothing of it is open.
pub fn unrecorded_request_refusal(error: &str) -> Option<String> {
    let told = storage_fault_in(error)?;
    let ended = storage_faults()
        .into_iter()
        .find(|(name, _)| told == ended_commit_refusal(name));
    Some(ended.map_or(told, |(name, _)| closed_store_refusal(&name)))
}

/// The refusal of a faulted store inside `text`, the error of a step that met the fault, or of a
/// later one, a read too. Each step hands on the text of the storage error.
pub fn storage_fault_in(text: &str) -> Option<String> {
    const CAUSE: &str = "I/O error: ";
    let refusal = text
        .match_indices(CAUSE)
        .map(|(at, _)| &text[at + CAUSE.len()..])
        .find(|cause| {
            cause
                .strip_prefix(STORAGE_FAULT_LATCHED)
                .is_some_and(|rest| rest.starts_with(": "))
        });
    let faults = storage_faults();
    // The words of the store itself, wherever a step that hands them on puts its own.
    if let Some(told) = faults
        .iter()
        .flat_map(|(name, _)| [closed_store_refusal(name), ended_commit_refusal(name)])
        .find(|told| text.contains(told.as_str()))
    {
        return Some(told);
    }
    if refusal.is_none() && !text.contains(LATER_FAULT) {
        return None;
    }
    // Without a fault it is the text of a request, which an error may repeat.
    let (first, _) = faults.first()?;
    Some(refusal.map_or_else(
        || {
            let stores = if faults.len() == 1 {
                format!("the store '{first}'")
            } else {
                "a store".to_string()
            };
            format!(
                "{STORAGE_FAULT_LATCHED}: {stores} can not be read or written since an I/O error; \
                 repair the storage, then start the engine again"
            )
        },
        str::to_string,
    ))
}

/// The refusal of work whose read of a stored row failed with `reason`. A store that an I/O error
/// closed says so: such a read does not pass when it is tried again.
pub fn unread_row_refusal(reason: &str) -> String {
    storage_fault_in(reason).unwrap_or_else(|| {
        crate::contract::ServerErrorCode::DurableReadUnavailable
            .as_str()
            .to_string()
    })
}

/// The file name of each noted store, and the Unix milliseconds of its first fault.
pub fn storage_faults() -> Vec<(String, u64)> {
    STORAGE_FAULTS
        .lock()
        .expect(STORAGE_FAULTS_POISONED)
        .iter()
        .map(|(path, since)| (store_file_name(path), *since))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: MEDULLA-DURABLE-KERNEL-R884.1
    #[test]
    fn a_store_is_listed_once_by_its_file_name() {
        let path = Path::new("/data/persist/listed-once.redb");
        note_storage_fault(path);
        let since = |faults: Vec<(String, u64)>| {
            let mut found = faults.into_iter().filter(|(n, _)| n == "listed-once.redb");
            let first = found.next().expect("the store is listed").1;
            assert_eq!(found.next(), None);
            first
        };
        let first = since(storage_faults());
        assert!(first > 0);
        note_storage_fault(path);
        assert_eq!(since(storage_faults()), first);

        // Every later step names the code too, and a text of a request does not.
        let told = storage_fault_in(&format!("open the table: {LATER_FAULT}")).unwrap();
        assert!(told.starts_with("STORAGE_FAULT_LATCHED: "), "{told}");
        assert_eq!(storage_fault_in("STORAGE_FAULT_LATCHED: a title"), None);

        // The words of the store itself are known behind those of any step, for a listed store.
        let closed = closed_store_refusal("listed-once.redb");
        let step = format!("graph '__commons__': {closed}");
        assert_eq!(unread_row_refusal(&step), closed);
        assert_eq!(storage_fault_in(&closed_store_refusal("other.redb")), None);

        // A write keeps the words for its open outcome. A request whose nonce met the fault did
        // not begin, so it hears of the closed store.
        let ended = ended_commit_refusal("listed-once.redb");
        assert_eq!(
            storage_fault_in(&format!("commit: {ended}")),
            Some(ended.clone())
        );
        assert_eq!(unrecorded_request_refusal(&ended), Some(closed));
        assert_eq!(unrecorded_request_refusal("nonce already used"), None);

        // So does work that only read a row there; a read that may pass later has its own code.
        let told = unread_row_refusal(&format!("graph 'g': {LATER_FAULT}"));
        assert!(told.starts_with("STORAGE_FAULT_LATCHED: "), "{told}");
        assert_eq!(
            unread_row_refusal("graph 'g': writer gone"),
            "DURABLE_READ_UNAVAILABLE"
        );
    }
}
