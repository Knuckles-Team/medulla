//! medulla-vocab: Ontology modules and shapes for the data-platform, media, supply-chain and orchestration vocabularies.
//!
//! Layer L5 (MEDULLA-CONTRACT-R056.11); it may depend only
//! on crates of a lower level. Budget: 15,000 lines of Rust. Specs that land here: data-platform-vocabulary, media-and-personal-vocabulary, supply-chain-vocabulary, orchestration-vocabulary.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

// The generated workspace-hack crate unifies dependency features; this crate names nothing from it.
use medulla_workspace_hack as _;
