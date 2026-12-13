//! `text/html`: one fragment per structural block (MEDULLA-INGEST-WORKER-R920.3).
//!
//! A single pass over the markup yields headings, paragraphs, list items, table
//! rows, captions, figure references and code blocks, each as a unit of the
//! extracted text. A fragment span addresses the extracted text (R700.7), and the
//! source digest is the digest of the markup. The walk is shared with the EPUB
//! reader, which runs it over each spine document.

use medulla_modality::artifact::ModalityKind;
use medulla_types_contract::contract::Digest256;

use super::extracted::{extracted_fragments, ExtractedUnit, HeadingStack};
use super::{ReaderLimits, READER_CORRUPT};
use crate::fragment::{BlockKind, CaptionTarget, Fragment, ReadDocument, Reader, ReaderError};
use crate::html::{
    decode_entities, heading_level, parse_tag, TagScan, MAX_SOURCE_BYTES, SKIPPED_ELEMENTS,
};
use medulla_source_types_machine::source_document::{visual_unit_id, VisualKind, VisualUnit};

/// Tags that end the paragraph being read and start another.
const BREAKING_TAGS: &[&str] = &[
    "p",
    "div",
    "section",
    "article",
    "header",
    "footer",
    "nav",
    "aside",
    "main",
    "blockquote",
    "hr",
    "dl",
    "dt",
    "dd",
    "address",
    "form",
    "fieldset",
    "details",
    "summary",
];

/// Reads the visible text of a page as typed blocks.
pub(super) struct HtmlReader {
    limits: ReaderLimits,
}

impl HtmlReader {
    pub(super) fn new(limits: ReaderLimits) -> Self {
        Self { limits }
    }
}

/// One block of a page, before spans are assigned.
pub(super) struct HtmlBlock {
    pub block: BlockKind,
    pub text: String,
    pub heading_path: Vec<String>,
}

/// One `img` of a page.
pub(super) struct HtmlImage {
    /// The `src` attribute.
    pub src: String,
    /// The `alt` attribute, when non-blank.
    pub alt: Option<String>,
    /// The 1-based figure the image sits in, when it is inside a `figure`.
    pub figure: Option<u32>,
}

/// The blocks and images of a page, and its `title`. The `title`, `tables` and `figures`
/// fields are read only by the epub reader; without `reader-epub` they are written but
/// never read.
#[cfg_attr(not(feature = "reader-epub"), allow(dead_code))]
pub(super) struct HtmlDocument {
    pub blocks: Vec<HtmlBlock>,
    pub images: Vec<HtmlImage>,
    pub title: Option<String>,
    /// How many tables and figures the page numbers, so a caller can number a
    /// following page after them.
    pub tables: u32,
    pub figures: u32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Flow,
    Heading(u8),
    Item { depth: u8, ordinal: Option<u32> },
    Code,
    Cell { header: bool },
    Caption(CaptionTarget),
    Title,
}

#[derive(Default)]
struct TableState {
    id: u32,
    next_row: u32,
    in_row: bool,
    cells: Vec<String>,
    header_cells: usize,
}

struct Walker {
    out: Vec<HtmlBlock>,
    images: Vec<HtmlImage>,
    title: Option<String>,
    buffer: String,
    mode: Mode,
    headings: HeadingStack,
    lists: Vec<(bool, u32)>,
    tables: Vec<TableState>,
    table_count: u32,
    thead: usize,
    figures: Vec<u32>,
    figure_count: u32,
}

impl Walker {
    fn new() -> Self {
        Self {
            out: Vec::new(),
            images: Vec::new(),
            title: None,
            buffer: String::new(),
            mode: Mode::Flow,
            headings: HeadingStack::default(),
            lists: Vec::new(),
            tables: Vec::new(),
            table_count: 0,
            thead: 0,
            figures: Vec::new(),
            figure_count: 0,
        }
    }

    fn emit(&mut self, block: BlockKind, text: String) {
        if text.is_empty() {
            return;
        }
        self.out.push(HtmlBlock {
            block,
            text,
            heading_path: self.headings.path(),
        });
    }

