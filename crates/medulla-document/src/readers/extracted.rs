//! Spans over extracted text (MEDULLA-INGEST-WORKER-R700.7).
//!
//! A format whose bytes are not text has no source byte range to cite, so its
//! fragment spans address the extracted text: the texts of the kept fragments, in
//! order, joined by one `\n`. The joiner is the one `normalize_record` uses, so a
//! span also addresses the document text the atoms are cut from.

use medulla_method_contract::contract::Digest256;
use medulla_modality::artifact::ModalityKind;

use crate::fragment::{BlockKind, Fragment, ReaderError};
use crate::processing::ChunkSpan;

/// One unit of text a format reader pulled out of its source: a page, a
/// paragraph, a sheet row or a message part.
pub(super) struct ExtractedUnit {
    /// The unit text; a unit that is empty after `trim()` produces no fragment.
    pub text: String,
    /// The headings that enclose the unit, outermost first.
    pub heading_path: Vec<String>,
    /// The 1-based page (or slide) and the page count, for `Fragment::on_page`.
    pub page: Option<(u32, u32)>,
    /// The structural block the unit holds (MEDULLA-INGEST-WORKER-R920.3).
    pub block: BlockKind,
}

/// The headings that enclose the current unit, outermost first.
#[derive(Default)]
pub(super) struct HeadingStack(Vec<(u8, String)>);

impl HeadingStack {
    /// Enter a heading of `level`; it closes every heading of the same or a deeper level.
    pub fn enter(&mut self, level: u8, title: &str) -> Vec<String> {
        while self.0.last().is_some_and(|(open, _)| *open >= level) {
            self.0.pop();
        }
        self.0.push((level, title.to_string()));
        self.path()
    }

    /// The titles of the open headings.
    pub fn path(&self) -> Vec<String> {
        self.0.iter().map(|(_, title)| title.clone()).collect()
    }

    /// Close every heading, as at a slide boundary. The only caller is the
    /// ooxml reader (slide boundaries); without `reader-ooxml` it is unused.
    #[cfg_attr(not(feature = "reader-ooxml"), allow(dead_code))]
    pub fn clear(&mut self) {
        self.0.clear();
    }
}

/// The fragments of `units`: every unit with text becomes one fragment whose
/// span addresses the `\n`-joined text of the kept fragments.
pub(super) fn extracted_fragments(
    source: Digest256,
    units: Vec<ExtractedUnit>,
    modality: ModalityKind,
) -> Result<Vec<Fragment>, ReaderError> {
    let mut fragments = Vec::new();
    let mut byte_offset = 0usize;
    let mut char_offset = 0usize;
    for unit in units {
        if unit.text.trim().is_empty() {
            continue;
        }
        let chars = unit.text.chars().count();
        let span = ChunkSpan {
            ordinal: fragments.len() as u32,
            heading_path: unit.heading_path,
            start_byte: byte_offset,
            end_byte: byte_offset + unit.text.len(),
            start_char: char_offset,
            end_char: char_offset + chars,
        };
        byte_offset += unit.text.len() + 1;
        char_offset += chars + 1;
        let fragment = Fragment::new(source, span, unit.text, modality)?.with_block(unit.block)?;
        fragments.push(match unit.page {
            Some((page, count)) => fragment.on_page(page, count)?,
            None => fragment,
        });
    }
    Ok(fragments)
}
