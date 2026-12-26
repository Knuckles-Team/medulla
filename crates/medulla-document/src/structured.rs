//! The structure-aware splitter (MEDULLA-INGEST-WORKER-R920).
//!
//! Readers mark each fragment with its structural block ([`BlockKind`]). The
//! splitter packs those fragments into chunks that respect sections, lists,
//! tables, captions and size bounds. A heading closes the open chunk; a list
//! splits only between items; a table splits only between rows and repeats its
//! header rows and caption as context; only a paragraph longer than the window is
//! cut inside, at a sentence end. A list item, table row or code block that does
//! not fit a window stays whole, and one over the hard limit refuses the document.
//! The splitter is pure: the same fragments and knobs give the same chunks.

use std::collections::BTreeSet;
use std::ops::Range;

use serde::{Deserialize, Serialize};

use medulla_method_contract::contract::Digest256;
use medulla_modality::artifact::ModalityKind;

use crate::fragment::{BlockKind, CaptionTarget, Fragment, ReaderError, FRAGMENT_SPAN_INVALID};
use crate::processing::{cut_point, floor_boundary, next_start, CharCursor, ChunkSpan};

/// Stable code of one unit that is longer than `ingest.chunk_hard_max_bytes`.
pub const CHUNK_UNIT_TOO_LARGE: &str = "CHUNK_UNIT_TOO_LARGE";
/// Stable code of chunking knobs that contradict each other.
pub const CHUNK_CONFIG_INVALID: &str = "CHUNK_CONFIG_INVALID";

/// A refusal of the splitter. The code is the quarantine rule id of the document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChunkRefusal {
    /// `CHUNK_UNIT_TOO_LARGE`, `CHUNK_CONFIG_INVALID` or `FRAGMENT_SPAN_INVALID`.
    pub code: &'static str,
    /// What was refused.
    pub detail: String,
}

impl std::fmt::Display for ChunkRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.detail)
    }
}

impl std::error::Error for ChunkRefusal {}

fn refuse(code: &'static str, detail: impl Into<String>) -> ChunkRefusal {
    ChunkRefusal {
        code,
        detail: detail.into(),
    }
}

/// The five chunking knobs, in UTF-8 bytes except `table_rows_max`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StructuredChunking {
    /// `ingest.chunk_max_bytes`: the window a chunk packs up to.
    pub max_bytes: usize,
    /// `ingest.chunk_min_bytes`: a cut paragraph tail under this merges forward.
    pub min_bytes: usize,
    /// `ingest.chunk_overlap_bytes`: the overlap between cuts of one paragraph.
    pub overlap_bytes: usize,
    /// `ingest.chunk_table_rows_max`: data rows of one table chunk.
    pub table_rows_max: usize,
    /// `ingest.chunk_hard_max_bytes`: the largest unit kept whole.
    pub hard_max_bytes: usize,
}

impl Default for StructuredChunking {
    fn default() -> Self {
        Self {
            max_bytes: 1_200,
            min_bytes: 200,
            overlap_bytes: 150,
            table_rows_max: 40,
            hard_max_bytes: 16_384,
        }
    }
}

impl StructuredChunking {
    /// Refuse knobs that contradict each other with `CHUNK_CONFIG_INVALID`.
    pub fn validate(&self) -> Result<(), ChunkRefusal> {
        let invalid = |detail: &str| Err(refuse(CHUNK_CONFIG_INVALID, detail));
        if self.max_bytes == 0 || self.table_rows_max == 0 {
            return invalid("max_bytes and table_rows_max must be at least 1");
        }
        if self.min_bytes >= self.max_bytes {
            return invalid("min_bytes must be under max_bytes");
        }
        if self.overlap_bytes * 2 >= self.max_bytes {
            return invalid("overlap_bytes must be under half of max_bytes");
        }
        if self.hard_max_bytes < self.max_bytes {
            return invalid("hard_max_bytes must be at least max_bytes");
        }
        Ok(())
    }
}

/// What a chunk holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ChunkKind {
    /// Headings and paragraphs.
    Prose,
    /// A run of list items.
    List,
    /// Rows `first_row` to `last_row` of the 1-based `table`.
    Table {
        table: u32,
        first_row: u32,
        last_row: u32,
    },
    /// A figure reference with its caption.
    Figure { figure: u32 },
    /// Code blocks only.
    Code,
}

