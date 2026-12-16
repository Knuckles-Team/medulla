//! Format readers: PDF, Office Open XML, spreadsheet, email, ePUB, plain text and
//! Markdown (MEDULLA-INGEST-WORKER-R700.7 to R700.12, R920.3).

use std::path::PathBuf;

#[cfg(all(feature = "reader-pdf", feature = "reader-ooxml"))]
use medulla_document::fragment::ReadDocument;
use medulla_document::fragment::{BlockKind, CaptionTarget, Fragment};
// The visual-unit assertions live in the pdf+docx test at the foot of this file, and
// the encrypted-refusal assertions live in one module per reader format. Each gate
// mirrors the features of the tests that use the item — a mismatch fails the build
// under that feature, loudly, in both directions.
#[cfg(any(
    feature = "reader-pdf",
    feature = "reader-ooxml",
    feature = "reader-spreadsheet",
    feature = "reader-email",
    feature = "reader-epub"
))]
use medulla_document::readers::READER_ENCRYPTED;
use medulla_document::readers::{text_registry, ReaderLimits, READER_CORRUPT, READER_TOO_LARGE};
#[cfg(all(feature = "reader-pdf", feature = "reader-ooxml"))]
use medulla_source_types_machine::source_document::{visual_unit_id, VisualKind};

fn fixture(name: &str) -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/readers")
        .join(name);
    std::fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

fn limits() -> ReaderLimits {
    ReaderLimits::new(64 << 20, 4).expect("limits")
}

fn read(media_type: &str, bytes: &[u8]) -> Result<Vec<Fragment>, &'static str> {
    text_registry(limits())
        .expect("registry")
        .read(media_type, bytes)
        .map_err(|error| error.code)
}

#[cfg(all(feature = "reader-pdf", feature = "reader-ooxml"))]
fn read_document(media_type: &str, bytes: &[u8]) -> ReadDocument {
    text_registry(limits())
        .expect("registry")
        .read_document(media_type, bytes)
        .expect("read_document")
}

fn sha256(bytes: &[u8]) -> String {
    medulla_types_contract::contract::Digest256::sha256(bytes).to_hex()
}

/// The fixture `name`, after checking it is the committed file with `sha`.
fn pinned(name: &str, sha: &str) -> Vec<u8> {
    let bytes = fixture(name);
    assert_eq!(sha256(&bytes), sha, "{name} is not the committed fixture");
    bytes
}

/// `(text, start_byte, end_byte, page)` of each fragment.
#[cfg(any(
    feature = "reader-pdf",
    feature = "reader-ooxml",
    feature = "reader-spreadsheet",
    feature = "reader-email"
))]
fn shape(fragments: &[Fragment]) -> Vec<(&str, usize, usize, Option<u32>)> {
    fragments
        .iter()
        .map(|f| (f.text.as_str(), f.span.start_byte, f.span.end_byte, f.page))
        .collect()
}

#[cfg(feature = "reader-pdf")]
mod pdf {
    use super::*;
    const PDF: &str = "application/pdf";

    // spec: MEDULLA-INGEST-WORKER-R700.7
    #[test]
    fn pdf_pages_become_paged_fragments() {
        let fragments = read(PDF, &fixture("sample.pdf")).expect("read");
        assert_eq!(
            shape(&fragments),
            vec![
                ("Quarterly report", 0, 16, Some(1)),
                ("Appendix table", 17, 31, Some(2))
            ]
        );
        assert_eq!(fragments[1].span.start_char, 17);
        assert_eq!(fragments[1].span.end_char, 31);
        assert_eq!(fragments[1].span.ordinal, 1);
    }

    // spec: MEDULLA-INGEST-WORKER-R700.7
    #[test]
    fn pdf_truncated_to_100_bytes_is_corrupt() {
        let bytes = fixture("sample.pdf");
        assert_eq!(read(PDF, &bytes[..100]).unwrap_err(), READER_CORRUPT);
    }

    // spec: MEDULLA-INGEST-WORKER-R700.7
    #[test]
    fn encrypted_pdf_is_refused() {
        assert_eq!(
            read(PDF, &fixture("encrypted.pdf")).unwrap_err(),
            READER_ENCRYPTED
        );
    }

    // spec: MEDULLA-INGEST-WORKER-R700.7
    #[test]
    fn pdf_over_the_limit_is_too_large() {
        let registry = text_registry(ReaderLimits::new(100, 1).expect("limits")).expect("registry");
        let error = registry.read(PDF, &fixture("sample.pdf")).unwrap_err();
        assert_eq!(error.code, READER_TOO_LARGE);
    }
}

