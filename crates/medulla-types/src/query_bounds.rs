//! How deep and how long a query text may be, for every query language
//! (MEDULLA-FEDERATED-QUERY-R769).
//!
//! A text is judged on its tokens before a parser reads it: [`admit`] counts how deep its brackets
//! nest, how many operators one item of a bracket has and how many groups it joins. Each language names its tokens as [`Piece`]s;
//! the count, the limits and the refusal are the same for all. The levels of the
//! finished tree follow from the same count, so a tree that is too deep is never built.
//!
//! The limits come from the settings `query.nesting_limit` and `query.chain_limit`. Their highest
//! values, [`QueryLimits::HIGHEST`], leave half of the stack of a server thread free.

use std::sync::OnceLock;

/// What a token means for the shape of a query.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Piece {
    /// Opens a bracket.
    Open,
    /// Opens a group that is joined with its neighbours.
    OpenGroup,
    /// Closes a bracket.
    Close,
    /// Joins two groups, as `UNION` and `JOIN` do.
    Join,
    /// An operator between or beside values.
    Link,
    /// Ends one item of a list and begins the next.
    Separator,
    /// Anything else.
    Other,
}

/// The limits one process applies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QueryLimits {
    /// Most brackets around one part of a query.
    pub nesting: usize,
    /// Most operators in one item, and most groups joined in one bracket.
    pub chain: usize,
}

impl QueryLimits {
    /// The highest values the settings accept.
    pub const HIGHEST: Self = Self {
        nesting: 128,
        chain: 500,
    };

    /// The most levels a tree may have: the brackets, the operators of one item and the groups of
    /// one bracket. A query that is long in many brackets at once is refused by this sum.
    pub const fn levels(self) -> usize {
        self.nesting + 2 * self.chain
    }
}

impl Default for QueryLimits {
    fn default() -> Self {
        Self {
            nesting: 64,
            chain: 500,
        }
    }
}

static INSTALLED: OnceLock<QueryLimits> = OnceLock::new();

/// Set the limits of this process, once at startup. Values over the highest are lowered to it.
pub fn install_query_limits(limits: QueryLimits) {
    let _ = INSTALLED.set(QueryLimits {
        nesting: limits.nesting.min(QueryLimits::HIGHEST.nesting),
        chain: limits.chain.min(QueryLimits::HIGHEST.chain),
    });
}

/// The limits of this process.
pub fn query_limits() -> QueryLimits {
    INSTALLED.get().copied().unwrap_or_default()
}

/// A query over one of the limits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueryTooComplex {
    /// Nested deeper than the number.
    Nesting(usize),
    /// More operators in one item, or joined groups in one bracket, than the number.
    Chain(usize),
    /// Brackets and operators together give a tree of more levels than the number.
    Levels(usize),
}

impl std::fmt::Display for QueryTooComplex {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Nesting(most) => write!(
                f,
                "QUERY_TOO_COMPLEX: the query nests more than {most} levels deep"
            ),
            Self::Chain(most) => write!(
                f,
                "QUERY_TOO_COMPLEX: the query joins more than {most} parts in one group"
            ),
            Self::Levels(most) => write!(
                f,
                "QUERY_TOO_COMPLEX: the query needs a tree of more than {most} levels"
            ),
        }
    }
}

impl std::error::Error for QueryTooComplex {}

/// Admit a query by its tokens, before it is parsed.
pub fn admit(pieces: impl IntoIterator<Item = Piece>) -> Result<(), QueryTooComplex> {
    admit_within(query_limits(), pieces)
}

