//! Layer: adapters.
//! Test harness: the name of the writes that a test makes itself.
//!
//! A store refuses a write that names neither its request nor the work of the engine
//! (MEDULLA-IDENTITY-R760.29). A test that writes to a store without a request does so under the
//! name `test`. A test binary opts in by depending on this crate (dev-dependency only) and naming
//! it once: `#[cfg(test)] use medulla_test_own_writes as _;`. `medulla-test-ambient-auth` does it
//! for the binaries that link that crate.
//!
//! The name holds on the thread of the test and outside of any task. A write whose task or thread
//! lost the scope of its request stays unnamed, and the test that meets it fails.

#[ctor::ctor(unsafe)]
fn name_the_writes_of_the_test_before_main() {
    medulla_semantic_index::unreadable::name_engine_tasks_by(the_test_itself);
}

fn the_test_itself() -> Option<String> {
    let thread = std::thread::current();
    let of_the_test = thread
        .name()
        .is_some_and(|name| name == "main" || name.contains("::"));
    (of_the_test && tokio::task::try_id().is_none()).then(|| "test".to_string())
}