#[cfg(feature = "reader-ooxml")]
mod ooxml {
    use super::*;
    use std::io::Write;

    const DOCX: &str = "application/vnd.openxmlformats-officedocument.wordprocessingml.document";
    const PPTX: &str = "application/vnd.openxmlformats-officedocument.presentationml.presentation";

    // spec: MEDULLA-INGEST-WORKER-R700.8
    #[test]
    fn docx_paragraphs_become_fragments() {
        let fragments = read(DOCX, &fixture("sample.docx")).expect("read");
        assert_eq!(
            shape(&fragments),
            vec![
                ("Engine readers", 0, 14, None),
                ("Every fragment carries a span.", 15, 45, None),
                ("Fish & chips", 46, 58, None)
            ]
        );
    }

    // spec: MEDULLA-INGEST-WORKER-R700.8
    #[test]
    fn pptx_slides_become_paged_fragments() {
        let fragments = read(PPTX, &fixture("sample.pptx")).expect("read");
        assert_eq!(
            shape(&fragments),
            vec![
                ("Roadmap", 0, 7, Some(1)),
                ("Readers ship in Q4", 8, 26, Some(1)),
                ("Risks", 27, 32, Some(2))
            ]
        );
    }

    // spec: MEDULLA-INGEST-WORKER-R700.8
    #[test]
    fn encrypted_docx_is_refused() {
        let bytes = fixture("encrypted.docx");
        assert_eq!(read(DOCX, &bytes).unwrap_err(), READER_ENCRYPTED);
        assert_eq!(read(PPTX, &bytes).unwrap_err(), READER_ENCRYPTED);
    }

    // spec: MEDULLA-INGEST-WORKER-R700.8
    #[test]
    fn ooxml_not_a_zip_is_corrupt() {
        assert_eq!(read(DOCX, b"not a zip").unwrap_err(), READER_CORRUPT);
        assert_eq!(read(PPTX, b"not a zip").unwrap_err(), READER_CORRUPT);
    }

    // spec: MEDULLA-INGEST-WORKER-R700.8
    #[test]
    fn ooxml_part_bomb_is_too_large() {
        let mut buffer = std::io::Cursor::new(Vec::new());
        {
            let mut writer = zip::ZipWriter::new(&mut buffer);
            writer
                .start_file(
                    "word/document.xml",
                    zip::write::SimpleFileOptions::default()
                        .compression_method(zip::CompressionMethod::Deflated),
                )
                .expect("start");
            let paragraph = "<w:p><w:r><w:t>aaaaaaaaaaaaaaaa</w:t></w:r></w:p>";
            let body = format!(
                "<w:document><w:body>{}</w:body></w:document>",
                paragraph.repeat(200)
            );
            writer.write_all(body.as_bytes()).expect("write");
            writer.finish().expect("finish");
        }
        let bytes = buffer.into_inner();
        assert!(bytes.len() < 1024, "the archive stays under the limit");
        let registry =
            text_registry(ReaderLimits::new(1024, 1).expect("limits")).expect("registry");
        let error = registry.read(DOCX, &bytes).unwrap_err();
        assert_eq!(error.code, READER_TOO_LARGE);
    }
}

#[cfg(feature = "reader-spreadsheet")]
mod spreadsheet {
    use super::*;
    const XLSX: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet";

    // spec: MEDULLA-INGEST-WORKER-R700.9
    #[test]
    fn xlsx_rows_become_cell_range_fragments() {
        let fragments = read(XLSX, &fixture("sample.xlsx")).expect("read");
        assert_eq!(
            shape(&fragments),
            vec![
                ("region\tamount", 0, 13, None),
                ("north\t120", 14, 23, None),
                ("south\t75.5", 24, 34, None),
                ("checked", 35, 42, None)
            ]
        );
        let paths: Vec<&[String]> = fragments
            .iter()
            .map(|f| f.span.heading_path.as_slice())
            .collect();
        assert_eq!(paths[0], ["Revenue".to_string(), "A1:B1".to_string()]);
        assert_eq!(paths[2], ["Revenue".to_string(), "A3:B3".to_string()]);
        assert_eq!(paths[3], ["Notes".to_string(), "A1:A1".to_string()]);
    }

    // spec: MEDULLA-INGEST-WORKER-R700.9
    #[test]
    fn encrypted_xlsx_is_refused() {
        assert_eq!(
            read(XLSX, &fixture("encrypted.xlsx")).unwrap_err(),
            READER_ENCRYPTED
        );
    }

