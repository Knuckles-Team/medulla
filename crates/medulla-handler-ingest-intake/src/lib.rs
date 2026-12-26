//! Layer: handlers.
//! medulla-handler-ingest-intake: What arrives at the server: queues, admission, blobs, media, sessions and source batches.
//! Budget: 15,000 lines of Rust.

/// / Moved from the facade (MEDULLA-CONTRACT-R056).
#[cfg(feature = "asr-whisper")]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod asr;
/// / Moved from the facade (MEDULLA-CONTRACT-R056).
#[cfg(feature = "blob")]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod blob;
/// MEDULLA-ORCH-VOCAB-R009.101.1: the harness session index admission.
pub mod harness_session;
/// / Chunked source drains: a chain of bounded page tasks over the one task queue
/// / (MEDULLA-INGEST-WORKER-R605.2).
pub mod ingest_drain;
/// / Served ingest queue entry: enqueue maps onto the served task queue with
/// / deterministic ids (MEDULLA-INGEST-WORKER-R001.4).
pub mod ingest_queue;
/// / Per-span embedding admission (MEDULLA-DECISION-ENGINE-R079.2, R079.3).
pub mod ingestion_admission;
/// / Moved from the facade (MEDULLA-CONTRACT-R056).
#[cfg(feature = "modality-serving")]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod modality;
/// / Moved from the facade (MEDULLA-CONTRACT-R056).
#[cfg(feature = "query")]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod source_batch;
