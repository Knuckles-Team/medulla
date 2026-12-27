//! The bounds of a SQL text, on the tokens of the parser that reads it.

use sqlparser::ast::Statement;
use sqlparser::dialect::Dialect;
use sqlparser::keywords::Keyword;
use sqlparser::parser::{Parser, ParserError};
use sqlparser::tokenizer::{Token, Tokenizer};

use super::{admit, Piece};

/// The stack that is free below each step into a statement or its plan. A step with less goes on
/// in a new part of twice the size, so what a step calls that counts no stack of its own has all
/// of this. A chain of 499 parts is copied and dropped on 1.6 MiB of it.
const RESERVE: usize = 4 * 1024 * 1024;

/// Set [`RESERVE`] for the process, before the first statement is read.
fn keep_the_reserve() {
    static KEPT: std::sync::Once = std::sync::Once::new();
    KEPT.call_once(|| {
        recursive::set_minimum_stack_size(RESERVE);
        recursive::set_stack_allocation_size(2 * RESERVE);
    });
}

/// Admit a SQL text by its tokens.
pub fn admit_sql(dialect: &dyn Dialect, sql: &str) -> Result<(), ParserError> {
    sql_parser(dialect, sql).map(|_| ())
}

/// Admit a text in the engine's own SQL dialect.
pub fn admit_engine_sql(sql: &str) -> Result<(), String> {
    admit_sql(&sqlparser::dialect::PostgreSqlDialect {}, sql).map_err(|refused| match refused {
        ParserError::ParserError(why) | ParserError::TokenizerError(why) => why,
        other => other.to_string(),
    })
}

/// [`Parser::try_with_sql`] for a text within the limits.
pub fn sql_parser<'a>(dialect: &'a dyn Dialect, sql: &str) -> Result<Parser<'a>, ParserError> {
    keep_the_reserve();
    let tokens = Tokenizer::new(dialect, sql).tokenize_with_location()?;
    admit(tokens.iter().map(|token| piece(&token.token)))
        .map_err(|refused| ParserError::ParserError(refused.to_string()))?;
    Ok(Parser::new(dialect).with_tokens_with_locations(tokens))
}

/// [`Parser::parse_sql`] for a text within the limits.
pub fn parse_sql(dialect: &dyn Dialect, sql: &str) -> Result<Vec<Statement>, ParserError> {
    sql_parser(dialect, sql)?.parse_statements()
}

fn piece(token: &Token) -> Piece {
    match token {
        Token::LParen | Token::LBrace => Piece::Open,
        // `a[1][2]` holds the first part inside the second.
        Token::LBracket => Piece::OpenGroup,
        Token::RParen | Token::RBrace | Token::RBracket => Piece::Close,
        Token::Comma | Token::SemiColon => Piece::Separator,
        Token::Word(word) => match word.keyword {
            Keyword::UNION | Keyword::INTERSECT | Keyword::EXCEPT | Keyword::JOIN => Piece::Join,
            Keyword::AND
            | Keyword::OR
            | Keyword::XOR
            | Keyword::NOT
            | Keyword::IS
            | Keyword::NOTNULL
            | Keyword::IN
            | Keyword::LIKE
            | Keyword::ILIKE
            | Keyword::BETWEEN
            | Keyword::COLLATE
            | Keyword::AT => Piece::Link,
            _ => Piece::Other,
        },
        Token::EOF
        | Token::Whitespace(_)
        | Token::Number(..)
        | Token::Char(_)
        | Token::SingleQuotedString(_)
        | Token::DoubleQuotedString(_)
        | Token::DollarQuotedString(_)
        | Token::EscapedStringLiteral(_)
        | Token::NationalStringLiteral(_)
        | Token::HexStringLiteral(_)
        | Token::Placeholder(_)
        | Token::Period => Piece::Other,
        // Every other token is an operator.
        _ => Piece::Link,
    }
}

#[cfg(test)]
mod tests {
    use sqlparser::dialect::PostgreSqlDialect;

    use super::super::QueryLimits;
    use super::*;

    fn admitted(sql: &str) -> bool {
        admit_sql(&PostgreSqlDialect {}, sql).is_ok()
    }

    // spec: MEDULLA-FEDERATED-QUERY-R769.1
    #[test]
    fn a_long_chain_is_refused_and_a_long_list_is_not() {
        let most = QueryLimits::default().chain;
        for link in ["1+", "NOT ", "a AND ", "SELECT 1 UNION ALL ", "a JOIN "] {
            assert!(admitted(&(link.repeat(most) + "1")), "{link}");
            assert!(!admitted(&(link.repeat(most + 1) + "1")), "{link}");
        }
        assert!(!admitted(&format!("SELECT a{}", "::int".repeat(most + 1))));
        assert!(!admitted(&format!("SELECT a{}", "[1]".repeat(most + 1))));
        assert!(admitted(&format!(
            "SELECT 1 IN ({}0)",
            "-1, ".repeat(50_000)
        )));
        assert!(admitted(&format!(
            "INSERT INTO t VALUES {}(1)",
            "(-1, 'a-b'), ".repeat(50_000)
        )));
        assert!(admitted(&format!("SELECT '{}'", "+ ( - ".repeat(50_000))));
    }

    // spec: MEDULLA-FEDERATED-QUERY-R769.1
    #[test]
    fn a_refused_text_names_the_code_and_the_limit() {
        let refused = parse_sql(&PostgreSqlDialect {}, &("(".repeat(100) + "1")).unwrap_err();
        let most = QueryLimits::default().nesting;
        assert!(
            refused.to_string().contains("QUERY_TOO_COMPLEX"),
            "{refused}"
        );
        assert!(refused.to_string().contains(&most.to_string()), "{refused}");
    }
}