    // spec: MEDULLA-INGEST-WORKER-R700.9
    #[test]
    fn xlsx_not_a_zip_is_corrupt() {
        assert_eq!(read(XLSX, b"not a zip").unwrap_err(), READER_CORRUPT);
    }
}

#[cfg(feature = "reader-email")]
mod email {
    use super::*;
    const EML: &str = "message/rfc822";

    // spec: MEDULLA-INGEST-WORKER-R700.10
    #[test]
    fn eml_subject_and_body_become_fragments() {
        let fragments = read(EML, &fixture("sample.eml")).expect("read");
        assert_eq!(
            shape(&fragments),
            vec![
                ("Subject: Reader fixture", 0, 23, None),
                (
                    "The readers ship together.\nEvery fragment keeps its span.",
                    24,
                    81,
                    None
                )
            ]
        );
    }

    // spec: MEDULLA-INGEST-WORKER-R700.10
    #[test]
    fn encrypted_eml_is_refused() {
        assert_eq!(
            read(EML, &fixture("encrypted.eml")).unwrap_err(),
            READER_ENCRYPTED
        );
    }

    // spec: MEDULLA-INGEST-WORKER-R700.10
    #[test]
    fn eml_without_headers_or_body_is_corrupt() {
        assert_eq!(read(EML, b"").unwrap_err(), READER_CORRUPT);
    }
}

#[cfg(feature = "reader-epub")]
const SAMPLE_EPUB_SHA: &str = "aff85a1eec47fcceae1f0c967ce0208bbfbe27b1324f2bc57c7823e95d394f7d";
#[cfg(feature = "reader-epub")]
const ENCRYPTED_EPUB_SHA: &str = "3988e5b8b547ec33ce02a84c47ea3c74c3c439c6c0af192719ff158150d58a4e";
#[cfg(feature = "reader-ooxml")]
const STRUCTURED_DOCX_SHA: &str =
    "168ed031ca6ed651c36d3e65d4a16ffd68308b460ef6eb9736cdea8f2e7c8986";
const STRUCTURED_HTML_SHA: &str =
    "42547f3a8330578a47cc66dd052e542c6d50839378da91548dd00ba8b20c56f5";
const STRUCTURED_MD_SHA: &str = "3dba35ef3521746f834d202f6cf8b7b72ee1887d92b838adc8bc7ea8677fa984";

#[cfg(feature = "reader-epub")]
mod epub {
    use super::*;
    const EPUB: &str = "application/epub+zip";

    // spec: MEDULLA-INGEST-WORKER-R700.11
    #[test]
    fn epub_spine_chapters_become_headed_fragments() {
        let fragments = read(EPUB, &pinned("sample.epub", SAMPLE_EPUB_SHA)).expect("read");
        // Each chapter opens with its heading block; the three paragraphs follow in spine order.
        let paragraphs: Vec<(&str, &[String], Option<u32>)> = fragments
            .iter()
            .filter(|f| f.block == BlockKind::Paragraph)
            .map(|f| (f.text.as_str(), f.span.heading_path.as_slice(), f.page))
            .collect();
        let one = ["Chapter One".to_string()];
        let two = ["Chapter Two".to_string()];
        assert_eq!(
            paragraphs,
            vec![
                ("It is a truth.", &one[..], Some(1)),
                ("A second line.", &one[..], Some(1)),
                ("The end.", &two[..], Some(2)),
            ]
        );
        let all: Vec<&str> = fragments.iter().map(|f| f.text.as_str()).collect();
        assert_eq!(
            all,
            [
                "Chapter One",
                "It is a truth.",
                "A second line.",
                "Chapter Two",
                "The end."
            ]
        );
        // Spans follow the extracted-text rule: the texts joined by one newline.
        let joined = all.join("\n");
        for fragment in &fragments {
            assert_eq!(
                &joined[fragment.span.start_byte..fragment.span.end_byte],
                fragment.text
            );
        }
        assert_eq!(fragments[0].block, BlockKind::Heading { level: 1 });
    }

    // spec: MEDULLA-INGEST-WORKER-R700.11
    #[test]
    fn encrypted_epub_is_refused() {
        let bytes = pinned("encrypted.epub", ENCRYPTED_EPUB_SHA);
        let registry = text_registry(limits()).expect("registry");
        let error = registry.read(EPUB, &bytes).unwrap_err();
        assert_eq!(error.code, READER_ENCRYPTED);
        assert_eq!(
            error.detail,
            "epub resource OEBPS/text/ch2.xhtml is encrypted"
        );
    }