/// Why a context entry is attached to a chunk.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ContextRole {
    /// A header row of the chunk's table.
    TableHeader,
    /// The caption of the chunk's table or figure.
    Caption,
}

/// Text a chunk carries for context without holding it in its span.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChunkContext {
    pub role: ContextRole,
    /// The span of the header row or caption fragment this copies.
    pub span: ChunkSpan,
    pub text: String,
}

/// One chunk of a structured document.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StructuredChunk {
    /// Dense from 0 in source order; `heading_path` is the first fragment's.
    pub span: ChunkSpan,
    pub kind: ChunkKind,
    /// Indices into the fragment slice the chunk was cut from.
    pub fragments: Vec<u32>,
    pub context: Vec<ChunkContext>,
    /// A unit longer than `max_bytes` kept whole.
    pub oversize: bool,
}

struct Builder<'a> {
    text: &'a str,
    fragments: &'a [Fragment],
    config: &'a StructuredChunking,
    cursor: CharCursor<'a>,
    chunks: Vec<StructuredChunk>,
    /// Captions by target, as fragment indices.
    table_captions: Vec<(u32, u32)>,
    figure_captions: Vec<(u32, u32)>,
}

/// An open run of packed fragments, as fragment indices and a byte range.
struct Open {
    kind: ChunkKind,
    fragments: Vec<u32>,
    start: usize,
    end: usize,
}