fn admit_within(
    limits: QueryLimits,
    pieces: impl IntoIterator<Item = Piece>,
) -> Result<(), QueryTooComplex> {
    let mut open = vec![Bracket::default()];
    for piece in pieces {
        let here = open
            .last_mut()
            .expect("the text itself is the first bracket");
        match piece {
            Piece::Link => here.links += 1,
            Piece::Join | Piece::OpenGroup => here.groups += 1,
            Piece::Separator => here.end_item(),
            Piece::Close | Piece::Open | Piece::Other => {}
        }
        if here.links.max(here.groups) > limits.chain {
            return Err(QueryTooComplex::Chain(limits.chain));
        }
        match piece {
            Piece::Open | Piece::OpenGroup if open.len() > limits.nesting => {
                return Err(QueryTooComplex::Nesting(limits.nesting));
            }
            Piece::Open | Piece::OpenGroup => open.push(Bracket::default()),
            Piece::Close if open.len() > 1 => close(&mut open),
            _ => {}
        }
    }
    while open.len() > 1 {
        close(&mut open);
    }
    let levels = open.pop().map_or(0, Bracket::levels);
    if levels > limits.levels() {
        return Err(QueryTooComplex::Levels(limits.levels()));
    }
    Ok(())
}

/// What stands in one open bracket so far.
#[derive(Default)]
struct Bracket {
    /// The operators of the current item.
    links: usize,
    /// The levels of the deepest bracket inside the current item.
    inner: usize,
    /// The levels of the deepest finished item.
    items: usize,
    /// The joined groups.
    groups: usize,
}

impl Bracket {
    fn end_item(&mut self) {
        self.items = self.items.max(self.links + self.inner);
        self.links = 0;
        self.inner = 0;
    }

    /// The most levels the tree of this bracket can have: every operator and every group may hold
    /// all that stands beside it.
    fn levels(mut self) -> usize {
        self.end_item();
        1 + self.groups + self.items
    }
}

fn close(open: &mut Vec<Bracket>) {
    let levels = open.pop().map_or(0, Bracket::levels);
    if let Some(outer) = open.last_mut() {
        outer.inner = outer.inner.max(levels);
    }
}

/// The most levels the finished tree or plan of a query may have.
pub fn tree_levels() -> usize {
    query_limits().levels()
}

/// The pieces of a SPARQL query or update.
///
/// Strings, comments and IRIs are read by the rules of the SPARQL 1.1 grammar. Whether `<` opens an
/// IRI or compares two values depends on what stands before it, so what looks like an IRI counts
/// for both: its brackets are counted, but close none outside it, and many operators in it count.
pub fn sparql_pieces(text: &str) -> impl Iterator<Item = Piece> + '_ {
    let bytes = text.as_bytes();
    let mut at = 0;
    let mut of_iri = Vec::new().into_iter();
    // `VALUES` and its block of data, where a sign belongs to a number.
    let (mut data_follows, mut in_data) = (false, false);
    std::iter::from_fn(move || {
        if let Some(piece) = of_iri.next() {
            return Some(piece);
        }
        let first = *bytes.get(at)?;
        let (length, piece) = match first {
            b'#' => (line_length(&bytes[at..]), Piece::Other),
            b'"' | b'\'' => (string_length(&bytes[at..], first), Piece::Other),
            b'<' => match iri_length(&bytes[at..]) {
                Some(length) => {
                    of_iri = iri_pieces(&bytes[at + 1..at + length - 1]).into_iter();
                    (length, Piece::Other)
                }
                None => (1, Piece::Link),
            },
            // The next byte belongs to a name: `\(` in a local name opens nothing.
            b'\\' => (2, Piece::Other),
            b'{' => {
                in_data = std::mem::take(&mut data_follows);
                (1, Piece::OpenGroup)
            }
            b'}' => {
                in_data = false;
                (1, Piece::Close)
            }
            b'+' | b'-' if in_data => (1, Piece::Other),
            b'(' | b'[' => (1, Piece::Open),
            b')' | b']' => (1, Piece::Close),
            b',' | b';' | b'.' => (1, Piece::Separator),
            b'|' | b'&' if bytes.get(at + 1) == Some(&first) => (2, Piece::Link),
            b'|' | b'/' | b'^' | b'+' | b'-' | b'*' | b'!' | b'>' | b'=' => (1, Piece::Link),
            b'?' | b'$' => (1 + word_length(&bytes[at + 1..]), Piece::Other),
            _ if word_length(&bytes[at..]) > 0 => {
                let length = word_length(&bytes[at..]);
                let word = &bytes[at..at + length];
                data_follows |= word.eq_ignore_ascii_case(b"VALUES");
                // `BIND` joins like a group; the words before a `{` are counted with it.
                let joins = word.eq_ignore_ascii_case(b"BIND");
                (length, if joins { Piece::Join } else { Piece::Other })
            }
            _ => (1, Piece::Other),
        };
        at += length;
        Some(piece)
    })
}

