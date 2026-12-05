//! Fragments and the reader registry (MEDULLA-INGEST-WORKER-R700.1).
//!
//! A fragment is a [`ChunkSpan`] plus a modality: the text one reader pulled out
//! of a source, with the position it came from. `ChunkSpan` is the only span
//! type. Readers register by media type; the registry reads a source by the
//! media type its caller names.

use std::collections::BTreeMap;
use std::sync::Arc;

use medulla_modality::artifact::{EvidenceAddress, ModalityKind};
pub use medulla_source_types_machine::source_document::VisualUnit;
pub use medulla_source_types_machine::source_document::{visual_unit_id, VisualKind, VisualRegion};
use medulla_types_contract::contract::Digest256;
use serde::{Deserialize, Serialize};

use crate::processing::ChunkSpan;

/// Stable code of a span refused at construction.
pub const FRAGMENT_SPAN_INVALID: &str = "FRAGMENT_SPAN_INVALID";
/// Stable code of a media type no reader is registered for.
pub const READER_UNSUPPORTED_MEDIA_TYPE: &str = "READER_UNSUPPORTED_MEDIA_TYPE";
/// Stable code of a second reader for a media type that already has one.
pub const READER_DUPLICATE_MEDIA_TYPE: &str = "READER_DUPLICATE_MEDIA_TYPE";

/// The media types the registry is built for. The Office Open XML wordprocessing,
/// presentation and spreadsheet types, EPUB, plain text and Markdown are part of the set.
pub const SUPPORTED_MEDIA_TYPES: &[&str] = &[
    "application/pdf",
    "message/rfc822",
    "text/html",
    "text/csv",
    "text/tab-separated-values",
    "text/vtt",
    "application/x-subrip",
    "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
    "application/vnd.openxmlformats-officedocument.presentationml.presentation",
    "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
    "application/epub+zip",
    "text/plain",
    "text/markdown",
];

/// A refusal from fragment construction or the reader registry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReaderError {
    /// The stable code: one of the constants of this module, or a reader's own.
    pub code: &'static str,
    /// What was refused.
    pub detail: String,
}

impl std::fmt::Display for ReaderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.detail)
    }
}

impl std::error::Error for ReaderError {}

fn span_invalid(detail: impl Into<String>) -> ReaderError {
    ReaderError {
        code: FRAGMENT_SPAN_INVALID,
        detail: detail.into(),
    }
}

/// What a caption describes (MEDULLA-INGEST-WORKER-R920.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CaptionTarget {
    /// The table with this 1-based number.
    Table(u32),
    /// The figure with this 1-based number.
    Figure(u32),
}

/// The structural block a fragment holds (MEDULLA-INGEST-WORKER-R920.1). The closed
/// set the structure-aware splitter reads, so it needs no format rule.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum BlockKind {
    /// A heading of level 1 to 6.
    Heading { level: u8 },
    /// Running text.
    #[default]
    Paragraph,
    /// One list item, at `depth` 0 to 8, with its 1-based number in an ordered list.
    ListItem { depth: u8, ordinal: Option<u32> },
    /// One row of the 1-based `table`; `row` counts from 0.
    TableRow { table: u32, row: u32, header: bool },
    /// The caption of a table or a figure.
    Caption { target: CaptionTarget },
    /// A reference to the 1-based `figure`.
    FigureRef { figure: u32 },
    /// A code block.
    Code,
}

impl BlockKind {
    /// Whether the kind stays inside its bounds: a heading level of 1 to 6 and a
    /// list depth of 0 to 8.
    pub fn is_valid(&self) -> bool {
        match self {
            BlockKind::Heading { level } => (1..=6).contains(level),
            BlockKind::ListItem { depth, .. } => *depth <= 8,
            _ => true,
        }
    }
}

/// One piece of text a reader extracted, with where it came from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Fragment {
    /// SHA-256 of the source bytes the fragment was read from.
    pub source: Digest256,
    /// Where the fragment sits in the extracted text.
    pub span: ChunkSpan,
    /// The fragment text.
    pub text: String,
    /// What kind of content the fragment holds.
    pub modality: ModalityKind,
    /// The 1-based page of a paged source; `None` for an unpaged one.
    pub page: Option<u32>,
    /// The structural block the fragment holds.
    pub block: BlockKind,
}