    // spec: MEDULLA-INGEST-WORKER-R700.11
    #[test]
    fn epub_without_container_is_corrupt() {
        let mut buffer = std::io::Cursor::new(Vec::new());
        {
            use std::io::Write;
            let mut writer = zip::ZipWriter::new(&mut buffer);
            writer
                .start_file("mimetype", zip::write::SimpleFileOptions::default())
                .expect("start");
            writer.write_all(b"application/epub+zip").expect("write");
            writer.finish().expect("finish");
        }
        assert_eq!(
            read(EPUB, &buffer.into_inner()).unwrap_err(),
            READER_CORRUPT
        );
        assert_eq!(read(EPUB, b"not a zip").unwrap_err(), READER_CORRUPT);
    }
}

// spec: MEDULLA-INGEST-WORKER-R700.12
#[test]
fn text_and_markdown_blocks_address_source_bytes() {
    let plain = "First block\nstill first.\n\nSecond block.\n\n\nThird block.\n";
    let fragments = read("text/plain", plain.as_bytes()).expect("plain");
    let texts: Vec<&str> = fragments.iter().map(|f| f.text.as_str()).collect();
    assert_eq!(
        texts,
        ["First block\nstill first.", "Second block.", "Third block."]
    );
    for fragment in &fragments {
        assert_eq!(
            &plain[fragment.span.start_byte..fragment.span.end_byte],
            fragment.text
        );
        assert!(fragment.span.heading_path.is_empty());
        assert_eq!(fragment.page, None);
        assert_eq!(fragment.block, BlockKind::Paragraph);
    }

    // A leading byte-order mark is skipped and not addressed.
    let marked = [b"\xEF\xBB\xBF".as_slice(), plain.as_bytes()].concat();
    let fragments = read("text/plain", &marked).expect("marked");
    assert_eq!(fragments[0].span.start_byte, 3);
    assert_eq!(
        &marked[fragments[0].span.start_byte..fragments[0].span.end_byte],
        fragments[0].text.as_bytes()
    );

    let markdown =
        "# Intro\n\nBody text.\n\n## Part\n\n- one\n- two\n\n| a | b |\n|---|---|\n| 1 | 2 |\n";
    let fragments = read("text/markdown", markdown.as_bytes()).expect("markdown");
    let shown: Vec<(&str, Vec<&str>)> = fragments
        .iter()
        .map(|f| {
            (
                f.text.as_str(),
                f.span.heading_path.iter().map(String::as_str).collect(),
            )
        })
        .collect();
    assert_eq!(
        shown,
        vec![
            ("Intro", vec!["Intro"]),
            ("Body text.", vec!["Intro"]),
            ("Part", vec!["Intro", "Part"]),
            ("- one", vec!["Intro", "Part"]),
            ("- two", vec!["Intro", "Part"]),
            ("| a | b |", vec!["Intro", "Part"]),
            ("| 1 | 2 |", vec!["Intro", "Part"]),
        ]
    );
    for fragment in &fragments {
        assert_eq!(
            &markdown[fragment.span.start_byte..fragment.span.end_byte],
            fragment.text
        );
        assert_eq!(
            markdown[..fragment.span.start_byte].chars().count(),
            fragment.span.start_char
        );
    }
}

// spec: MEDULLA-INGEST-WORKER-R700.12
#[test]
fn non_utf8_text_is_corrupt() {
    for media_type in ["text/plain", "text/markdown"] {
        assert_eq!(
            read(media_type, &[0x61, 0xff, 0xfe]).unwrap_err(),
            READER_CORRUPT
        );
    }
    let registry = text_registry(ReaderLimits::new(4, 1).expect("limits")).expect("registry");
    assert_eq!(
        registry.read("text/plain", b"too long").unwrap_err().code,
        READER_TOO_LARGE
    );
}

