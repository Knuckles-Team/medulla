//! Office Open XML wordprocessing and presentation packages
//! (MEDULLA-INGEST-WORKER-R700.8): one fragment per non-empty paragraph.

use std::collections::BTreeMap;
use std::io::Cursor;

use medulla_modality::artifact::ModalityKind;
use medulla_types_contract::contract::Digest256;
use quick_xml::events::Event;
use zip::ZipArchive;

use super::extracted::{extracted_fragments, ExtractedUnit, HeadingStack};
use super::package::{
    corrupt, local_attribute, read_part, refuse_encrypted_entries, resolve_path, walk_elements,
    zip_error,
};
use super::{is_compound_file, ReaderLimits, READER_ENCRYPTED};
use crate::fragment::{BlockKind, CaptionTarget, Fragment, ReadDocument, Reader, ReaderError};
use medulla_source_types_machine::source_document::{visual_unit_id, VisualKind, VisualUnit};

const WORD_TYPE: &str = "application/vnd.openxmlformats-officedocument.wordprocessingml.document";
const PRESENTATION_TYPE: &str =
    "application/vnd.openxmlformats-officedocument.presentationml.presentation";
const WORD_PART: &str = "word/document.xml";
const SLIDE_PREFIX: &str = "ppt/slides/slide";
const SLIDE_SUFFIX: &str = ".xml";

/// Which package family a reader instance reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum OoxmlKind {
    Word,
    Presentation,
}

/// Reads wordprocessing or presentation packages. A reader receives no media
/// type, so each family has its own instance.
pub(super) struct OoxmlReader {
    limits: ReaderLimits,
    kind: OoxmlKind,
}

impl OoxmlReader {
    pub(super) fn word(limits: ReaderLimits) -> Self {
        Self {
            limits,
            kind: OoxmlKind::Word,
        }
    }

    pub(super) fn presentation(limits: ReaderLimits) -> Self {
        Self {
            limits,
            kind: OoxmlKind::Presentation,
        }
    }
}

/// The number `N` of a part named `ppt/slides/slide<N>.xml`.
fn slide_number(name: &str) -> Option<u32> {
    name.strip_prefix(SLIDE_PREFIX)?
        .strip_suffix(SLIDE_SUFFIX)?
        .parse()
        .ok()
}

/// The package family a part belongs to.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Family {
    Word,
    Presentation,
}

/// Counters and headings that run across the parts of one document.
#[derive(Default)]
struct Context {
    headings: HeadingStack,
    tables: u32,
    figures: u32,
}

/// One paragraph being read.
#[derive(Default)]
struct Paragraph {
    text: String,
    style: Option<String>,
    level: Option<u8>,
    numbered: bool,
    drawing: bool,
}

/// One table row being read.
#[derive(Default)]
struct Row {
    cells: Vec<String>,
    header: bool,
}

/// The heading level a paragraph style names: `Title` is 1, `Heading1` to `Heading6` are 1 to 6.
fn style_level(style: &str) -> Option<u8> {
    if style.eq_ignore_ascii_case("title") {
        return Some(1);
    }
    let head = style.get(..7)?;
    if !head.eq_ignore_ascii_case("heading") {
        return None;
    }
    style[7..]
        .parse::<u8>()
        .ok()
        .filter(|level| (1..=6).contains(level))
}

/// The value of the attribute named `key` on `start`.
fn attribute(start: &quick_xml::events::BytesStart<'_>, key: &str) -> Option<String> {
    start
        .attributes()
        .flatten()
        .find(|attribute| attribute.key.as_ref() == key.as_bytes())
        .and_then(|attribute| {
            attribute
                .normalized_value(quick_xml::XmlVersion::Implicit1_0)
                .ok()
        })
        .map(|value| value.into_owned())
}

