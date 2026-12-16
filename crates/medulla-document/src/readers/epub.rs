//! `application/epub+zip` (MEDULLA-INGEST-WORKER-R700.11): the reading order of an
//! EPUB, each chapter read through the HTML reader.

use std::collections::BTreeMap;
use std::io::Cursor;

use medulla_modality::artifact::ModalityKind;
use medulla_types_contract::contract::Digest256;
use zip::ZipArchive;

use super::extracted::{extracted_fragments, ExtractedUnit};
use super::html::{image_captions, read_blocks, shift_block, units_of};
use super::package::{
    corrupt, local_attribute as attribute, read_part, resolve_path, walk_elements as walk,
    zip_error,
};
use super::{ReaderLimits, READER_ENCRYPTED};
use crate::fragment::Fragment;
use crate::fragment::{BlockKind, ReadDocument, Reader, ReaderError};
use medulla_source_types_machine::source_document::{visual_unit_id, VisualKind, VisualUnit};

const CONTAINER: &str = "META-INF/container.xml";
const ENCRYPTION: &str = "META-INF/encryption.xml";
/// The two algorithms that only obfuscate a font; every other one encrypts.
const FONT_OBFUSCATION: [&str; 2] = [
    "http://www.idpf.org/2008/embedding",
    "http://ns.adobe.com/pdf/enc#RC",
];

/// Reads an EPUB package.
pub(super) struct EpubReader {
    limits: ReaderLimits,
}

impl EpubReader {
    pub(super) fn new(limits: ReaderLimits) -> Self {
        Self { limits }
    }
}

/// Refuse a package that encrypts a resource; a font obfuscation is not encryption.
fn refuse_encryption(part: &[u8]) -> Result<(), ReaderError> {
    let mut algorithm: Option<String> = None;
    let mut refused: Option<String> = None;
    walk(part, |name, start| match name {
        "EncryptedData" => algorithm = None,
        "EncryptionMethod" => algorithm = attribute(start, "Algorithm"),
        "CipherReference" => {
            let encrypts = algorithm
                .as_deref()
                .is_some_and(|algorithm| !FONT_OBFUSCATION.contains(&algorithm));
            if encrypts && refused.is_none() {
                refused = Some(attribute(start, "URI").unwrap_or_default());
            }
        }
        _ => {}
    })?;
    match refused {
        Some(uri) => Err(ReaderError {
            code: READER_ENCRYPTED,
            detail: format!("epub resource {uri} is encrypted"),
        }),
        None => Ok(()),
    }
}

/// The directory part of an archive path, with its trailing `/`, or empty.
fn directory(path: &str) -> &str {
    path.rfind('/').map_or("", |at| &path[..=at])
}

/// The spine of a package document as archive paths in reading order.
fn spine(package: &[u8], package_path: &str) -> Result<Vec<String>, ReaderError> {
    let mut manifest: BTreeMap<String, String> = BTreeMap::new();
    let mut order: Vec<String> = Vec::new();
    walk(package, |name, start| match name {
        "item" => {
            if let (Some(id), Some(href)) = (attribute(start, "id"), attribute(start, "href")) {
                manifest.insert(id, href);
            }
        }
        "itemref" => order.extend(attribute(start, "idref")),
        _ => {}
    })?;
    let base = directory(package_path);
    order
        .into_iter()
        .map(|id| {
            manifest
                .get(&id)
                .map(|href| resolve_path(base, href))
                .ok_or_else(|| corrupt(format!("spine item {id} is not in the manifest")))
        })
        .collect()
}

impl Reader for EpubReader {
    fn media_types(&self) -> &'static [&'static str] {
        &["application/epub+zip"]
    }

    fn read(&self, source: Digest256, bytes: &[u8]) -> Result<Vec<Fragment>, ReaderError> {
        Ok(self.read_document(source, bytes)?.fragments)
    }

    fn read_document(&self, source: Digest256, bytes: &[u8]) -> Result<ReadDocument, ReaderError> {
        self.limits.check_size(bytes)?;
        let mut archive = ZipArchive::new(Cursor::new(bytes)).map_err(zip_error)?;
        let mut total = 0usize;
        if archive.by_name(ENCRYPTION).is_ok() {
            let part = read_part(&mut archive, ENCRYPTION, &self.limits, &mut total)?;
            refuse_encryption(&part)?;
        }
        let container = read_part(&mut archive, CONTAINER, &self.limits, &mut total)?;
        let mut package_path: Option<String> = None;
        walk(&container, |name, start| {
            if name == "rootfile" && package_path.is_none() {
                package_path = attribute(start, "full-path");
            }
        })?;
        let package_path =
            package_path.ok_or_else(|| corrupt("container.xml names no package document"))?;
        let package = read_part(&mut archive, &package_path, &self.limits, &mut total)?;
        let chapters = spine(&package, &package_path)?;
        let length = chapters.len() as u32;
        let mut units: Vec<ExtractedUnit> = Vec::new();
        let mut visual_units: Vec<VisualUnit> = Vec::new();
        let (mut tables, mut figures) = (0u32, 0u32);
        for (position, path) in chapters.iter().enumerate() {
            let part = read_part(&mut archive, path, &self.limits, &mut total)?;
            let Some(mut document) = read_blocks(&part) else {
                continue;
            };
            let title = document
                .blocks
                .iter()
                .find(|block| matches!(block.block, BlockKind::Heading { .. }))
                .map(|block| block.text.clone())
                .or_else(|| document.title.clone())
                .unwrap_or_else(|| format!("chapter {}", position + 1));
            let page = Some((position as u32 + 1, length));
            let chapter_directory = directory(path);
            for (ordinal, (src, caption)) in image_captions(&document).into_iter().enumerate() {
                visual_units.push(VisualUnit {
                    unit_id: visual_unit_id(source, Some(position as u32 + 1), ordinal as u32),
                    page: Some(position as u32 + 1),
                    kind: VisualKind::Figure,
                    region: None,
                    caption,
                    media_part: Some(resolve_path(chapter_directory, &src)),
                });
            }
            for mut unit in units_of(std::mem::take(&mut document.blocks), &[], false) {
                if unit.heading_path.first() != Some(&title) {
                    unit.heading_path.insert(0, title.clone());
                }
                unit.page = page;
                unit.block = shift_block(unit.block, tables, figures);
                units.push(unit);
            }
            tables += document.tables;
            figures += document.figures;
        }
        Ok(ReadDocument {
            fragments: extracted_fragments(source, units, ModalityKind::Document)?,
            visual_units,
        })
    }
}
