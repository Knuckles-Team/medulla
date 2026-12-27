//! The creation of a store file: it is written under another name and gets its own when its first
//! commit is on disk (MEDULLA-DURABLE-KERNEL-R006.13).

use std::path::{Path, PathBuf};

/// The steps of a creation, in their order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// The unfinished file holds a database without a table.
    Database,
    /// Every table is written and not committed.
    Tables,
    /// The commit is on disk.
    Committed,
    /// The file has the name of the store.
    Named,
}

/// The name a store file has until it is complete. No reader of a data directory takes it for a
/// store, and the next creation of the same store writes over it.
pub fn unfinished_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(".creating");
    PathBuf::from(name)
}

pub(crate) fn refuse_existing(path: &Path) -> Result<(), String> {
    if path.exists() {
        return Err("mutation store create target already exists".to_string());
    }
    Ok(())
}

pub(crate) fn name_finished(unfinished: &Path, path: &Path) -> Result<(), String> {
    std::fs::rename(unfinished, path)
        .and_then(|()| super::clean_marker::sync_parent(path))
        .map_err(|error| format!("the new store file could not get its name: {error}"))
}

#[cfg(any(test, feature = "test-support"))]
type StepHook = (PathBuf, Box<dyn Fn(Step) + Send>);

#[cfg(any(test, feature = "test-support"))]
static STEP_HOOK: std::sync::Mutex<Option<StepHook>> = std::sync::Mutex::new(None);

/// Run `hook` at every step of the creation of the store at `path`, so a test can end the process
/// there.
#[cfg(any(test, feature = "test-support"))]
pub fn hook_steps(path: &Path, hook: impl Fn(Step) + Send + 'static) {
    *STEP_HOOK.lock().expect("creation hook") = Some((path.to_path_buf(), Box::new(hook)));
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn reached(path: &Path, step: Step) {
    if let Some((hooked, hook)) = STEP_HOOK.lock().expect("creation hook").as_ref() {
        if hooked == path {
            hook(step);
        }
    }
}

#[cfg(not(any(test, feature = "test-support")))]
pub(crate) fn reached(_path: &Path, _step: Step) {}