/// The typed units of one XML part (MEDULLA-INGEST-WORKER-R920.3): paragraphs as
/// headings, list items, captions, figure references or running text, and table
/// rows with their cells joined by tabs.
fn units_of_part(
    part: &[u8],
    family: Family,
    page: Option<(u32, u32)>,
    context: &mut Context,
) -> Result<Vec<ExtractedUnit>, ReaderError> {
    let prefix = if family == Family::Word { "w" } else { "a" };
    let paragraph = format!("{prefix}:p");
    let text = format!("{prefix}:t");
    let tab = format!("{prefix}:tab");
    let line_break = format!("{prefix}:br");
    let properties = format!("{prefix}:pPr");
    let table = format!("{prefix}:tbl");
    let row = format!("{prefix}:tr");
    let cell = format!("{prefix}:tc");
    let mut reader = quick_xml::Reader::from_reader(part);
    let mut units: Vec<ExtractedUnit> = Vec::new();
    let mut captions: Vec<usize> = Vec::new();
    let mut current: Option<Paragraph> = None;
    let mut in_text = false;
    let mut in_properties = 0usize;
    let mut depth = 0usize;
    let mut rows: Vec<Row> = Vec::new();
    let mut open_row: Option<Row> = None;
    let mut open_cell: Option<String> = None;
    let mut title_shape = false;
    loop {
        let event = reader
            .read_event()
            .map_err(|error| corrupt(error.to_string()))?;
        let (start, is_start) = match &event {
            Event::Start(start) => (Some(start), true),
            Event::Empty(start) => (Some(start), false),
            _ => (None, false),
        };
        if let Some(start) = start {
            let qname = start.name();
            let name = qname.as_ref();
            if let Some(open) = current.as_mut() {
                match name {
                    b"w:pStyle" => open.style = attribute(start, "w:val"),
                    b"w:numPr" => open.numbered = true,
                    b"w:ilvl" => {
                        open.level = attribute(start, "w:val").and_then(|v| v.parse().ok())
                    }
                    b"w:drawing" => open.drawing = true,
                    _ if name == properties.as_bytes() && family == Family::Presentation => {
                        if let Some(level) = attribute(start, "lvl").and_then(|v| v.parse().ok()) {
                            open.level = Some(level);
                            open.numbered = true;
                        }
                    }
                    _ => {}
                }
            }
            match name {
                b"w:tblHeader" => {
                    if let Some(open) = open_row.as_mut() {
                        open.header = true;
                    }
                }
                b"p:ph" => {
                    title_shape = matches!(
                        attribute(start, "type").as_deref(),
                        Some("title" | "ctrTitle")
                    );
                }
                _ => {}
            }
            if name == table.as_bytes() && is_start {
                depth += 1;
                if depth == 1 {
                    context.tables += 1;
                    rows.clear();
                }
            } else if name == row.as_bytes() && is_start && depth == 1 {
                open_row = Some(Row::default());
            } else if name == cell.as_bytes() && is_start && depth == 1 {
                open_cell = Some(String::new());
            }
        }
        match event {
            Event::Eof => break,
            Event::Start(start) => {
                let name = start.name();
                let name = name.as_ref();
                if name == paragraph.as_bytes() {
                    current = Some(Paragraph::default());
                } else if name == properties.as_bytes() {
                    in_properties += 1;
                } else if name == text.as_bytes() {
                    in_text = true;
                } else if let Some(open) = current.as_mut() {
                    add_break(name, &tab, &line_break, in_properties, &mut open.text);
                }
            }
            Event::Empty(start) => {
                if let Some(open) = current.as_mut() {
                    add_break(
                        start.name().as_ref(),
                        &tab,
                        &line_break,
                        in_properties,
                        &mut open.text,
                    );
                }
            }
            Event::End(end) => {
                let name = end.name();
                let name = name.as_ref();
                if name == paragraph.as_bytes() {
                    if let Some(done) = current.take() {
                        if depth > 0 {
                            if let Some(cell_text) = open_cell.as_mut() {
                                let body = done.text.trim();
                                if !body.is_empty() {
                                    if !cell_text.is_empty() {
                                        cell_text.push(' ');
                                    }
                                    cell_text.push_str(body);
                                }
                            }
                        } else {
                            let at = units.len();
                            if let Some(unit) = paragraph_unit(done, title_shape, page, context) {
                                if matches!(unit.block, BlockKind::Caption { .. }) {
                                    captions.push(at);
                                }
                                units.push(unit);
                            }
                        }
                    }
                } else if name == properties.as_bytes() {
                    in_properties = in_properties.saturating_sub(1);
                } else if name == text.as_bytes() {
                    in_text = false;
                } else if name == cell.as_bytes() && depth == 1 {
                    if let (Some(done), Some(open)) = (open_cell.take(), open_row.as_mut()) {
                        open.cells.push(done);
                    }
                } else if name == row.as_bytes() && depth == 1 {
                    rows.extend(open_row.take());
                } else if name == table.as_bytes() {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        table_units(&mut rows, family, page, context, &mut units);
                    }
                } else if name == b"p:sp" {
                    title_shape = false;
                }
            }
            Event::Text(content) if in_text => {
                if let Some(open) = current.as_mut() {
                    open.text.push_str(
                        &content
                            .decode()
                            .map_err(|error| corrupt(error.to_string()))?,
                    );
                }
            }
            Event::CData(content) if in_text => {
                if let Some(open) = current.as_mut() {
                    open.text.push_str(
                        &content
                            .decode()
                            .map_err(|error| corrupt(error.to_string()))?,
                    );
                }
            }
            Event::GeneralRef(reference) if in_text => {
                if let Some(open) = current.as_mut() {
                    push_reference(&mut open.text, &reference)?;
                }
            }
            _ => {}
        }
    }
    resolve_captions(&mut units, &captions);
    Ok(units)
}