    /// End the block being read and start running text again.
    fn flush(&mut self) {
        let raw = std::mem::take(&mut self.buffer);
        let mode = std::mem::replace(&mut self.mode, Mode::Flow);
        let text = match mode {
            Mode::Code => decode_entities(&raw).trim().to_string(),
            _ => collapse(&decode_entities(&raw)),
        };
        match mode {
            Mode::Flow => self.emit(BlockKind::Paragraph, text),
            Mode::Heading(level) => {
                if !text.is_empty() {
                    let path = self.headings.enter(level, &text);
                    self.out.push(HtmlBlock {
                        block: BlockKind::Heading { level },
                        text,
                        heading_path: path,
                    });
                }
            }
            Mode::Item { depth, ordinal } => {
                self.emit(BlockKind::ListItem { depth, ordinal }, text)
            }
            Mode::Code => self.emit(BlockKind::Code, text),
            Mode::Cell { header } => {
                if let Some(table) = self.tables.last_mut() {
                    table.cells.push(text);
                    table.header_cells += usize::from(header);
                }
            }
            Mode::Caption(target) => self.emit(BlockKind::Caption { target }, text),
            Mode::Title => {
                if self.title.is_none() && !text.is_empty() {
                    self.title = Some(text);
                }
            }
        }
    }

    /// A tag that breaks a paragraph; inside a table cell it is only a space.
    fn soft_break(&mut self) {
        if matches!(self.mode, Mode::Cell { .. }) {
            self.buffer.push(' ');
        } else {
            self.flush();
        }
    }

    fn start_row(&mut self) {
        self.flush();
        if let Some(table) = self.tables.last_mut() {
            table.in_row = true;
            table.cells.clear();
            table.header_cells = 0;
        }
    }

    fn end_row(&mut self) {
        if matches!(self.mode, Mode::Cell { .. }) {
            self.flush();
        }
        let in_head = self.thead > 0;
        let Some(table) = self.tables.last_mut() else {
            return;
        };
        if !table.in_row {
            return;
        }
        table.in_row = false;
        let cells = std::mem::take(&mut table.cells);
        let all_header = !cells.is_empty() && table.header_cells == cells.len();
        if cells.iter().all(String::is_empty) {
            return;
        }
        let block = BlockKind::TableRow {
            table: table.id,
            row: table.next_row,
            header: in_head || all_header,
        };
        table.next_row += 1;
        self.emit(block, cells.join("\t"));
    }

    fn open(&mut self, name: &str, raw: &str) {
        if let Some(level) = heading_level(name) {
            self.flush();
            self.mode = Mode::Heading(level as u8);
            return;
        }
        match name {
            "title" => {
                self.flush();
                self.mode = Mode::Title;
            }
            "ul" | "ol" => {
                self.flush();
                self.lists.push((name == "ol", 0));
            }
            "li" => {
                self.flush();
                let depth = self.lists.len().saturating_sub(1).min(8) as u8;
                let ordinal = self.lists.last_mut().and_then(|(ordered, count)| {
                    *count += 1;
                    ordered.then_some(*count)
                });
                self.mode = Mode::Item { depth, ordinal };
            }
            "table" => {
                self.flush();
                self.table_count += 1;
                self.tables.push(TableState {
                    id: self.table_count,
                    ..TableState::default()
                });
            }
            "thead" => self.thead += 1,
            "tr" => self.start_row(),
            "td" | "th" => {
                if self.tables.last().is_some_and(|table| table.in_row) {
                    self.flush();
                    self.mode = Mode::Cell {
                        header: name == "th",
                    };
                }
            }
            "caption" => {
                if let Some(table) = self.tables.last() {
                    let target = CaptionTarget::Table(table.id);
                    self.flush();
                    self.mode = Mode::Caption(target);
                }
            }
            "figure" => {
                self.flush();
                self.figure_count += 1;
                self.figures.push(self.figure_count);
            }
            "figcaption" => {
                if let Some(figure) = self.figures.last().copied() {
                    self.flush();
                    self.mode = Mode::Caption(CaptionTarget::Figure(figure));
                }
            }
            "img" => self.image(raw),
            "pre" => {
                self.flush();
                self.mode = Mode::Code;
            }
            "br" => self.buffer.push(' '),
            other if BREAKING_TAGS.contains(&other) => self.soft_break(),
            _ => {}
        }
    }

    fn image(&mut self, raw: &str) {
        let src = attribute(raw, "src").unwrap_or_default();
        let alt = attribute(raw, "alt").filter(|alt| !alt.trim().is_empty());
        let figure = self.figures.last().copied();
        if let Some(figure) = figure {
            self.flush();
            let text = alt.clone().unwrap_or_else(|| format!("[figure {figure}]"));
            self.emit(BlockKind::FigureRef { figure }, text);
        }
        self.images.push(HtmlImage { src, alt, figure });
    }

