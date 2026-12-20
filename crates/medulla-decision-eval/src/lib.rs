//! medulla-decision-eval: Decision evaluation: served proof suites, quality and relevance scoring, drift and nightly evaluation.
//!
//! Layer L6 (MEDULLA-CONTRACT-R056.11); it may depend only
//! on crates of a lower level. Budget: 15,000 lines of Rust. Specs that land here: decision-engine (evaluation and proof).

#![forbid(unsafe_code)]
#![deny(missing_docs)]

// The generated workspace-hack crate unifies dependency features; this crate names nothing from it.
use medulla_workspace_hack as _;
