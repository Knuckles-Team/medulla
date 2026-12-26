//! Plain text and Markdown (MEDULLA-INGEST-WORKER-R700.12).
//!
//! Both readers are over UTF-8 text and need no parser crate. A fragment span
//! addresses the source bytes, so re-reading the source at the span yields the
//! fragment text. The source is cut at blank lines into units of about
//! `ingest.reader_max_bytes / 1024` bytes; the units are parsed in parallel, and
//! the blocks come out in source order.

use std::ops::Range;

use medulla_method_contract::contract::Digest256;
use medulla_modality::artifact::ModalityKind;

use super::extracted::HeadingStack;
use super::{cut_units, map_in_order, ReaderLimits, READER_CORRUPT};
use crate::fragment::{BlockKind, Fragment, Reader, ReaderError};
use crate::processing::{CharCursor, ChunkSpan};
use crate::structured::blocks_of_markdown;

const BYTE_ORDER_MARK: &[u8] = &[0xEF, 0xBB, 0xBF];

/// Reads `text/plain`: a block is a maximal run of non-blank lines.
pub(super) struct PlainTextReader {
    limits: ReaderLimits,
}

/// Reads `text/markdown`: headings, list items, pipe tables, fenced code and
/// paragraphs, as marked by `blocks_of_markdown` (R920.3).
pub(super) struct MarkdownReader {
    limits: ReaderLimits,
}

impl PlainTextReader {
    pub(super) fn new(limits: ReaderLimits) -> Self {
        Self { limits }
    }
}

impl MarkdownReader {
    pub(super) fn new(limits: ReaderLimits) -> Self {
        Self { limits }
    }
}

type Blocks = Vec<(BlockKind, Range<usize>)>;

/// The blocks of plain text: maximal runs of non-blank lines, trimmed.
fn plain_blocks(text: &str) -> Blocks {
    let mut blocks = Vec::new();
    let mut open: Option<Range<usize>> = None;
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        let body = line.trim_end_matches(['\n', '\r']);
        if body.trim().is_empty() {
            blocks.extend(open.take().map(|range| (BlockKind::Paragraph, range)));
        } else {
            let first = offset + (body.len() - body.trim_start().len());
            let last = offset + body.trim_end().len();
            match open.as_mut() {
                Some(range) => range.end = last,
                None => open = Some(first..last),
            }
        }
        offset += line.len();
    }
    blocks.extend(open.map(|range| (BlockKind::Paragraph, range)));
    blocks
}

/// Cut `text` after each blank line, outside a fenced code block, once a unit
/// holds `unit_bytes`.
fn cut_at_blank_lines(text: &str, unit_bytes: usize, fenced: bool) -> Vec<usize> {
    let mut line_start = 0;
    let mut in_fence = false;
    cut_units(text.as_bytes(), unit_bytes, |all, index| {
        if all[index] != b'\n' {
            return false;
        }
        let line = text[line_start..index].trim();
        line_start = index + 1;
        if fenced && (line.starts_with("```") || line.starts_with("~~~")) {
            in_fence = !in_fence;
            return false;
        }
        line.is_empty() && !in_fence
    })
}

fn read_text(
    source: Digest256,
    bytes: &[u8],
    limits: &ReaderLimits,
    markdown: bool,
) -> Result<Vec<Fragment>, ReaderError> {
    limits.check_size(bytes)?;
    let text = std::str::from_utf8(bytes).map_err(|_| ReaderError {
        code: READER_CORRUPT,
        detail: "text is not UTF-8".into(),
    })?;
    let skipped = if bytes.starts_with(BYTE_ORDER_MARK) {
        BYTE_ORDER_MARK.len()
    } else {
        0
    };
    let cuts = cut_at_blank_lines(text, limits.unit_bytes(), markdown);
    let mut units = Vec::with_capacity(cuts.len());
    let mut start = skipped;
    for end in cuts {
        if end > start {
            units.push((start, end));
        }
        start = end.max(start);
    }
    let per_unit = map_in_order(&units, limits, |&(from, to)| {
        let unit = &text[from..to];
        let blocks = if markdown {
            blocks_of_markdown(unit)
        } else {
            plain_blocks(unit)
        };
        Ok(blocks
            .into_iter()
            .map(|(block, range)| (block, from + range.start..from + range.end))
            .collect::<Blocks>())
    })?;
    // Tables and figures are numbered per unit by the parse; number them over the
    // document here, in source order, and build the fragments.
    let mut headings = HeadingStack::default();
    let mut cursor = CharCursor {
        text,
        byte: 0,
        chars: 0,
    };
    let (mut tables, mut figures) = (0u32, 0u32);
    let mut fragments = Vec::new();
    for blocks in per_unit {
        let (mut unit_tables, mut unit_figures) = (0u32, 0u32);
        for (block, range) in blocks {
            let block = match block {
                BlockKind::TableRow { table, row, header } => {
                    unit_tables = unit_tables.max(table);
                    BlockKind::TableRow {
                        table: tables + table,
                        row,
                        header,
                    }
                }
                BlockKind::FigureRef { figure } => {
                    unit_figures = unit_figures.max(figure);
                    BlockKind::FigureRef {
                        figure: figures + figure,
                    }
                }
                other => other,
            };
            let body = &text[range.clone()];
            let heading_path = match block {
                BlockKind::Heading { level } => headings.enter(level, body),
                _ => headings.path(),
            };
            let span = ChunkSpan {
                ordinal: fragments.len() as u32,
                heading_path,
                start_byte: range.start,
                end_byte: range.end,
                start_char: cursor.at(range.start),
                end_char: cursor.at(range.end),
            };
            fragments.push(
                Fragment::new(source, span, body.to_string(), ModalityKind::Document)?
                    .with_block(block)?,
            );
        }
        tables += unit_tables;
        figures += unit_figures;
    }
    Ok(fragments)
}

impl Reader for PlainTextReader {
    fn media_types(&self) -> &'static [&'static str] {
        &["text/plain"]
    }

    fn read(&self, source: Digest256, bytes: &[u8]) -> Result<Vec<Fragment>, ReaderError> {
        read_text(source, bytes, &self.limits, false)
    }
}

impl Reader for MarkdownReader {
    fn media_types(&self) -> &'static [&'static str] {
        &["text/markdown"]
    }

    fn read(&self, source: Digest256, bytes: &[u8]) -> Result<Vec<Fragment>, ReaderError> {
        read_text(source, bytes, &self.limits, true)
    }
}
