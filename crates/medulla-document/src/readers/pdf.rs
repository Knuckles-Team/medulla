//! `application/pdf` (MEDULLA-INGEST-WORKER-R700.7): one fragment per page that
//! has a text layer.

use medulla_modality::artifact::ModalityKind;
use medulla_types_contract::contract::Digest256;

use std::collections::BTreeSet;

use super::extracted::{extracted_fragments, ExtractedUnit};
use super::{map_in_order, ReaderLimits, READER_CORRUPT, READER_ENCRYPTED};
use crate::fragment::{BlockKind, Fragment, ReadDocument, Reader, ReaderError};
use medulla_source_types_machine::source_document::{
    visual_unit_id, VisualKind, VisualRegion, VisualUnit,
};

/// The token a PDF trailer uses to name its encryption dictionary.
const ENCRYPT_TOKEN: &[u8] = b"/Encrypt";
/// How many trailing bytes are searched for the token when the load fails.
const TRAILER_WINDOW: usize = 1024;

/// Reads the text layer of every page.
pub(super) struct PdfReader {
    limits: ReaderLimits,
}

impl PdfReader {
    pub(super) fn new(limits: ReaderLimits) -> Self {
        Self { limits }
    }
}

fn encrypted() -> ReaderError {
    ReaderError {
        code: READER_ENCRYPTED,
        detail: "pdf trailer names an /Encrypt dictionary".into(),
    }
}

fn trailer_names_encrypt(bytes: &[u8]) -> bool {
    let tail = &bytes[bytes.len().saturating_sub(TRAILER_WINDOW)..];
    tail.windows(ENCRYPT_TOKEN.len())
        .any(|window| window == ENCRYPT_TOKEN)
}

/// A PDF transformation matrix `[a b c d e f]`.
type Matrix = [f64; 6];
const IDENTITY: Matrix = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

/// `m` applied first, then `ctm` (the `cm` operator premultiplies the current matrix).
fn concat(m: Matrix, ctm: Matrix) -> Matrix {
    [
        m[0] * ctm[0] + m[1] * ctm[2],
        m[0] * ctm[1] + m[1] * ctm[3],
        m[2] * ctm[0] + m[3] * ctm[2],
        m[2] * ctm[1] + m[3] * ctm[3],
        m[4] * ctm[0] + m[5] * ctm[2] + ctm[4],
        m[4] * ctm[1] + m[5] * ctm[3] + ctm[5],
    ]
}

fn number(object: &lopdf::Object) -> Option<f64> {
    match object {
        lopdf::Object::Integer(value) => Some(*value as f64),
        lopdf::Object::Real(value) => Some(f64::from(*value)),
        _ => None,
    }
}

/// The names of the image `XObject`s a page's resources declare.
fn image_names(document: &lopdf::Document, page: lopdf::ObjectId) -> BTreeSet<Vec<u8>> {
    let mut names = BTreeSet::new();
    let Ok((own, inherited)) = document.get_page_resources(page) else {
        return names;
    };
    let dictionaries = own.into_iter().cloned().chain(
        inherited
            .into_iter()
            .filter_map(|id| document.get_dictionary(id).ok().cloned()),
    );
    for resources in dictionaries {
        let Some(xobjects) = resources
            .get(b"XObject")
            .ok()
            .and_then(|object| document.dereference(object).ok())
            .and_then(|(_, object)| object.as_dict().ok())
        else {
            continue;
        };
        for (name, object) in xobjects {
            let is_image = document
                .dereference(object)
                .ok()
                .and_then(|(_, object)| object.as_stream().ok())
                .and_then(|stream| stream.dict.get(b"Subtype").ok())
                .and_then(|subtype| subtype.as_name().ok())
                .is_some_and(|subtype| subtype == b"Image");
            if is_image {
                names.insert(name.clone());
            }
        }
    }
    names
}

