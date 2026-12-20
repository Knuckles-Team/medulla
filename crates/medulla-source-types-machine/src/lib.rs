//! medulla-source-types-machine: machine identity, ingester state machine,
//! source ingestion contracts and development-lifecycle machine records, split
//! from medulla-source-types.
//!
//! Layer L1d (MEDULLA-CONTRACT-R056.11); it may depend only on crates earlier in
//! `[types_split].chain`. Budget: 15,000 lines of Rust.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

// MEDULLA-INGEST-WORKER-R001.1/.2/.3/.7/.8 — ingest job envelope, lanes, partition key, retry.
#[allow(missing_docs)] // docs pending: moved module (doc-fill lane removes this)
pub mod ingest_job;
// MEDULLA-INGEST-WORKER-R003.7 — normalized documents and accepted/quarantined outcomes.
#[allow(missing_docs)] // docs pending: moved module (doc-fill lane removes this)
pub mod source_document;
// MEDULLA-INGEST-WORKER-R003.13 — source transcript threads and messages.
#[allow(missing_docs)] // docs pending: moved module (doc-fill lane removes this)
pub mod source_transcript;
// MEDULLA-CQ-XSRC-R006.1/R006.4 — the typed supply-chain impact report.
#[allow(missing_docs)] // docs pending: moved module (doc-fill lane removes this)
pub mod supply_chain_report;
// MEDULLA-SCM-R007 — path-scoped access grants of the source methods.
#[allow(missing_docs)] // docs pending: moved module (doc-fill lane removes this)
pub mod source_path_grant;
// MEDULLA-SDLC — the bisect request and answer over the gate verdicts of a chain.
#[allow(missing_docs)] // docs pending: moved module (doc-fill lane removes this)
pub mod source_bisect;
// MEDULLA-BUSINESS-OPS-R003.1: the owner digest as stored queries.
// MEDULLA-TYPED-PACKS-R806 — the served schema drift records and repair approval.
#[allow(missing_docs)] // docs pending: moved module (doc-fill lane removes this)
pub mod schema_drift_methods;
// MEDULLA-MEDIA-VOCAB-R001.101.1 — meeting transcript revisions and summary contracts. Pure serde.
#[allow(missing_docs)] // docs pending: moved module (doc-fill lane removes this)
pub mod meeting_transcript;
// MEDULLA-MACHINE — canonical machine identity, lifecycle machine, hosts file and inventory records.
#[allow(missing_docs)] // docs pending: moved module (doc-fill lane removes this)
pub mod machine;
// MEDULLA-SDLC-R030.5 — the task state machine (native raw-source ingestion contract).
#[allow(missing_docs)] // docs pending: moved module (doc-fill lane removes this)
pub mod source_ingestion;
