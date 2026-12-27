//! How deep the triple terms of a document nest, counted before a parser builds them
//! (MEDULLA-FEDERATED-QUERY-R769.9). A triple term holds the next one, so a deep one costs a call
//! for each level when it is renamed, compared or dropped.

use super::{query_limits, QueryTooComplex};

/// Refuse a Turtle, TriG, N-Triples or N-Quads text with too many triple terms inside each other.
pub fn admit_triple_terms(doc: &str) -> Result<(), String> {
    let most = query_limits().nesting;
    let text = doc.as_bytes();
    let (mut at, mut depth) = (0, 0_usize);
    while at < text.len() {
        let rest = &text[at..];
        at += match rest[0] {
            b'\\' => 2,
            b'#' => until(rest, 1, b"\n"),
            b'"' | b'\'' => string(rest),
            b'<' if rest.starts_with(b"<<(") => {
                depth += 1;
                if depth > most {
                    return Err(QueryTooComplex::Nesting(most).to_string());
                }
                3
            }
            b'<' if rest.starts_with(b"<<") => 2,
            b'<' => until(rest, 1, b">"),
            b')' if rest.starts_with(b")>>") => {
                depth = depth.saturating_sub(1);
                3
            }
            _ => 1,
        };
    }
    Ok(())
}

/// The bytes up to and with `end`, looking from `from`; all of them where it never comes.
fn until(rest: &[u8], from: usize, end: &[u8]) -> usize {
    let mut at = from;
    while at < rest.len() {
        if rest[at..].starts_with(end) {
            return at + end.len();
        }
        at += if rest[at] == b'\\' { 2 } else { 1 };
    }
    rest.len()
}

fn string(rest: &[u8]) -> usize {
    let long = [rest[0]; 3];
    if rest.starts_with(&long) {
        until(rest, 3, &long)
    } else {
        until(rest, 1, &long[..1])
    }
}