/// The images a page draws, in drawing order, each with its region when the matrix
/// before the `Do` is a pure scale and translate.
fn drawn_images(
    document: &lopdf::Document,
    page: lopdf::ObjectId,
    number_of_page: u32,
) -> Vec<Option<VisualRegion>> {
    let names = image_names(document, page);
    if names.is_empty() {
        return Vec::new();
    }
    let Ok(content) = document.get_and_decode_page_content(page) else {
        // The content stream cannot be decoded; the page still draws its declared images.
        return names.iter().map(|_| None).collect();
    };
    let mut stack: Vec<Matrix> = Vec::new();
    let mut ctm = IDENTITY;
    let mut drawn = Vec::new();
    for operation in &content.operations {
        match operation.operator.as_str() {
            "q" => stack.push(ctm),
            "Q" => ctm = stack.pop().unwrap_or(IDENTITY),
            "cm" => {
                let values: Vec<f64> = operation.operands.iter().filter_map(number).collect();
                if let Ok(m) = <Matrix>::try_from(values) {
                    ctm = concat(m, ctm);
                }
            }
            "Do" => {
                let Some(name) = operation
                    .operands
                    .first()
                    .and_then(|object| object.as_name().ok())
                else {
                    continue;
                };
                if names.contains(name) {
                    let pure = ctm[1] == 0.0 && ctm[2] == 0.0;
                    drawn.push(pure.then_some(VisualRegion {
                        page: number_of_page,
                        x: ctm[4],
                        y: ctm[5],
                        width: ctm[0],
                        height: ctm[3],
                    }));
                }
            }
            _ => {}
        }
    }
    drawn
}

impl Reader for PdfReader {
    fn media_types(&self) -> &'static [&'static str] {
        &["application/pdf"]
    }

    fn read(&self, source: Digest256, bytes: &[u8]) -> Result<Vec<Fragment>, ReaderError> {
        Ok(self.read_document(source, bytes)?.fragments)
    }

    fn read_document(&self, source: Digest256, bytes: &[u8]) -> Result<ReadDocument, ReaderError> {
        self.limits.check_size(bytes)?;
        let document = match lopdf::Document::load_mem(bytes) {
            Ok(document) => document,
            Err(error) => {
                if trailer_names_encrypt(bytes) {
                    return Err(encrypted());
                }
                return Err(ReaderError {
                    code: READER_CORRUPT,
                    detail: error.to_string(),
                });
            }
        };
        if document.is_encrypted() {
            return Err(encrypted());
        }
        let page_numbers: Vec<u32> = document.get_pages().keys().copied().collect();
        let page_count = page_numbers.len() as u32;
        let texts = map_in_order(&page_numbers, &self.limits, |&page| {
            document
                .extract_text(&[page])
                .map(|text| text.replace("\r\n", "\n").trim().to_string())
                .map_err(|error| ReaderError {
                    code: READER_CORRUPT,
                    detail: format!("page {page}: {error}"),
                })
        })?;
        let pages = document.get_pages();
        let mut visual_units = Vec::new();
        for (page, text) in page_numbers.iter().zip(&texts) {
            let Some(&page_id) = pages.get(page) else {
                continue;
            };
            let images = drawn_images(&document, page_id, *page);
            let (kind, images) = if text.is_empty() && !images.is_empty() {
                // One unit for the whole page: the worker reads the page, not each image.
                (VisualKind::ImageOnlyPage, vec![None])
            } else {
                (VisualKind::Figure, images)
            };
            for (ordinal, region) in images.into_iter().enumerate() {
                visual_units.push(VisualUnit {
                    unit_id: visual_unit_id(source, Some(*page), ordinal as u32),
                    page: Some(*page),
                    kind,
                    region,
                    caption: None,
                    media_part: None,
                });
            }
        }
        let units = page_numbers
            .into_iter()
            .zip(texts)
            .map(|(page, text)| ExtractedUnit {
                text,
                heading_path: Vec::new(),
                page: Some((page, page_count)),
                block: BlockKind::Paragraph,
            })
            .collect();
        Ok(ReadDocument {
            fragments: extracted_fragments(source, units, ModalityKind::Document)?,
            visual_units,
        })
    }
}