#[derive(Deserialize)]
struct FragmentWire {
    source: Digest256,
    span: ChunkSpan,
    text: String,
    modality: ModalityKind,
    #[serde(default)]
    page: Option<u32>,
    #[serde(default)]
    block: BlockKind,
}

impl<'de> Deserialize<'de> for Fragment {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let wire = FragmentWire::deserialize(deserializer)?;
        let fragment = Fragment::new(wire.source, wire.span, wire.text, wire.modality)
            .and_then(|fragment| fragment.with_block(wire.block))
            .map_err(serde::de::Error::custom)?;
        match wire.page {
            Some(0) => Err(serde::de::Error::custom(span_invalid(
                "page numbers start at 1",
            ))),
            page => Ok(Fragment { page, ..fragment }),
        }
    }
}

impl Fragment {
    /// A fragment, or `FRAGMENT_SPAN_INVALID` when the span's end is not after
    /// its start, or when the span's character length exceeds its byte length.
    pub fn new(
        source: Digest256,
        span: ChunkSpan,
        text: String,
        modality: ModalityKind,
    ) -> Result<Self, ReaderError> {
        if span.end_byte <= span.start_byte {
            return Err(span_invalid(format!(
                "byte span {}..{} must end after it starts",
                span.start_byte, span.end_byte
            )));
        }
        if span.end_char <= span.start_char {
            return Err(span_invalid(format!(
                "char span {}..{} must end after it starts",
                span.start_char, span.end_char
            )));
        }
        if span.end_char - span.start_char > span.end_byte - span.start_byte {
            return Err(span_invalid(
                "a span cannot hold more characters than bytes",
            ));
        }
        Ok(Self {
            source,
            span,
            text,
            modality,
            page: None,
            block: BlockKind::default(),
        })
    }

    /// Mark the fragment with `block`, or `FRAGMENT_SPAN_INVALID` when a heading
    /// level or list depth is out of range.
    pub fn with_block(mut self, block: BlockKind) -> Result<Self, ReaderError> {
        if !block.is_valid() {
            return Err(span_invalid(format!("block {block:?} is out of range")));
        }
        self.block = block;
        Ok(self)
    }

    /// Place the fragment on `page` (1-based) of a source with `page_count`
    /// pages, or `FRAGMENT_SPAN_INVALID` when the page lies outside it.
    pub fn on_page(mut self, page: u32, page_count: u32) -> Result<Self, ReaderError> {
        if page == 0 || page > page_count {
            return Err(span_invalid(format!(
                "page {page} is outside a document of {page_count} pages"
            )));
        }
        self.page = Some(page);
        Ok(self)
    }
}

/// The `PageRegion` address of a unit's region (MEDULLA-INGEST-WORKER-R922.1).
pub fn region_address(unit: &VisualUnit) -> Option<EvidenceAddress> {
    unit.region.map(|region| EvidenceAddress::PageRegion {
        page: region.page,
        x: region.x,
        y: region.y,
        width: region.width,
        height: region.height,
    })
}

/// What a reader reads from one source: the text fragments and the visual units.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ReadDocument {
    pub fragments: Vec<Fragment>,
    pub visual_units: Vec<VisualUnit>,
}

/// Reads one family of media types into fragments.
pub trait Reader: Send + Sync {
    /// The media types this reader reads, lowercase and without parameters.
    fn media_types(&self) -> &'static [&'static str];

    /// Read `bytes` into fragments in source order. `source` is the digest of
    /// `bytes`; every fragment carries it.
    fn read(&self, source: Digest256, bytes: &[u8]) -> Result<Vec<Fragment>, ReaderError>;

    /// Read `bytes` into fragments and the visual units that carry no text. The default
    /// reads the fragments with [`Reader::read`] and lists no unit.
    fn read_document(&self, source: Digest256, bytes: &[u8]) -> Result<ReadDocument, ReaderError> {
        Ok(ReadDocument {
            fragments: self.read(source, bytes)?,
            visual_units: Vec::new(),
        })
    }
}

/// Readers keyed by media type.
#[derive(Default)]
pub struct ReaderRegistry {
    readers: BTreeMap<String, Arc<dyn Reader>>,
}

/// The media type without parameters, lowercased: `Text/HTML; charset=utf-8`
/// becomes `text/html`.
pub fn normalize_media_type(media_type: &str) -> String {
    media_type
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase()
}