/// An IRI has a few of the characters that are operators elsewhere; more than these are a chain.
const OPERATORS_OF_AN_IRI: usize = 64;

/// What the inside of an IRI would mean if its `<` were an operator.
fn iri_pieces(inside: &[u8]) -> Vec<Piece> {
    let mut open = 0usize;
    let mut links = 0usize;
    let mut pieces = Vec::new();
    for byte in inside {
        match byte {
            b'(' | b'[' => {
                open += 1;
                pieces.push(Piece::Open);
            }
            b')' | b']' if open > 0 => {
                open -= 1;
                pieces.push(Piece::Close);
            }
            b'/' | b'+' | b'-' | b'*' | b'!' | b'=' | b'&' => links += 1,
            _ => {}
        }
    }
    if links > OPERATORS_OF_AN_IRI {
        pieces.extend(std::iter::repeat_n(Piece::Link, links));
    }
    pieces
}

/// Admit a SPARQL query or update by its tokens.
pub fn admit_sparql(text: &str) -> Result<(), String> {
    admit(sparql_pieces(text)).map_err(|refused| refused.to_string())
}

fn line_length(rest: &[u8]) -> usize {
    let end = rest.iter().position(|byte| matches!(byte, b'\n' | b'\r'));
    end.unwrap_or(rest.len())
}

/// A name with its `-` and `.` inside; `xsd:date` and `ex:a-b` are one word.
fn word_length(rest: &[u8]) -> usize {
    let starts = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'_' || byte >= 0x80;
    if !rest.first().is_some_and(|byte| starts(*byte)) {
        return 0;
    }
    let end = rest
        .iter()
        .position(|byte| !(starts(*byte) || matches!(byte, b'-' | b'.' | b':' | b'%')));
    let word = &rest[..end.unwrap_or(rest.len())];
    word.len() - word.iter().rev().take_while(|byte| **byte == b'.').count()
}

fn string_length(rest: &[u8], quote: u8) -> usize {
    let long = rest.get(1) == Some(&quote) && rest.get(2) == Some(&quote);
    let mut at = if long { 3 } else { 1 };
    while let Some(byte) = rest.get(at) {
        match *byte {
            b'\\' => at += 1,
            b'\n' | b'\r' if !long => return at,
            byte if byte == quote && !long => return at + 1,
            byte if byte == quote && rest[at..].starts_with(&[quote; 3]) => return at + 3,
            _ => {}
        }
        at += 1;
    }
    rest.len()
}

fn iri_length(rest: &[u8]) -> Option<usize> {
    let refused =
        |byte: &u8| *byte <= b' ' || matches!(byte, b'<' | b'"' | b'{' | b'}' | b'|' | b'^' | b'`');
    let end = rest[1..]
        .iter()
        .position(|byte| *byte == b'>' || refused(byte))?;
    (rest[1 + end] == b'>').then_some(end + 2)
}

mod rdf;
#[cfg(feature = "sql-text")]
mod sql;
pub use rdf::admit_triple_terms;
#[cfg(feature = "sql-text")]
pub use sql::{admit_engine_sql, admit_sql, parse_sql, sql_parser};

