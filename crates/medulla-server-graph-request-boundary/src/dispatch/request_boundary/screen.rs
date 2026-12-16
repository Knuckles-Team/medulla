use crate::dispatch::shared::MAX_SCREEN_COORDINATE_ABS;
use crate::dispatch::shared::MAX_SCREEN_DIMENSION;
use crate::dispatch::shared::MAX_SCREEN_ELEMENTS;
use crate::dispatch::shared::MAX_SCREEN_ELEMENT_NAME_BYTES;
use crate::dispatch::shared::MAX_SCREEN_OBSERVATION_BYTES;
use crate::dispatch::shared::MAX_SCREEN_OBSERVATION_ITEMS;
use crate::dispatch::shared::MAX_SCREEN_PIXELS;
use crate::dispatch::shared::MAX_SCREEN_PNG_BYTES;
use crate::dispatch::shared::MAX_SCREEN_PREVIOUS_ID_BYTES;
use crate::dispatch::shared::MAX_SCREEN_ROLE_BYTES;
use crate::dispatch::shared::MAX_SCREEN_SESSION_ID_BYTES;
use crate::dispatch::shared::MAX_SCREEN_TOTAL_TEXT_BYTES;

#[derive(serde::Deserialize)]
struct ScreenObservationWire {
    session_id: String,
    #[serde(default)]
    frame_seq: u64,
    #[serde(default)]
    prev_frame_id: String,
    #[serde(default)]
    prev_hash: u64,
    #[serde(with = "serde_bytes", default)]
    png: Vec<u8>,
    #[serde(default)]
    elements: Vec<medulla_compute_assemble::screen::UiElementInput>,
}

/// Session identity and previous-frame lineage. Checked in the ORIGINAL order:
/// the session identifier first, then the previous-frame identifier's own shape,
/// then whether it names an earlier frame of THIS session — an observation
/// invalid on more than one of these keeps reporting the first.
fn validate_screen_session(wire: &ScreenObservationWire) -> Result<(), String> {
    if wire.session_id.is_empty()
        || wire.session_id.len() > MAX_SCREEN_SESSION_ID_BYTES
        || !wire
            .session_id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
    {
        return Err("invalid screen observation session identifier".to_string());
    }
    if wire.prev_frame_id.len() > MAX_SCREEN_PREVIOUS_ID_BYTES
        || wire.prev_frame_id.chars().any(char::is_control)
    {
        return Err("invalid previous screen observation identifier".to_string());
    }
    if wire.prev_frame_id.is_empty() {
        return Ok(());
    }
    let prefix = format!("screenobservation:{}:", wire.session_id);
    let previous_sequence = wire
        .prev_frame_id
        .strip_prefix(&prefix)
        .and_then(|suffix| suffix.parse::<u64>().ok())
        .filter(|sequence| *sequence < wire.frame_seq);
    if previous_sequence.is_none() {
        return Err(
            "previous screen observation must belong to the same earlier session frame".to_string(),
        );
    }
    Ok(())
}

fn validate_screen_png_dimensions(width: u32, height: u32) -> Result<(), String> {
    if width == 0
        || height == 0
        || width > MAX_SCREEN_DIMENSION
        || height > MAX_SCREEN_DIMENSION
        || u64::from(width) * u64::from(height) > MAX_SCREEN_PIXELS
    {
        return Err("screen image dimensions exceed the resource limit".to_string());
    }
    Ok(())
}

/// Byte budget first, then the PNG signature/IHDR header, then the declared
/// dimensions read out of that header. An absent image is allowed.
fn validate_screen_png(png: &[u8]) -> Result<(), String> {
    if png.len() > MAX_SCREEN_PNG_BYTES {
        return Err("screen image exceeds the resource limit".to_string());
    }
    if png.is_empty() {
        return Ok(());
    }
    const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";
    if png.len() < 24 || !png.starts_with(PNG_SIGNATURE) || &png[12..16] != b"IHDR" {
        return Err("screen image must be a PNG".to_string());
    }
    let width = u32::from_be_bytes(png[16..20].try_into().unwrap_or([0; 4]));
    let height = u32::from_be_bytes(png[20..24].try_into().unwrap_or([0; 4]));
    validate_screen_png_dimensions(width, height)
}

fn screen_element_text_within_policy(
    element: &medulla_compute_assemble::screen::UiElementInput,
) -> bool {
    !element.role.is_empty()
        && element.role.len() <= MAX_SCREEN_ROLE_BYTES
        && !element.role.chars().any(char::is_control)
        && element.name.len() <= MAX_SCREEN_ELEMENT_NAME_BYTES
        && !element.name.contains('\0')
}