impl<'a> Builder<'a> {
    fn frag(&self, index: u32) -> &'a Fragment {
        &self.fragments[index as usize]
    }

    fn push(
        &mut self,
        kind: ChunkKind,
        fragments: Vec<u32>,
        start: usize,
        end: usize,
        context: Vec<ChunkContext>,
        oversize: bool,
    ) {
        let first = self.frag(fragments[0]);
        let start_char = self.cursor.at(start);
        let end_char = self.cursor.at(end);
        let span = ChunkSpan {
            ordinal: self.chunks.len() as u32,
            heading_path: first.span.heading_path.clone(),
            start_byte: start,
            end_byte: end,
            start_char,
            end_char,
        };
        self.chunks.push(StructuredChunk {
            span,
            kind,
            fragments,
            context,
            oversize,
        });
    }

    fn flush(&mut self, open: &mut Option<Open>) {
        if let Some(run) = open.take() {
            let kind = run.kind;
            self.push(kind, run.fragments, run.start, run.end, Vec::new(), false);
        }
    }

    fn context_of(&self, index: u32) -> ChunkContext {
        let fragment = self.frag(index);
        ChunkContext {
            role: ContextRole::Caption,
            span: fragment.span.clone(),
            text: fragment.text.clone(),
        }
    }

    fn captions(&self, list: &[(u32, u32)], target: u32) -> Vec<ChunkContext> {
        list.iter()
            .filter(|(id, _)| *id == target)
            .map(|(_, index)| self.context_of(*index))
            .collect()
    }

    /// One unit that must stay whole: its own chunk when it fits the hard limit.
    fn whole_unit(
        &mut self,
        index: u32,
        kind: ChunkKind,
        context: Vec<ChunkContext>,
    ) -> Result<(), ChunkRefusal> {
        let fragment = self.frag(index);
        let len = fragment.span.end_byte - fragment.span.start_byte;
        if len > self.config.hard_max_bytes {
            return Err(refuse(
                CHUNK_UNIT_TOO_LARGE,
                format!(
                    "block {} has {len} bytes, over the hard limit of {}",
                    fragment.span.ordinal, self.config.hard_max_bytes
                ),
            ));
        }
        self.push(
            kind,
            vec![index],
            fragment.span.start_byte,
            fragment.span.end_byte,
            context,
            len > self.config.max_bytes,
        );
        Ok(())
    }

    /// Cut one paragraph longer than the window at sentence ends with overlap.
    /// A tail under `min_bytes` stays open so the next paragraph can join it.
    fn cut_paragraph(&mut self, index: u32, open: &mut Option<Open>) {
        let fragment = self.frag(index);
        let (end, text) = (fragment.span.end_byte, self.text);
        let mut from = fragment.span.start_byte;
        while from < end {
            let limit = floor_boundary(text, (from + self.config.max_bytes).min(end));
            let cut = if limit == end {
                limit
            } else {
                floor_boundary(text, cut_point(text, from, limit))
            };
            let tail = cut >= end;
            let slice = &text[from..cut];
            let lead = slice.len() - slice.trim_start().len();
            let body = slice.trim();
            if !body.is_empty() {
                let (start, stop) = (from + lead, from + lead + body.len());
                if tail && body.len() < self.config.min_bytes {
                    *open = Some(Open {
                        kind: ChunkKind::Prose,
                        fragments: vec![index],
                        start,
                        end: stop,
                    });
                } else {
                    self.push(
                        ChunkKind::Prose,
                        vec![index],
                        start,
                        stop,
                        Vec::new(),
                        false,
                    );
                }
            }
            if tail {
                break;
            }
            from = next_start(text, from, cut, self.config.overlap_bytes);
        }
    }

    fn list_run(&mut self, indices: &[u32]) -> Result<(), ChunkRefusal> {
        // An item stays with the deeper items after it, unless that group alone
        // passes the window; then the group splits between its items.
        let depth = |i: u32| match self.frag(i).block {
            BlockKind::ListItem { depth, .. } => depth,
            _ => 0,
        };
        let size = |a: u32, b: u32| self.frag(b).span.end_byte - self.frag(a).span.start_byte;
        let mut groups: Vec<Vec<u32>> = Vec::new();
        let mut cursor = 0;
        while cursor < indices.len() {
            let top = depth(indices[cursor]);
            let mut next = cursor + 1;
            while next < indices.len() && depth(indices[next]) > top {
                next += 1;
            }
            let group = &indices[cursor..next];
            if size(group[0], group[group.len() - 1]) > self.config.max_bytes {
                groups.extend(group.iter().map(|i| vec![*i]));
            } else {
                groups.push(group.to_vec());
            }
            cursor = next;
        }
        let mut open: Option<Open> = None;
        for group in groups {
            let first = self.frag(group[0]);
            let last = self.frag(group[group.len() - 1]);
            let len = last.span.end_byte - first.span.start_byte;
            if len > self.config.max_bytes {
                self.flush(&mut open);
                self.whole_unit(group[0], ChunkKind::List, Vec::new())?;
                continue;
            }
            let fits = open
                .as_ref()
                .is_some_and(|run| last.span.end_byte - run.start <= self.config.max_bytes);
            if !fits {
                self.flush(&mut open);
            }
            match open.as_mut() {
                Some(run) => {
                    run.fragments.extend(&group);
                    run.end = last.span.end_byte;
                }
                None => {
                    open = Some(Open {
                        kind: ChunkKind::List,
                        fragments: group.clone(),
                        start: first.span.start_byte,
                        end: last.span.end_byte,
                    })
                }
            }
        }
        self.flush(&mut open);
        Ok(())
    }

    fn table_run(&mut self, table: u32, indices: &[u32]) -> Result<(), ChunkRefusal> {
        let row_of = |i: u32| table_row(self.frag(i));
        let (headers, rows): (Vec<u32>, Vec<u32>) = indices.iter().partition(|i| row_of(**i).1);
        let mut context: Vec<ChunkContext> = headers
            .iter()
            .map(|i| {
                let mut entry = self.context_of(*i);
                entry.role = ContextRole::TableHeader;
                entry
            })
            .collect();
        context.extend(self.captions(&self.table_captions, table));
        if rows.is_empty() {
            // A table of header rows only: the header rows are the chunk.
            let first = self.frag(headers[0]);
            let last = self.frag(headers[headers.len() - 1]);
            let kind = ChunkKind::Table {
                table,
                first_row: table_row(first).0,
                last_row: table_row(last).0,
            };
            let (start, end) = (first.span.start_byte, last.span.end_byte);
            if end - start > self.config.hard_max_bytes {
                return Err(refuse(
                    CHUNK_UNIT_TOO_LARGE,
                    format!(
                        "table {table} header rows hold {} bytes, over the hard limit of {}",
                        end - start,
                        self.config.hard_max_bytes
                    ),
                ));
            }
            let captions = self.captions(&self.table_captions, table);
            self.push(kind, headers, start, end, captions, false);
            return Ok(());
        }
        let mut run: Vec<u32> = Vec::new();
        for index in rows {
            let fragment = self.frag(index);
            let len = fragment.span.end_byte - fragment.span.start_byte;
            if len > self.config.max_bytes {
                self.flush_rows(table, &mut run, &context);
                let kind = ChunkKind::Table {
                    table,
                    first_row: table_row(self.frag(index)).0,
                    last_row: table_row(self.frag(index)).0,
                };
                self.whole_unit(index, kind, context.clone())?;
                continue;
            }
            let fits = run.first().is_none_or(|first| {
                run.len() < self.config.table_rows_max
                    && fragment.span.end_byte - self.frag(*first).span.start_byte
                        <= self.config.max_bytes
            });
            if !fits {
                self.flush_rows(table, &mut run, &context);
            }
            run.push(index);
        }
        self.flush_rows(table, &mut run, &context);
        Ok(())
    }

    fn flush_rows(&mut self, table: u32, run: &mut Vec<u32>, context: &[ChunkContext]) {
        if run.is_empty() {
            return;
        }
        let rows = std::mem::take(run);
        let kind = ChunkKind::Table {
            table,
            first_row: table_row(self.frag(rows[0])).0,
            last_row: table_row(self.frag(rows[rows.len() - 1])).0,
        };
        let start = self.frag(rows[0]).span.start_byte;
        let end = self.frag(rows[rows.len() - 1]).span.end_byte;
        self.push(kind, rows, start, end, context.to_vec(), false);
    }
}

