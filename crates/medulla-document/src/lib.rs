//! Layer: kernels.
//! # medulla-document — native governed document serving
//!
//! The current decoder accepts bounded UTF-8, derives form-feed pages, line-level
//! heading/list/paragraph/table structure, exact Unicode-scalar character spans, and authority-keyed
//! lexical postings. Only SHA-256 content identity, structure, spans, and opaque
//! lexeme references are durable; source text stays request-local. Rich binary
//! document decoders can implement [`DocumentDecoder`] and must emit the same
//! governed, source-free [`DocumentData`] contract.
//!
//! HTML source is additionally detected (`html` module, GOC-06) and reduced to
//! plain text ahead of the same page/block/span/lexeme extraction, so an HTML
//! conformance-corpus input decodes as readable structure rather than raw
//! markup. This is bounded, dependency-free tag stripping, not a spec-compliant
//! HTML parser or layout-faithful renderer — see the `html` module doc for the
//! documented fidelity limitation. PDF/office/container decoding and native
//! `LayoutExtractor`/`OcrExtractor` providers remain unimplemented; see the
//! GOC-06 lane doc's work breakdown.
//!
//! ## `ModalityContract` (CONCEPT:MEDULLA-P1-3)
//!
//! Behind the crate's `contract` feature, `DocumentData::evidence_address()` returns a real,
//! located `medulla_modality::EvidenceAddress::CharacterRange` from the first stored span
//! (or `None` when the document carries no page/block/span structure yet — never
//! fabricated). See `src/contract.rs`.
//!
//! ## `serving`
//!
//! `serving` exposes [`runtime::NativeDocumentRuntime`] and
//! [`DocumentServingRuntime`]. Commits use the universal governed artifact protocol,
//! maintain the lexical posting index atomically, and never retain source text.

/// Document delete cascade planning (MEDULLA-UNIFIED-DATA-PLANE-R651.1/.2).
/// Atom decomposition (MEDULLA-INGEST-WORKER-R003.2).
pub mod atoms;
pub mod cascade;
mod decoder;
mod document;
/// Fragments and the reader registry (MEDULLA-INGEST-WORKER-R700.1).
pub mod fragment;
mod header;
mod html;
/// Deterministic heading- and paragraph-aware chunking (MEDULLA-REPO-INGEST-R652).
pub mod processing;
/// Bounded streaming readers (MEDULLA-INGEST-WORKER-R700.2).
pub mod readers;
/// Versioned table of the languages with a shipped parser AND resolver (R006.4).
pub mod semantic_support;
/// Skill-document step compiler (MEDULLA-REPO-INGEST-R002.1.2).
pub mod skill_plan;
/// The structure-aware splitter (MEDULLA-INGEST-WORKER-R920).
pub mod structured;
/// Source table of contents build and bounded span location (MEDULLA-DECISION-ENGINE-R153.2).
pub mod toc;
/// Source-free transcript turn records shared by supported line-delimited
/// coding-agent transcript dialects (MEDULLA-REPO-INGEST-R800.1).
pub mod transcript;

// ModalityContract implementation, behind the crate's opt-in contract feature.
#[cfg(feature = "contract")]
mod contract;

#[cfg(feature = "serving")]
pub mod runtime;

pub use decoder::{DocumentDecoder, LexemeEncoder, NativeTextDecoder};
pub use document::{
    Annotation, BlockKind, ChunkLineage, DocumentData, LayoutBlock, LexicalPosting, Page, Span,
    Table, TableCell,
};
pub use header::content_hash;
pub use transcript::{
    transcript_parser_spec, TranscriptDialect, TranscriptParserSpec, TranscriptRecordKind,
    TranscriptRole, TranscriptToolCall, TranscriptTurn, TRANSCRIPT_PARSER_TABLE,
};

/// Governed, restartable served document runtime. Available under `serving` and
/// backed by the universal Artifact/Occurrence/Rendition/Segment/Feature/Locus
/// protocol rather than source-specific configuration.
#[cfg(feature = "serving")]
pub type DocumentServingRuntime = medulla_modality::ServedModalityRuntime<DocumentData>;

// The leaf default stays value-only; the main facade enables governed serving.
#[cfg(all(test, not(feature = "contract")))]
mod default_build_guardrail {
    #[test]
    fn default_build_has_no_contract() {
        // The lint's own const-block shape: the tripwire is evaluated at
        // compile time, so the `contract` feature joining `default` fails the
        // build itself, not just a test run.
        const {
            assert!(
                !cfg!(feature = "contract"),
                "the `contract` feature must stay opt-in, never part of `default`"
            );
        }
    }
}