    fn close(&mut self, name: &str) {
        if heading_level(name).is_some() || matches!(name, "li" | "pre" | "title") {
            self.flush();
            return;
        }
        match name {
            "ul" | "ol" => {
                self.flush();
                self.lists.pop();
            }
            "td" | "th" => {
                if matches!(self.mode, Mode::Cell { .. }) {
                    self.flush();
                }
            }
            "tr" => self.end_row(),
            "thead" => self.thead = self.thead.saturating_sub(1),
            "table" => {
                self.end_row();
                self.flush();
                self.tables.pop();
            }
            "caption" | "figcaption" => self.flush(),
            "figure" => {
                self.flush();
                self.figures.pop();
            }
            other if BREAKING_TAGS.contains(&other) => self.soft_break(),
            _ => {}
        }
    }

    fn finish(mut self) -> HtmlDocument {
        self.flush();
        HtmlDocument {
            blocks: self.out,
            images: self.images,
            title: self.title,
            tables: self.table_count,
            figures: self.figure_count,
        }
    }
}

/// The text with every run of whitespace as one space and no edge space.
fn collapse(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for word in text.split_whitespace() {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
    }
    out
}

/// The decoded value of attribute `name` in the raw tag `raw`.
fn attribute(raw: &str, name: &str) -> Option<String> {
    let lower = raw.to_ascii_lowercase();
    let mut from = 0;
    while let Some(found) = lower[from..].find(name) {
        let at = from + found;
        from = at + name.len();
        let spaced = at > 0 && lower.as_bytes()[at - 1].is_ascii_whitespace();
        let rest = raw[from..].trim_start();
        if !spaced || !rest.starts_with('=') {
            continue;
        }
        let value = rest[1..].trim_start();
        let (quote, body) = match value.chars().next() {
            Some(q @ ('"' | '\'')) => (Some(q), &value[1..]),
            _ => (None, value),
        };
        let end = match quote {
            Some(q) => body.find(q).unwrap_or(body.len()),
            None => body
                .find(|c: char| c.is_ascii_whitespace() || c == '>' || c == '/')
                .unwrap_or(body.len()),
        };
        return Some(decode_entities(&body[..end]));
    }
    None
}

/// Walk `bytes` as a page, or `None` when it is empty, over the scanner limit,
/// not UTF-8 or holds no text.
pub(super) fn read_blocks(bytes: &[u8]) -> Option<HtmlDocument> {
    if bytes.is_empty() || bytes.len() > MAX_SOURCE_BYTES {
        return None;
    }
    let source = std::str::from_utf8(bytes).ok()?;
    let mut walker = Walker::new();
    let mut skip: Option<String> = None;
    let mut index = 0;
    while index < source.len() {
        let rest = &source[index..];
        let Some(ch) = rest.chars().next() else {
            break;
        };
        if ch != '<' {
            // Text up to the next tag.
            let end = rest.find('<').unwrap_or(rest.len());
            if skip.is_none() {
                walker.buffer.push_str(&rest[..end]);
            }
            index += end;
            continue;
        }
        if rest.starts_with("<!--") {
            index = match rest.find("-->") {
                Some(offset) => index + offset + 3,
                None => source.len(),
            };
            continue;
        }
        match parse_tag(rest) {
            TagScan::Malformed => index += ch.len_utf8(),
            TagScan::Unterminated => break,
            TagScan::Complete(tag) => {
                let raw = &rest[..tag.consumed];
                index += tag.consumed;
                if let Some(skipped) = &skip {
                    if tag.is_close && &tag.name == skipped {
                        skip = None;
                    }
                } else if !tag.is_close && SKIPPED_ELEMENTS.contains(&tag.name.as_str()) {
                    skip = Some(tag.name);
                } else if tag.is_close {
                    walker.close(&tag.name);
                } else {
                    walker.open(&tag.name, raw);
                    if raw.ends_with("/>") && !matches!(tag.name.as_str(), "br" | "img" | "hr") {
                        walker.close(&tag.name);
                    }
                }
            }
        }
    }
    let document = walker.finish();
    (!document.blocks.is_empty()).then_some(document)
}