impl ReaderRegistry {
    /// An empty registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// Register `reader` for each of its media types. A media type that already
    /// has a reader is refused with `READER_DUPLICATE_MEDIA_TYPE` and nothing is
    /// registered.
    pub fn register(&mut self, reader: Arc<dyn Reader>) -> Result<(), ReaderError> {
        let types = reader.media_types();
        if let Some(taken) = types.iter().find(|t| self.readers.contains_key(**t)) {
            return Err(ReaderError {
                code: READER_DUPLICATE_MEDIA_TYPE,
                detail: format!("a reader is already registered for '{taken}'"),
            });
        }
        for media_type in types {
            self.readers
                .insert((*media_type).to_string(), Arc::clone(&reader));
        }
        Ok(())
    }

    /// The registered media types, sorted.
    pub fn media_types(&self) -> Vec<&str> {
        self.readers.keys().map(String::as_str).collect()
    }

    /// The reader for `media_type`, if one is registered.
    pub fn get(&self, media_type: &str) -> Option<&Arc<dyn Reader>> {
        self.readers.get(&normalize_media_type(media_type))
    }

    fn reader_for(&self, media_type: &str) -> Result<&Arc<dyn Reader>, ReaderError> {
        self.get(media_type).ok_or_else(|| ReaderError {
            code: READER_UNSUPPORTED_MEDIA_TYPE,
            detail: format!(
                "no reader is registered for '{}'",
                normalize_media_type(media_type)
            ),
        })
    }

    /// Read `bytes` with the reader for `media_type`, or refuse with
    /// `READER_UNSUPPORTED_MEDIA_TYPE`.
    pub fn read(&self, media_type: &str, bytes: &[u8]) -> Result<Vec<Fragment>, ReaderError> {
        self.reader_for(media_type)?
            .read(Digest256::sha256(bytes), bytes)
    }