/// The blocks every reader must find in the structured fixtures of R920.7: heading
/// `Results`, a 12-item list of three levels, a table of a header and 120 rows with
/// its caption and a figure with its caption.
fn assert_structured_blocks(name: &str, fragments: &[Fragment]) {
    let blocks: Vec<BlockKind> = fragments.iter().map(|f| f.block).collect();
    assert_eq!(
        blocks
            .iter()
            .filter(|b| **b == BlockKind::Heading { level: 1 })
            .count(),
        1,
        "{name}"
    );
    let heading = fragments
        .iter()
        .find(|f| f.block == BlockKind::Heading { level: 1 })
        .unwrap();
    assert_eq!(heading.text, "Results", "{name}");
    assert_eq!(heading.span.heading_path, ["Results"], "{name}");

    let depths: Vec<u8> = blocks
        .iter()
        .filter_map(|b| match b {
            BlockKind::ListItem { depth, .. } => Some(*depth),
            _ => None,
        })
        .collect();
    assert_eq!(depths, [0, 1, 2, 0, 1, 2, 0, 1, 2, 0, 1, 2], "{name}");

    let rows: Vec<(u32, u32, bool)> = blocks
        .iter()
        .filter_map(|b| match b {
            BlockKind::TableRow { table, row, header } => Some((*table, *row, *header)),
            _ => None,
        })
        .collect();
    assert_eq!(rows.len(), 121, "{name}");
    assert!(rows.iter().all(|(table, _, _)| *table == 1), "{name}");
    assert_eq!(rows[0], (1, 0, true), "{name}");
    assert_eq!(
        rows.iter().filter(|(_, _, header)| *header).count(),
        1,
        "{name}"
    );
    assert_eq!(rows[120].1, 120, "{name}");

    let captions: Vec<(CaptionTarget, &str)> = fragments
        .iter()
        .filter_map(|f| match f.block {
            BlockKind::Caption { target } => Some((target, f.text.as_str())),
            _ => None,
        })
        .collect();
    assert_eq!(captions.len(), 2, "{name}: {captions:?}");
    assert!(captions.contains(&(CaptionTarget::Table(1), "Table 1: Quarterly totals")));
    assert!(captions.contains(&(CaptionTarget::Figure(1), "Figure 1: Growth")));
    assert_eq!(
        blocks
            .iter()
            .filter(|b| **b == BlockKind::FigureRef { figure: 1 })
            .count(),
        1,
        "{name}"
    );
    let header = fragments
        .iter()
        .find(|f| matches!(f.block, BlockKind::TableRow { header: true, .. }))
        .unwrap();
    assert!(header.text.contains("region"), "{name}");
    assert!(header.text.contains("amount"), "{name}");
}

// spec: MEDULLA-INGEST-WORKER-R920.3
#[test]
fn readers_mark_headings_lists_tables_and_captions() {
    let html = read("text/html", &pinned("structured.html", STRUCTURED_HTML_SHA)).expect("html");
    assert_structured_blocks("structured.html", &html);
    let markdown =
        read("text/markdown", &pinned("structured.md", STRUCTURED_MD_SHA)).expect("markdown");
    assert_structured_blocks("structured.md", &markdown);
    #[cfg(feature = "reader-ooxml")]
    {
        let docx = read(
            "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
            &pinned("structured.docx", STRUCTURED_DOCX_SHA),
        )
        .expect("docx");
        assert_structured_blocks("structured.docx", &docx);
    }
}

#[cfg(all(feature = "reader-pdf", feature = "reader-ooxml"))]
const SCANNED_PDF_SHA: &str = "828b9aed6702555ffb4fca4166e4a76904465a49383ffa84de59aafe7f7c4631";
#[cfg(all(feature = "reader-pdf", feature = "reader-ooxml"))]
const FIGURE_DOCX_SHA: &str = "d8c8c8d45b8d698f317f64ebe32a1da17cc93a1dd4f2a457acea1e7c8adbf8a6";

// spec: MEDULLA-INGEST-WORKER-R922.2
#[cfg(all(feature = "reader-pdf", feature = "reader-ooxml"))]
#[test]
fn pdf_and_docx_list_image_pages_and_figures() {
    let scanned = pinned("scanned.pdf", SCANNED_PDF_SHA);
    let document = read_document("application/pdf", &scanned);
    assert!(document.fragments.is_empty(), "a scanned page has no text");
    assert_eq!(document.visual_units.len(), 1);
    let unit = &document.visual_units[0];
    assert_eq!(unit.kind, VisualKind::ImageOnlyPage);
    assert_eq!(unit.page, Some(1));
    let digest = medulla_types_contract::contract::Digest256::sha256(&scanned);
    assert_eq!(unit.unit_id, visual_unit_id(digest, Some(1), 0));

    let figure = pinned("figure.docx", FIGURE_DOCX_SHA);
    let document = read_document(
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        &figure,
    );
    assert_eq!(document.visual_units.len(), 1);
    let unit = &document.visual_units[0];
    assert_eq!(unit.kind, VisualKind::Figure);
    assert_eq!(unit.caption.as_deref(), Some("Figure 1: Growth"));
    assert!(
        unit.media_part
            .as_deref()
            .is_some_and(|part| part.starts_with("word/media/")),
        "{:?}",
        unit.media_part
    );
}