#[cfg(test)]
mod tests {
    use super::*;

    const LIMITS: QueryLimits = QueryLimits {
        nesting: 3,
        chain: 4,
    };

    fn sparql(text: &str) -> Result<(), QueryTooComplex> {
        admit_within(LIMITS, sparql_pieces(text))
    }

    // spec: MEDULLA-FEDERATED-QUERY-R769.1
    #[test]
    fn a_query_is_admitted_up_to_both_limits() {
        assert_eq!(sparql("((( ?a )))"), Ok(()));
        assert_eq!(sparql("(((( ?a ))))"), Err(QueryTooComplex::Nesting(3)));
        assert_eq!(sparql("1+1+1+1+1"), Ok(()));
        assert_eq!(sparql("1+1+1+1+1+1"), Err(QueryTooComplex::Chain(4)));
        assert_eq!(sparql("(1+1+1) + (1+1+1) + (1)"), Ok(()));
        assert_eq!(sparql("{} . {} . {} . {}"), Ok(()));
        assert_eq!(
            sparql("{} . {} . {} . {} . {}"),
            Err(QueryTooComplex::Chain(4))
        );
    }

    // spec: MEDULLA-FEDERATED-QUERY-R769.1
    #[test]
    fn long_lists_of_values_are_no_chain() {
        for item in [
            "(1 2) ",
            "<http://ex/a-b/c_(d)>, ",
            "-1, ",
            "ex:a ex:b -1.\n",
        ] {
            assert_eq!(sparql(&item.repeat(10_000)), Ok(()), "{item}");
        }
        let data = format!("VALUES ?x {{ {} }}", "-1 ".repeat(10_000));
        assert_eq!(sparql(&data), Ok(()));
        let after = format!("VALUES ?x {{ 1 }} FILTER(1 {})", "-1 ".repeat(5));
        assert_eq!(sparql(&after), Err(QueryTooComplex::Chain(4)));
    }

    // spec: MEDULLA-FEDERATED-QUERY-R769.1
    #[test]
    fn a_bracket_that_closes_nothing_hides_no_nesting() {
        let hidden = [
            r#"")""#,
            r#"')'"#,
            r#"""")""""#,
            "# )\n",
            "<http://ex/)>",
            r"<a\u0041)>",
            r#""\")""#,
            r"ex:a\)",
        ];
        for hidden in hidden {
            let text = format!("({hidden} ").repeat(4);
            assert_eq!(sparql(&text), Err(QueryTooComplex::Nesting(3)), "{hidden}");
        }
        assert_eq!(
            sparql("?x <ex:f((((1)))) && 2>1"),
            Err(QueryTooComplex::Nesting(3)),
            "what looks like an IRI may be a comparison"
        );
        let chain = "?x <ex:a".to_string() + &"+ex:a".repeat(100) + ">";
        assert_eq!(sparql(&chain), Err(QueryTooComplex::Chain(4)));
        assert_eq!(sparql(") ) ) (((?a)))"), Ok(()));
    }

    // spec: MEDULLA-FEDERATED-QUERY-R769.1
    #[test]
    fn chains_in_nested_brackets_are_counted_together() {
        // Three levels of brackets and two times four parts.
        assert_eq!(LIMITS.levels(), 11);
        assert_eq!(sparql("(1+1+1+(1+1+1+(1+1)))"), Ok(()));
        let long = QueryTooComplex::Levels(11);
        assert_eq!(sparql("(1+1+1+1+(1+1+1+1+(1+1+1)))"), Err(long));
        assert_eq!(sparql("(((1+1+1+1)+1+1+1+1)+1+1+1+1)"), Err(long));
        assert_eq!(sparql("(1+1+1+1+(1+1+1+1+(1+1+1"), Err(long));
        assert_eq!(sparql("(1+1+1+1), (1+1+1+1), (1+1+1+1)"), Ok(()));
    }
}