/// The fragments of a Markdown `text`, as `normalize_record` builds them from a `body`
/// (MEDULLA-INGEST-WORKER-R920.4): one per block of [`blocks_of_markdown`], spans over
/// `text`, and the heading path of each. `source` is the digest of `text`.
pub fn fragments_of_markdown(source: Digest256, text: &str) -> Result<Vec<Fragment>, ReaderError> {
    let mut path: Vec<(u8, String)> = Vec::new();
    let mut cursor = CharCursor {
        text,
        byte: 0,
        chars: 0,
    };
    let mut fragments = Vec::new();
    for (block, range) in blocks_of_markdown(text) {
        let body = &text[range.clone()];
        if let BlockKind::Heading { level } = block {
            while path.last().is_some_and(|(open, _)| *open >= level) {
                path.pop();
            }
            path.push((level, body.to_string()));
        }
        let span = ChunkSpan {
            ordinal: fragments.len() as u32,
            heading_path: path.iter().map(|(_, title)| title.clone()).collect(),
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
    Ok(fragments)
}

/// The document text of `fragments` and the fragments re-addressed onto it: the
/// texts in order, joined by one `\n` (MEDULLA-INGEST-WORKER-R700.7), so a span of
/// the result is a slice of the returned text. Ordinals, block kinds and heading
/// paths are kept.
pub fn readdress(fragments: &[Fragment]) -> (String, Vec<Fragment>) {
    let mut text = String::with_capacity(fragments.iter().map(|f| f.text.len() + 1).sum());
    let mut out = Vec::with_capacity(fragments.len());
    let mut chars = 0usize;
    for fragment in fragments {
        if !text.is_empty() {
            text.push('\n');
            chars += 1;
        }
        let count = fragment.text.chars().count();
        let mut moved = fragment.clone();
        moved.span.start_byte = text.len();
        moved.span.end_byte = text.len() + fragment.text.len();
        moved.span.start_char = chars;
        moved.span.end_char = chars + count;
        text.push_str(&fragment.text);
        chars += count;
        out.push(moved);
    }
    (text, out)
}

/// `(row, header)` of a table-row fragment.
fn table_row(fragment: &Fragment) -> (u32, bool) {
    match fragment.block {
        BlockKind::TableRow { row, header, .. } => (row, header),
        _ => (0, false),
    }
}

/// Split the `fragments` of a document into chunks. `text` is the document text
/// the fragment spans address. Refuses `CHUNK_CONFIG_INVALID` knobs and one unit
/// over the hard limit with `CHUNK_UNIT_TOO_LARGE`.
pub fn split_structured(
    text: &str,
    fragments: &[Fragment],
    config: &StructuredChunking,
) -> Result<Vec<StructuredChunk>, ChunkRefusal> {
    config.validate()?;
    let mut previous_end = 0usize;
    for fragment in fragments {
        let span = &fragment.span;
        if span.end_byte > text.len()
            || !text.is_char_boundary(span.start_byte)
            || !text.is_char_boundary(span.end_byte)
            || span.start_byte < previous_end
        {
            return Err(refuse(
                FRAGMENT_SPAN_INVALID,
                format!("block {} does not address the document text", span.ordinal),
            ));
        }
        previous_end = span.end_byte;
    }
    let mut table_ids = BTreeSet::new();
    let mut figure_ids = BTreeSet::new();
    for fragment in fragments {
        match fragment.block {
            BlockKind::TableRow { table, .. } => {
                table_ids.insert(table);
            }
            BlockKind::FigureRef { figure } => {
                figure_ids.insert(figure);
            }
            _ => {}
        }
    }
    let mut builder = Builder {
        text,
        fragments,
        config,
        cursor: CharCursor {
            text,
            byte: 0,
            chars: 0,
        },
        chunks: Vec::new(),
        table_captions: Vec::new(),
        figure_captions: Vec::new(),
    };
    // A caption whose target is in the document is context; any other is a paragraph.
    let mut is_context = vec![false; fragments.len()];
    for (index, fragment) in fragments.iter().enumerate() {
        if let BlockKind::Caption { target } = fragment.block {
            match target {
                CaptionTarget::Table(id) if table_ids.contains(&id) => {
                    builder.table_captions.push((id, index as u32));
                    is_context[index] = true;
                }
                CaptionTarget::Figure(id) if figure_ids.contains(&id) => {
                    builder.figure_captions.push((id, index as u32));
                    is_context[index] = true;
                }
                _ => {}
            }
        }
    }
    let mut open: Option<Open> = None;
    let mut index = 0usize;
    while index < fragments.len() {
        let fragment = &fragments[index];
        let at = index as u32;
        if is_context[index] {
            index += 1;
            continue;
        }
        let (start, end) = (fragment.span.start_byte, fragment.span.end_byte);
        match fragment.block {
            BlockKind::Heading { .. } => {
                builder.flush(&mut open);
                open = Some(Open {
                    kind: ChunkKind::Prose,
                    fragments: vec![at],
                    start,
                    end,
                });
                index += 1;
            }
            BlockKind::Paragraph | BlockKind::Code | BlockKind::Caption { .. } => {
                let is_code = matches!(fragment.block, BlockKind::Code);
                let fits = open
                    .as_ref()
                    .is_some_and(|run| end - run.start <= config.max_bytes);
                if end - start > config.max_bytes {
                    builder.flush(&mut open);
                    if is_code {
                        builder.whole_unit(at, ChunkKind::Code, Vec::new())?;
                    } else {
                        builder.cut_paragraph(at, &mut open);
                    }
                } else {
                    if !fits {
                        builder.flush(&mut open);
                    }
                    match open.as_mut() {
                        Some(run) => {
                            run.fragments.push(at);
                            run.end = end;
                            if !is_code {
                                run.kind = ChunkKind::Prose;
                            }
                        }
                        None => {
                            open = Some(Open {
                                kind: if is_code {
                                    ChunkKind::Code
                                } else {
                                    ChunkKind::Prose
                                },
                                fragments: vec![at],
                                start,
                                end,
                            })
                        }
                    }
                }
                index += 1;
            }
            BlockKind::ListItem { .. } => {
                builder.flush(&mut open);
                let run = run_of(fragments, index, |b| {
                    matches!(b, BlockKind::ListItem { .. })
                });
                builder.list_run(&run)?;
                index += run.len();
            }
            BlockKind::TableRow { table, .. } => {
                builder.flush(&mut open);
                let run = run_of(
                    fragments,
                    index,
                    |b| matches!(b, BlockKind::TableRow { table: t, .. } if *t == table),
                );
                builder.table_run(table, &run)?;
                index += run.len();
            }
            BlockKind::FigureRef { figure } => {
                builder.flush(&mut open);
                let context = builder.captions(&builder.figure_captions, figure);
                builder.whole_unit(at, ChunkKind::Figure { figure }, context)?;
                index += 1;
            }
        }
    }
    builder.flush(&mut open);
    Ok(builder.chunks)
}

/// The indices of the consecutive fragments from `from` whose block satisfies `keep`,
/// skipping none: a run stops at the first fragment that does not.
fn run_of(fragments: &[Fragment], from: usize, keep: impl Fn(&BlockKind) -> bool) -> Vec<u32> {
    fragments[from..]
        .iter()
        .take_while(|fragment| keep(&fragment.block))
        .enumerate()
        .map(|(offset, _)| (from + offset) as u32)
        .collect()
}

/// A block of a Markdown source: its kind and its byte range in the source. A
/// heading's range is its title; a list item, paragraph, table row or code block's
/// range is its trimmed lines.
pub fn blocks_of_markdown(text: &str) -> Vec<(BlockKind, Range<usize>)> {
    let mut blocks: Vec<(BlockKind, Range<usize>)> = Vec::new();
    let mut table = 0u32;
    let mut figure = 0u32;
    let mut lines = Lines::new(text);
    // The open paragraph: the range of its lines so far.
    let mut paragraph: Option<Range<usize>> = None;
    // The open pipe table: its number and the next row number.
    let mut open_table: Option<(u32, u32)> = None;
    // The last list item's marker column, to fold its continuation lines.
    while let Some((start, line)) = lines.next() {
        let trimmed = line.trim();
        let flush = |paragraph: &mut Option<Range<usize>>,
                     blocks: &mut Vec<(BlockKind, Range<usize>)>,
                     figure: &mut u32| {
            if let Some(range) = paragraph.take() {
                push_paragraph(text, range, blocks, figure);
            }
        };
        if trimmed.is_empty() {
            flush(&mut paragraph, &mut blocks, &mut figure);
            open_table = None;
            continue;
        }
        if let Some((level, title)) = atx_heading(line) {
            flush(&mut paragraph, &mut blocks, &mut figure);
            open_table = None;
            let offset = title.as_ptr() as usize - text.as_ptr() as usize;
            blocks.push((BlockKind::Heading { level }, offset..offset + title.len()));
            continue;
        }
        if let Some(fence) = fence_of(trimmed) {
            flush(&mut paragraph, &mut blocks, &mut figure);
            open_table = None;
            let mut end = start + line.len();
            for (_, inner) in lines.by_ref() {
                end = inner.as_ptr() as usize - text.as_ptr() as usize + inner.len();
                if inner.trim().starts_with(fence) {
                    break;
                }
            }
            let first = start + (line.len() - line.trim_start().len());
            blocks.push((BlockKind::Code, first..text[..end].trim_end().len()));
            continue;
        }
        if let Some((depth, ordinal, body_start)) = list_marker(line) {
            flush(&mut paragraph, &mut blocks, &mut figure);
            open_table = None;
            let from = start + (line.len() - line.trim_start().len());
            let to = start + line.trim_end().len();
            if !line[body_start..].trim().is_empty() {
                blocks.push((BlockKind::ListItem { depth, ordinal }, from..to));
            }
            continue;
        }
        if trimmed.starts_with('|') || (trimmed.contains('|') && open_table.is_some()) {
            if is_delimiter_row(trimmed) {
                continue;
            }
            // A table opens at a pipe line followed by a delimiter row.
            let opens = open_table.is_some()
                || lines
                    .peek()
                    .is_some_and(|(_, next)| is_delimiter_row(next.trim()));
            if opens {
                flush(&mut paragraph, &mut blocks, &mut figure);
                let (id, row) = match open_table {
                    Some(state) => state,
                    None => {
                        table += 1;
                        (table, 0)
                    }
                };
                let first = start + (line.len() - line.trim_start().len());
                blocks.push((
                    BlockKind::TableRow {
                        table: id,
                        row,
                        header: row == 0,
                    },
                    first..start + line.trim_end().len(),
                ));
                open_table = Some((id, row + 1));
                continue;
            }
        }
        open_table = None;
        let first = start + (line.len() - line.trim_start().len());
        let last = start + line.trim_end().len();
        match paragraph.as_mut() {
            Some(range) => range.end = last,
            None => paragraph = Some(first..last),
        }
    }
    if let Some(range) = paragraph.take() {
        push_paragraph(text, range, &mut blocks, &mut figure);
    }
    blocks
}

/// A paragraph is a caption when it opens with `Table <n>:` or `Figure <n>:`
/// and a figure reference when it is one image; any other is running text.
fn push_paragraph(
    text: &str,
    range: Range<usize>,
    blocks: &mut Vec<(BlockKind, Range<usize>)>,
    figure: &mut u32,
) {
    let body = &text[range.clone()];
    if let Some(target) = caption_target(body) {
        blocks.push((BlockKind::Caption { target }, range));
    } else if is_image(body) {
        *figure += 1;
        blocks.push((BlockKind::FigureRef { figure: *figure }, range));
    } else {
        blocks.push((BlockKind::Paragraph, range));
    }
}

fn caption_target(body: &str) -> Option<CaptionTarget> {
    for (word, make) in [
        ("Table", CaptionTarget::Table as fn(u32) -> CaptionTarget),
        ("Figure", CaptionTarget::Figure as fn(u32) -> CaptionTarget),
    ] {
        if let Some(rest) = body.strip_prefix(word).and_then(|r| r.strip_prefix(' ')) {
            let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
            if digits > 0 && rest[digits..].starts_with(':') {
                return rest[..digits].parse().ok().map(make);
            }
        }
    }
    None
}

fn is_image(body: &str) -> bool {
    body.starts_with("![") && body.ends_with(')') && body.contains("](") && !body.contains('\n')
}

/// The level and title of an ATX heading line (up to three spaces of indent).
fn atx_heading(line: &str) -> Option<(u8, &str)> {
    let trimmed = line.trim_start_matches(' ');
    let level = trimmed.bytes().take_while(|b| *b == b'#').count();
    if !(1..=6).contains(&level) || line.len() - trimmed.len() > 3 {
        return None;
    }
    let rest = &trimmed[level..];
    if !(rest.is_empty() || rest.starts_with(' ') || rest.starts_with('\t')) {
        return None;
    }
    let title = rest.trim().trim_end_matches('#').trim_end();
    if title.is_empty() {
        return None;
    }
    Some((level as u8, title))
}

/// The fence marker (three backticks or tildes) a line opens a code block with.
fn fence_of(trimmed: &str) -> Option<&'static str> {
    if trimmed.starts_with("```") {
        Some("```")
    } else if trimmed.starts_with("~~~") {
        Some("~~~")
    } else {
        None
    }
}

/// `(depth, ordinal, body offset)` of a list item line: `-`, `*`, `+` or `<n>.`;
/// depth is the indentation in steps of 2, at most 8.
fn list_marker(line: &str) -> Option<(u8, Option<u32>, usize)> {
    let indent = line.len() - line.trim_start().len();
    let rest = &line[indent..];
    let depth = (indent / 2).min(8) as u8;
    for marker in ["- ", "* ", "+ "] {
        if rest.starts_with(marker) {
            return Some((depth, None, indent + marker.len()));
        }
    }
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    if digits > 0 && digits <= 9 && rest[digits..].starts_with(". ") {
        return Some((depth, rest[..digits].parse().ok(), indent + digits + 2));
    }
    None
}

/// Whether a line is the delimiter row of a pipe table: `-`, `:`, `|` and spaces.
fn is_delimiter_row(trimmed: &str) -> bool {
    trimmed.contains('-')
        && trimmed.contains('|')
        && trimmed.chars().all(|c| matches!(c, '-' | ':' | '|' | ' '))
}

/// Lines of a text with their start offsets and no line terminator.
struct Lines<'a> {
    text: &'a str,
    offset: usize,
}