/// The unit of one paragraph outside a table, or `None` when it holds nothing.
fn paragraph_unit(
    done: Paragraph,
    title_shape: bool,
    page: Option<(u32, u32)>,
    context: &mut Context,
) -> Option<ExtractedUnit> {
    let body = done.text.trim().to_string();
    let heading = done.style.as_deref().and_then(style_level);
    let (text, block) = if done.drawing {
        context.figures += 1;
        let figure = context.figures;
        let text = if body.is_empty() {
            format!("[figure {figure}]")
        } else {
            body
        };
        (text, BlockKind::FigureRef { figure })
    } else if body.is_empty() {
        return None;
    } else if let Some(level) = heading {
        (body, BlockKind::Heading { level })
    } else if title_shape {
        (body, BlockKind::Heading { level: 1 })
    } else if done.numbered {
        let depth = done.level.unwrap_or(0).min(8);
        (
            body,
            BlockKind::ListItem {
                depth,
                ordinal: None,
            },
        )
    } else if done.style.as_deref() == Some("Caption") {
        // The target is resolved once the neighbouring blocks are known.
        (
            body,
            BlockKind::Caption {
                target: CaptionTarget::Table(0),
            },
        )
    } else {
        (body, BlockKind::Paragraph)
    };
    let heading_path = match block {
        BlockKind::Heading { level } => context.headings.enter(level, &text),
        _ => context.headings.path(),
    };
    Some(ExtractedUnit {
        text,
        heading_path,
        page,
        block,
    })
}

/// The row units of a finished table. A row is a header when it carries the header
/// flag, or when it is the first row and no row carries the flag; a presentation
/// table's first row is its header.
fn table_units(
    rows: &mut Vec<Row>,
    family: Family,
    page: Option<(u32, u32)>,
    context: &Context,
    units: &mut Vec<ExtractedUnit>,
) {
    let flagged = family == Family::Word && rows.iter().any(|row| row.header);
    let mut emitted = 0u32;
    for row in rows.drain(..) {
        if row.cells.iter().all(|cell| cell.is_empty()) {
            continue;
        }
        let header = row.header || (!flagged && emitted == 0);
        units.push(ExtractedUnit {
            text: row.cells.join("\t"),
            heading_path: context.headings.path(),
            page,
            block: BlockKind::TableRow {
                table: context.tables,
                row: emitted,
                header,
            },
        });
        emitted += 1;
    }
}

