//! Shared zip-package helpers of the Office Open XML and EPUB readers.

use std::io::{Cursor, Read};

use zip::result::ZipError;
use zip::ZipArchive;

use super::{ReaderLimits, READER_CORRUPT, READER_ENCRYPTED, READER_TOO_LARGE};
use crate::fragment::ReaderError;

pub(super) fn corrupt(detail: impl Into<String>) -> ReaderError {
    ReaderError {
        code: READER_CORRUPT,
        detail: detail.into(),
    }
}

pub(super) fn zip_error(error: ZipError) -> ReaderError {
    corrupt(error.to_string())
}

/// Refuse an archive that holds an encrypted entry.
pub(super) fn refuse_encrypted_entries(
    archive: &mut ZipArchive<Cursor<&[u8]>>,
) -> Result<(), ReaderError> {
    for index in 0..archive.len() {
        let entry = archive.by_index_raw(index).map_err(zip_error)?;
        if entry.encrypted() {
            return Err(ReaderError {
                code: READER_ENCRYPTED,
                detail: format!(
                    "ooxml part {} is encrypted",
                    entry.name().as_deref().unwrap_or("unnamed")
                ),
            });
        }
    }
    Ok(())
}

/// Read one part in full; the bytes of every part together stay within
/// `limits.max_bytes()`, so a zip bomb stays inside the knob.
pub(super) fn read_part(
    archive: &mut ZipArchive<Cursor<&[u8]>>,
    name: &str,
    limits: &ReaderLimits,
    total: &mut usize,
) -> Result<Vec<u8>, ReaderError> {
    let entry = archive
        .by_name(name)
        .map_err(|error| corrupt(format!("part {name}: {error}")))?;
    let mut part = Vec::new();
    entry
        .take(limits.max_bytes() as u64 + 1)
        .read_to_end(&mut part)
        .map_err(|error| corrupt(format!("part {name}: {error}")))?;
    *total += part.len();
    if *total > limits.max_bytes() {
        return Err(ReaderError {
            code: READER_TOO_LARGE,
            detail: format!(
                "the parts of the package exceed the reader limit of {}",
                limits.max_bytes()
            ),
        });
    }
    Ok(part)
}

/// `href` resolved against `base` (a directory with a trailing `/`, or empty), without a
/// fragment and with `.` and `..` segments applied.
pub(super) fn resolve_path(base: &str, href: &str) -> String {
    let href = href.split('#').next().unwrap_or("");
    let mut segments: Vec<&str> = base.split('/').filter(|s| !s.is_empty()).collect();
    for segment in href.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                segments.pop();
            }
            other => segments.push(other),
        }
    }
    segments.join("/")
}

/// The value of the attribute whose local name is `key`.
pub(super) fn local_attribute(
    start: &quick_xml::events::BytesStart<'_>,
    key: &str,
) -> Option<String> {
    start
        .attributes()
        .flatten()
        .find(|attribute| attribute.key.local_name().as_ref() == key.as_bytes())
        .and_then(|attribute| {
            attribute
                .normalized_value(quick_xml::XmlVersion::Implicit1_0)
                .ok()
        })
        .map(|value| value.into_owned())
}

/// Call `visit(local name, element)` for every start and empty element of `part`.
pub(super) fn walk_elements(
    part: &[u8],
    mut visit: impl FnMut(&str, &quick_xml::events::BytesStart<'_>),
) -> Result<(), ReaderError> {
    use quick_xml::events::Event;
    let mut reader = quick_xml::Reader::from_reader(part);
    loop {
        match reader
            .read_event()
            .map_err(|error| corrupt(error.to_string()))?
        {
            Event::Eof => return Ok(()),
            Event::Start(start) | Event::Empty(start) => {
                let local = start.local_name();
                visit(&String::from_utf8_lossy(local.as_ref()), &start);
            }
            _ => {}
        }
    }
}