impl<'a> Lines<'a> {
    fn new(text: &'a str) -> Self {
        Self { text, offset: 0 }
    }

    fn peek(&self) -> Option<(usize, &'a str)> {
        Self {
            text: self.text,
            offset: self.offset,
        }
        .next()
    }
}

impl<'a> Iterator for Lines<'a> {
    type Item = (usize, &'a str);

    fn next(&mut self) -> Option<Self::Item> {
        if self.offset >= self.text.len() {
            return None;
        }
        let rest = &self.text[self.offset..];
        let end = rest.find('\n').unwrap_or(rest.len());
        let line = rest[..end].trim_end_matches('\r');
        let start = self.offset;
        self.offset += (end + 1).min(rest.len());
        Some((start, line))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: MEDULLA-INGEST-WORKER-R920.1
    #[test]
    fn chunk_types_round_trip_and_bad_knobs_refuse() {
        let chunk = StructuredChunk {
            span: ChunkSpan {
                ordinal: 0,
                heading_path: vec!["Results".into()],
                start_byte: 0,
                end_byte: 10,
                start_char: 0,
                end_char: 10,
            },
            kind: ChunkKind::Table {
                table: 1,
                first_row: 1,
                last_row: 40,
            },
            fragments: vec![1, 2],
            context: vec![ChunkContext {
                role: ContextRole::TableHeader,
                span: ChunkSpan {
                    ordinal: 0,
                    heading_path: Vec::new(),
                    start_byte: 0,
                    end_byte: 4,
                    start_char: 0,
                    end_char: 4,
                },
                text: "head".into(),
            }],
            oversize: false,
        };
        let json = serde_json::to_string(&chunk).unwrap();
        assert_eq!(
            serde_json::from_str::<StructuredChunk>(&json).unwrap(),
            chunk
        );
        for block in [
            BlockKind::Heading { level: 3 },
            BlockKind::Paragraph,
            BlockKind::ListItem {
                depth: 8,
                ordinal: Some(2),
            },
            BlockKind::TableRow {
                table: 1,
                row: 0,
                header: true,
            },
            BlockKind::Caption {
                target: CaptionTarget::Figure(2),
            },
            BlockKind::FigureRef { figure: 2 },
            BlockKind::Code,
        ] {
            let json = serde_json::to_string(&block).unwrap();
            assert_eq!(serde_json::from_str::<BlockKind>(&json).unwrap(), block);
            assert!(block.is_valid());
        }
        assert!(!BlockKind::Heading { level: 7 }.is_valid());
        assert!(!BlockKind::ListItem {
            depth: 9,
            ordinal: None
        }
        .is_valid());

        let good = StructuredChunking::default();
        good.validate().unwrap();
        for bad in [
            StructuredChunking {
                min_bytes: good.max_bytes,
                ..good
            },
            StructuredChunking {
                overlap_bytes: good.max_bytes / 2,
                ..good
            },
            StructuredChunking {
                hard_max_bytes: good.max_bytes - 1,
                ..good
            },
            StructuredChunking {
                table_rows_max: 0,
                ..good
            },
        ] {
            assert_eq!(bad.validate().unwrap_err().code, CHUNK_CONFIG_INVALID);
        }
    }

    // spec: MEDULLA-INGEST-WORKER-R920.3
    #[test]
    fn markdown_blocks_follow_the_line_grammar() {
        let text = "# Results\n\nBody line one\nline two\n\n- one\n  - nested\n2. second\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n```\ncode\n\nmore\n```\n\nTable 1: Totals\n\n![chart](c.png)\n";
        let blocks = blocks_of_markdown(text);
        let shown: Vec<(BlockKind, &str)> = blocks
            .iter()
            .map(|(kind, range)| (*kind, &text[range.clone()]))
            .collect();
        assert_eq!(
            shown,
            vec![
                (BlockKind::Heading { level: 1 }, "Results"),
                (BlockKind::Paragraph, "Body line one\nline two"),
                (
                    BlockKind::ListItem {
                        depth: 0,
                        ordinal: None
                    },
                    "- one"
                ),
                (
                    BlockKind::ListItem {
                        depth: 1,
                        ordinal: None
                    },
                    "- nested"
                ),
                (
                    BlockKind::ListItem {
                        depth: 0,
                        ordinal: Some(2)
                    },
                    "2. second"
                ),
                (
                    BlockKind::TableRow {
                        table: 1,
                        row: 0,
                        header: true
                    },
                    "| a | b |"
                ),
                (
                    BlockKind::TableRow {
                        table: 1,
                        row: 1,
                        header: false
                    },
                    "| 1 | 2 |"
                ),
                (BlockKind::Code, "```\ncode\n\nmore\n```"),
                (
                    BlockKind::Caption {
                        target: CaptionTarget::Table(1)
                    },
                    "Table 1: Totals"
                ),
                (BlockKind::FigureRef { figure: 1 }, "![chart](c.png)"),
            ]
        );
    }
}