/// `block` with its table and figure numbers moved up by `tables` and `figures`, so
/// the pages of one document number them without a repeat. Used only by the epub reader.
#[cfg_attr(not(feature = "reader-epub"), allow(dead_code))]
pub(super) fn shift_block(block: BlockKind, tables: u32, figures: u32) -> BlockKind {
    match block {
        BlockKind::TableRow { table, row, header } => BlockKind::TableRow {
            table: table + tables,
            row,
            header,
        },
        BlockKind::FigureRef { figure } => BlockKind::FigureRef {
            figure: figure + figures,
        },
        BlockKind::Caption {
            target: CaptionTarget::Table(table),
        } => BlockKind::Caption {
            target: CaptionTarget::Table(table + tables),
        },
        BlockKind::Caption {
            target: CaptionTarget::Figure(figure),
        } => BlockKind::Caption {
            target: CaptionTarget::Figure(figure + figures),
        },
        other => other,
    }
}

/// The `src` and caption of each `img` of `document`: the `figcaption` of the figure it
/// sits in, else its `alt` text. Read before the blocks are moved into units.
pub(super) fn image_captions(document: &HtmlDocument) -> Vec<(String, Option<String>)> {
    document
        .images
        .iter()
        .map(|image| {
            let figcaption = image.figure.and_then(|figure| {
                document.blocks.iter().find_map(|block| match block.block {
                    BlockKind::Caption {
                        target: CaptionTarget::Figure(target),
                    } if target == figure => Some(block.text.clone()),
                    _ => None,
                })
            });
            (image.src.clone(), figcaption.or_else(|| image.alt.clone()))
        })
        .collect()
}

/// The longest run of paragraphs one fragment holds.
const PARAGRAPH_RUN_BYTES: usize = 16 * 1024;

/// The extracted-text units of `blocks`, with each heading path prefixed by `prefix`.
/// With `join_paragraphs`, adjacent paragraphs under one heading path join into one unit of at most
/// [`PARAGRAPH_RUN_BYTES`], separated by a newline, so a page of many short paragraphs
/// holds a few fragments, not one per paragraph. Blocks are moved, not copied.
pub(super) fn units_of(
    blocks: Vec<HtmlBlock>,
    prefix: &[String],
    join_paragraphs: bool,
) -> Vec<ExtractedUnit> {
    let mut units: Vec<ExtractedUnit> = Vec::new();
    for block in blocks {
        if join_paragraphs && block.block == BlockKind::Paragraph {
            if let Some(last) = units.last_mut() {
                let heading_path_matches = last.heading_path.len()
                    == prefix.len() + block.heading_path.len()
                    && last.heading_path[prefix.len()..] == block.heading_path[..];
                if last.block == BlockKind::Paragraph
                    && heading_path_matches
                    && last.text.len() + 1 + block.text.len() <= PARAGRAPH_RUN_BYTES
                {
                    last.text.push('\n');
                    last.text.push_str(&block.text);
                    continue;
                }
            }
        }
        units.push(ExtractedUnit {
            text: block.text,
            heading_path: prefix.iter().cloned().chain(block.heading_path).collect(),
            page: None,
            block: block.block,
        });
    }
    units
}

impl Reader for HtmlReader {
    fn media_types(&self) -> &'static [&'static str] {
        &["text/html"]
    }

    fn read(&self, source: Digest256, bytes: &[u8]) -> Result<Vec<Fragment>, ReaderError> {
        Ok(self.read_document(source, bytes)?.fragments)
    }

    fn read_document(&self, source: Digest256, bytes: &[u8]) -> Result<ReadDocument, ReaderError> {
        self.limits.check_size(bytes)?;
        let mut document = read_blocks(bytes).ok_or_else(|| ReaderError {
            code: READER_CORRUPT,
            detail: "the page is empty, not UTF-8 or over the HTML scanner limit".into(),
        })?;
        let visual_units = image_captions(&document)
            .into_iter()
            .enumerate()
            .map(|(ordinal, (src, caption))| VisualUnit {
                unit_id: visual_unit_id(source, None, ordinal as u32),
                page: None,
                kind: VisualKind::Figure,
                region: None,
                caption,
                media_part: Some(src),
            })
            .collect();
        Ok(ReadDocument {
            fragments: extracted_fragments(
                source,
                units_of(std::mem::take(&mut document.blocks), &[], true),
                ModalityKind::Document,
            )?,
            visual_units,
        })
    }
}