/// Point each caption at the table or figure next to it: the block before it, else
/// the block after it; a caption with neither is running text.
fn resolve_captions(units: &mut [ExtractedUnit], captions: &[usize]) {
    for &at in captions {
        let target_of = |unit: &ExtractedUnit| match unit.block {
            BlockKind::TableRow { table, .. } => Some(CaptionTarget::Table(table)),
            BlockKind::FigureRef { figure } => Some(CaptionTarget::Figure(figure)),
            _ => None,
        };
        let before = at
            .checked_sub(1)
            .and_then(|i| units.get(i))
            .and_then(target_of);
        let after = units.get(at + 1).and_then(target_of);
        units[at].block = match before.or(after) {
            Some(target) => BlockKind::Caption { target },
            None => BlockKind::Paragraph,
        };
    }
}

/// A tab inside a paragraph adds `\t` (a tab-stop definition inside the
/// paragraph properties is not text), a break adds `\n`.
fn add_break(name: &[u8], tab: &str, line_break: &str, in_properties: usize, open: &mut String) {
    if name == tab.as_bytes() && in_properties == 0 {
        open.push('\t');
    } else if name == line_break.as_bytes() {
        open.push('\n');
    }
}

/// Resolve one character or predefined entity reference.
fn push_reference(
    open: &mut String,
    reference: &quick_xml::events::BytesRef<'_>,
) -> Result<(), ReaderError> {
    if let Some(character) = reference
        .resolve_char_ref()
        .map_err(|error| corrupt(error.to_string()))?
    {
        open.push(character);
        return Ok(());
    }
    match &**reference {
        b"lt" => open.push('<'),
        b"gt" => open.push('>'),
        b"amp" => open.push('&'),
        b"quot" => open.push('"'),
        b"apos" => open.push('\''),
        other => {
            return Err(corrupt(format!(
                "unknown entity &{};",
                String::from_utf8_lossy(other)
            )))
        }
    }
    Ok(())
}

/// The pictures of one page or slide: its number, the `r:embed` ids, and the relationship targets.
type PagePictures = (Option<u32>, Vec<String>, BTreeMap<String, String>);

/// The relationship targets of `rels_name`, by relationship id, resolved against the
/// directory of the part the relationships belong to.
fn relationship_targets(
    archive: &mut ZipArchive<Cursor<&[u8]>>,
    rels_name: &str,
    base: &str,
    limits: &ReaderLimits,
    total: &mut usize,
) -> Result<BTreeMap<String, String>, ReaderError> {
    let mut targets = BTreeMap::new();
    if archive.by_name(rels_name).is_err() {
        return Ok(targets);
    }
    let part = read_part(archive, rels_name, limits, total)?;
    walk_elements(&part, |name, start| {
        if name == "Relationship" {
            if let (Some(id), Some(target)) = (
                local_attribute(start, "Id"),
                local_attribute(start, "Target"),
            ) {
                // An absolute target names a package root path, a relative one the part's directory.
                let resolved = match target.strip_prefix('/') {
                    Some(root) => resolve_path("", root),
                    None => resolve_path(base, &target),
                };
                targets.insert(id, resolved);
            }
        }
    })?;
    Ok(targets)
}

/// The `r:embed` ids of the pictures of `part`, in document order.
fn picture_embeds(part: &[u8]) -> Result<Vec<String>, ReaderError> {
    let mut embeds = Vec::new();
    walk_elements(part, |name, start| {
        if name == "blip" {
            if let Some(id) = local_attribute(start, "embed") {
                embeds.push(id);
            }
        }
    })?;
    Ok(embeds)
}

/// One `Figure` unit per picture of a part; the caption of word figure `n` is the text of
/// the `Caption` block that targets it.
fn figure_units(
    source: Digest256,
    embeds: &[String],
    targets: &BTreeMap<String, String>,
    page: Option<u32>,
    first_ordinal: u32,
    captions: &BTreeMap<u32, String>,
    first_figure: u32,
) -> Vec<VisualUnit> {
    embeds
        .iter()
        .enumerate()
        .map(|(index, id)| VisualUnit {
            unit_id: visual_unit_id(source, page, first_ordinal + index as u32),
            page,
            kind: VisualKind::Figure,
            region: None,
            caption: captions.get(&(first_figure + index as u32)).cloned(),
            media_part: targets.get(id).cloned(),
        })
        .collect()
}