fn screen_element_box_within_policy(
    element: &medulla_compute_assemble::screen::UiElementInput,
) -> bool {
    element.x.unsigned_abs() <= MAX_SCREEN_COORDINATE_ABS as u64
        && element.y.unsigned_abs() <= MAX_SCREEN_COORDINATE_ABS as u64
        && element.w >= 0
        && element.h >= 0
        && element.w <= MAX_SCREEN_COORDINATE_ABS
        && element.h <= MAX_SCREEN_COORDINATE_ABS
}

/// Element cardinality, then each element's own policy, then the RUNNING text
/// budget — the running total is what bounds a request built from many small
/// but individually legal elements.
fn validate_screen_elements(
    elements: &[medulla_compute_assemble::screen::UiElementInput],
) -> Result<(), String> {
    if elements.len() > MAX_SCREEN_ELEMENTS {
        return Err("screen element count exceeds the resource limit".to_string());
    }
    let mut text_bytes = 0usize;
    for element in elements {
        if !screen_element_text_within_policy(element) || !screen_element_box_within_policy(element)
        {
            return Err("screen element violates the input policy".to_string());
        }
        text_bytes = text_bytes
            .checked_add(element.role.len())
            .and_then(|total| total.checked_add(element.name.len()))
            .ok_or_else(|| "screen element text exceeds the resource limit".to_string())?;
        if text_bytes > MAX_SCREEN_TOTAL_TEXT_BYTES {
            return Err("screen element text exceeds the resource limit".to_string());
        }
    }
    Ok(())
}

/// Decode one screen observation and refuse it unless every size, session and element bound holds.
pub fn decode_screen_observation(
    obs_msgpack: &[u8],
) -> Result<medulla_compute_assemble::screen::ScreenObservationInput, String> {
    let wire: ScreenObservationWire = medulla_types::msgpack::decode_bounded(
        obs_msgpack,
        medulla_types::msgpack::MsgpackLimits::new(
            MAX_SCREEN_OBSERVATION_BYTES,
            MAX_SCREEN_OBSERVATION_ITEMS,
            64,
        ),
    )
    .map_err(|_| "invalid screen observation payload".to_string())?;

    validate_screen_session(&wire)?;
    validate_screen_png(&wire.png)?;
    validate_screen_elements(&wire.elements)?;

    Ok(medulla_compute_assemble::screen::ScreenObservationInput {
        session_id: wire.session_id,
        frame_seq: wire.frame_seq,
        prev_frame_id: wire.prev_frame_id,
        prev_hash: wire.prev_hash,
        png: wire.png,
        elements: wire.elements,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Serialize;

    #[derive(Serialize)]
    struct Element<'a> {
        role: &'a str,
        name: &'a str,
        x: i64,
        y: i64,
        w: i64,
        h: i64,
    }

    #[derive(Serialize)]
    struct ScreenWire<'a> {
        session_id: &'a str,
        frame_seq: u64,
        prev_frame_id: &'a str,
        prev_hash: u64,
        png: serde_bytes::ByteBuf,
        elements: Vec<Element<'a>>,
    }

    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
        bytes.extend_from_slice(&13u32.to_be_bytes());
        bytes.extend_from_slice(b"IHDR");
        bytes.extend_from_slice(&width.to_be_bytes());
        bytes.extend_from_slice(&height.to_be_bytes());
        bytes.extend_from_slice(&[8, 2, 0, 0, 0]);
        bytes
    }

    fn screen_blob(session: &str, frame_seq: u64, previous: &str, width: u32) -> Vec<u8> {
        rmp_serde::to_vec_named(&ScreenWire {
            session_id: session,
            frame_seq,
            prev_frame_id: previous,
            prev_hash: 0,
            png: serde_bytes::ByteBuf::from(png(width, 1080)),
            elements: vec![Element {
                role: "button",
                name: "Save",
                x: 1,
                y: 2,
                w: 10,
                h: 10,
            }],
        })
        .unwrap()
    }

    #[test]
    fn screen_observation_is_bounded_and_session_local() {
        let valid = screen_blob("session-1", 2, "screenobservation:session-1:1", 1920);
        assert!(decode_screen_observation(&valid).is_ok());

        let cross_session = screen_blob("session-1", 2, "screenobservation:session-2:1", 1920);
        assert!(decode_screen_observation(&cross_session).is_err());

        let oversized_dimensions = screen_blob("session-1", 0, "", 40_000);
        assert!(decode_screen_observation(&oversized_dimensions).is_err());
        assert!(decode_screen_observation(&[0xdd, 0xff, 0xff, 0xff, 0xff]).is_err());
    }
}