    /// As [`ReaderRegistry::read`], with the visual units of the source as well
    /// (MEDULLA-INGEST-WORKER-R922.1).
    pub fn read_document(
        &self,
        media_type: &str,
        bytes: &[u8],
    ) -> Result<ReadDocument, ReaderError> {
        self.reader_for(media_type)?
            .read_document(Digest256::sha256(bytes), bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use medulla_source_types_machine::source_ingestion::batch_kind::{
        Derivation, DerivedFragment, DerivedFragmentBatch, ModelProvenance,
    };

    // spec: MEDULLA-INGEST-WORKER-R922.1
    #[test]
    fn visual_units_and_derived_fragments_round_trip() {
        let file = Digest256::sha256(b"file");
        let unit = VisualUnit {
            unit_id: visual_unit_id(file, Some(2), 1),
            page: Some(2),
            kind: VisualKind::Figure,
            region: None,
            caption: Some("Figure 1: Growth".into()),
            media_part: Some("word/media/image1.png".into()),
        };
        assert!(unit.unit_id.starts_with(&file.to_hex()[..16]));
        assert!(unit.unit_id.ends_with(":2:1"));
        let json = serde_json::to_string(&unit).expect("encode");
        assert_eq!(
            serde_json::from_str::<VisualUnit>(&json).expect("decode"),
            unit
        );
        let item = |confidence: f64, model_id: &str, text: &str| DerivedFragment {
            unit_id: unit.unit_id.clone(),
            text: text.into(),
            derivation: Derivation::Ocr,
            model: ModelProvenance {
                model_id: model_id.into(),
                model_revision: "r1".into(),
                prompt_digest: None,
            },
            confidence,
        };
        let batch = |items| DerivedFragmentBatch {
            document_id: "doc".into(),
            file_sha256: file.to_hex(),
            items,
        };
        let good = batch(vec![item(0.9, "ocr-1", "Revenue grew")]);
        let json = serde_json::to_string(&good).expect("encode");
        let back: DerivedFragmentBatch = serde_json::from_str(&json).expect("decode");
        assert_eq!(back, good);
        back.validate().expect("valid");
        let refused = |batch: DerivedFragmentBatch| batch.validate().expect_err("refused");
        assert!(refused(batch(vec![])).starts_with("INVALID_ARGUMENT"));
        assert!(refused(batch(vec![item(1.5, "ocr-1", "x")])).starts_with("INVALID_ARGUMENT"));
        assert!(refused(batch(vec![item(0.5, "ocr-1", "")])).starts_with("INVALID_ARGUMENT"));
        assert!(refused(batch(vec![item(0.5, " ", "x")])).starts_with("DERIVED_PROVENANCE_MISSING"));
        // The default `read_document` lists no unit.
        let registry = crate::readers::text_registry(
            crate::readers::ReaderLimits::new(1 << 20, 1).expect("limits"),
        )
        .expect("registry");
        let read = registry
            .read_document("text/plain", b"hello")
            .expect("read");
        assert_eq!(read.fragments.len(), 1);
        assert!(read.visual_units.is_empty());
    }

    fn span(start: usize, end: usize) -> ChunkSpan {
        ChunkSpan {
            ordinal: 0,
            heading_path: vec!["Intro".into()],
            start_byte: start,
            end_byte: end,
            start_char: start,
            end_char: end,
        }
    }

    struct Lines;
    impl Reader for Lines {
        fn media_types(&self) -> &'static [&'static str] {
            &["text/csv", "text/tab-separated-values"]
        }
        fn read(&self, source: Digest256, bytes: &[u8]) -> Result<Vec<Fragment>, ReaderError> {
            let text = String::from_utf8_lossy(bytes).to_string();
            Ok(vec![Fragment::new(
                source,
                span(0, text.len()),
                text,
                ModalityKind::Table,
            )?])
        }
    }

    // spec: MEDULLA-INGEST-WORKER-R700.1
    #[test]
    fn golden_fragment_round_trips_and_rejects_bad_spans() {
        let source = Digest256::sha256(b"a,b\n1,2\n");
        let fragment = Fragment::new(source, span(0, 8), "a,b\n1,2\n".into(), ModalityKind::Table)
            .unwrap()
            .on_page(2, 3)
            .unwrap();
        let json = serde_json::to_string(&fragment).unwrap();
        assert_eq!(serde_json::from_str::<Fragment>(&json).unwrap(), fragment);

        // End not after start, in bytes and in characters.
        for bad in [span(4, 4), span(5, 4)] {
            let err = Fragment::new(source, bad, "x".into(), ModalityKind::Document).unwrap_err();
            assert_eq!(err.code, "FRAGMENT_SPAN_INVALID");
        }
        let mut chars = span(0, 4);
        chars.end_char = 0;
        assert!(Fragment::new(source, chars, "x".into(), ModalityKind::Document).is_err());
        let mut wide = span(0, 4);
        wide.end_char = 9;
        assert!(Fragment::new(source, wide, "x".into(), ModalityKind::Document).is_err());

        // A page outside the document.
        let ok = Fragment::new(source, span(0, 4), "x".into(), ModalityKind::Document).unwrap();
        assert_eq!(
            ok.clone().on_page(0, 3).unwrap_err().code,
            "FRAGMENT_SPAN_INVALID"
        );
        assert_eq!(
            ok.clone().on_page(4, 3).unwrap_err().code,
            "FRAGMENT_SPAN_INVALID"
        );
        assert_eq!(ok.on_page(3, 3).unwrap().page, Some(3));

        // A bad span is refused when read back, too.
        let bad_json = json.replace("\"end_byte\":8", "\"end_byte\":0");
        assert!(serde_json::from_str::<Fragment>(&bad_json).is_err());

        // The registry is keyed by normalized media type, refuses duplicates and unknowns.
        let mut registry = ReaderRegistry::new();
        registry.register(Arc::new(Lines)).unwrap();
        assert_eq!(
            registry.media_types(),
            vec!["text/csv", "text/tab-separated-values"]
        );
        let read = registry.read("Text/CSV; charset=utf-8", b"a,b\n").unwrap();
        assert_eq!(read.len(), 1);
        assert_eq!(read[0].source, Digest256::sha256(b"a,b\n"));
        assert_eq!(
            registry.register(Arc::new(Lines)).unwrap_err().code,
            "READER_DUPLICATE_MEDIA_TYPE"
        );
        assert_eq!(
            registry.read("application/pdf", b"%PDF").unwrap_err().code,
            "READER_UNSUPPORTED_MEDIA_TYPE"
        );
        assert!(SUPPORTED_MEDIA_TYPES.contains(&"application/pdf"));
        assert_eq!(SUPPORTED_MEDIA_TYPES.len(), 13);
    }
}