/// The text of each `Caption` block, by the figure it targets.
fn figure_captions(fragments: &[Fragment]) -> BTreeMap<u32, String> {
    fragments
        .iter()
        .filter_map(|fragment| match fragment.block {
            BlockKind::Caption {
                target: CaptionTarget::Figure(figure),
            } => Some((figure, fragment.text.clone())),
            _ => None,
        })
        .collect()
}

impl Reader for OoxmlReader {
    fn media_types(&self) -> &'static [&'static str] {
        match self.kind {
            OoxmlKind::Word => &[WORD_TYPE],
            OoxmlKind::Presentation => &[PRESENTATION_TYPE],
        }
    }

    fn read(&self, source: Digest256, bytes: &[u8]) -> Result<Vec<Fragment>, ReaderError> {
        Ok(self.read_document(source, bytes)?.fragments)
    }

    fn read_document(&self, source: Digest256, bytes: &[u8]) -> Result<ReadDocument, ReaderError> {
        self.limits.check_size(bytes)?;
        if is_compound_file(bytes) {
            return Err(ReaderError {
                code: READER_ENCRYPTED,
                detail: "ooxml package is an encrypted compound file".into(),
            });
        }
        let mut archive = ZipArchive::new(Cursor::new(bytes)).map_err(zip_error)?;
        refuse_encrypted_entries(&mut archive)?;
        let mut total = 0usize;
        let mut units: Vec<ExtractedUnit> = Vec::new();
        let mut context = Context::default();
        let mut pictures: Vec<PagePictures> = Vec::new();
        match self.kind {
            OoxmlKind::Word => {
                let part = read_part(&mut archive, WORD_PART, &self.limits, &mut total)?;
                units = units_of_part(&part, Family::Word, None, &mut context)?;
                let embeds = picture_embeds(&part)?;
                if !embeds.is_empty() {
                    let targets = relationship_targets(
                        &mut archive,
                        "word/_rels/document.xml.rels",
                        "word/",
                        &self.limits,
                        &mut total,
                    )?;
                    pictures.push((None, embeds, targets));
                }
            }
            OoxmlKind::Presentation => {
                let mut slides: Vec<(u32, String)> = archive
                    .file_names()
                    .filter_map(|name| {
                        // A part whose name is not valid text cannot be a slide part.
                        let name = name.ok()?;
                        slide_number(&name).map(|n| (n, name.into_owned()))
                    })
                    .collect();
                slides.sort();
                if slides.is_empty() {
                    return Err(corrupt("the package holds no slide part"));
                }
                let slide_count = slides.len() as u32;
                for (position, (_, name)) in slides.iter().enumerate() {
                    let part = read_part(&mut archive, name, &self.limits, &mut total)?;
                    context.headings.clear();
                    units.extend(units_of_part(
                        &part,
                        Family::Presentation,
                        Some((position as u32 + 1, slide_count)),
                        &mut context,
                    )?);
                    let embeds = picture_embeds(&part)?;
                    if !embeds.is_empty() {
                        let (directory, file) = name.rsplit_once('/').unwrap_or(("", name));
                        let targets = relationship_targets(
                            &mut archive,
                            &format!("{directory}/_rels/{file}.rels"),
                            &format!("{directory}/"),
                            &self.limits,
                            &mut total,
                        )?;
                        pictures.push((Some(position as u32 + 1), embeds, targets));
                    }
                }
            }
        }
        let fragments = extracted_fragments(source, units, ModalityKind::Document)?;
        let captions = figure_captions(&fragments);
        let mut visual_units = Vec::new();
        let mut first_figure = 1;
        for (page, embeds, targets) in &pictures {
            visual_units.extend(figure_units(
                source,
                embeds,
                targets,
                *page,
                // Ordinals count the page's pictures; a word document is one unpaged run.
                0,
                &captions,
                first_figure,
            ));
            first_figure += embeds.len() as u32;
        }
        Ok(ReadDocument {
            fragments,
            visual_units,
        })
    }
}
