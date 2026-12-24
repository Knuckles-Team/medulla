//! The SQL read that keeps the query policies of a graph (MEDULLA-FEDERATED-QUERY-R706.13).
//!
//! A policy is written into the parsed statement, never into its text: a quoted name or a literal
//! may hold any word of the language. The statement has one form: one table, plain column names,
//! conditions on free columns, an order and a limit. What is printed must parse to the same
//! statement again.

use datafusion::sql::sqlparser::ast::{
    BinaryOperator, Expr, Ident, LimitClause, OrderByKind, Query, SelectItem, SetExpr, Statement,
    TableFactor, Value,
};
use datafusion::sql::sqlparser::dialect::PostgreSqlDialect;
use datafusion::sql::sqlparser::parser::Parser;
use datafusion::sql::sqlparser::tokenizer::Token;

/// The column that holds all properties of a stored row.
const WHOLE_ROW: &str = "props";

/// What a read answers in place of the value of a masked column.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColumnMask {
    /// No value.
    Null,
    /// A fixed word.
    Redact,
    /// The digest of the value.
    Hash,
    /// The last characters of the value.
    Partial,
}

/// The policies a read is held to.
pub struct ReadRules<'a> {
    /// The mask that covers a column, if any.
    pub mask: &'a dyn Fn(&str) -> Option<ColumnMask>,
    /// The conditions every row of the answer meets.
    pub row_filters: Vec<&'a str>,
}

/// A read with the policies of its graph in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GovernedRead {
    /// The statement to run, on one line and without comments.
    pub text: String,
    /// The last name of the table it reads.
    pub table: String,
    /// The columns it answers.
    pub columns: Vec<String>,
}

/// `sql` with the masks and row filters of `rules` in it, else why it cannot keep them.
pub fn governed_read(sql: &str, rules: &ReadRules<'_>) -> Result<GovernedRead, &'static str> {
    let mut statements = parsed(sql)?;
    let [Statement::Query(query)] = statements.as_mut_slice() else {
        return Err("it is not one SELECT");
    };
    let masked = |column: &str| (rules.mask)(column).is_some();
    let (table, columns) = one_form(query, &masked)?;
    let SetExpr::Select(select) = query.body.as_mut() else {
        return Err("it is not one SELECT");
    };
    for (item, column) in select.projection.iter_mut().zip(&columns) {
        if let Some(mask) = (rules.mask)(column) {
            *item = SelectItem::ExprWithAlias {
                expr: masked_value(mask, column)?,
                alias: Ident::with_quote('"', column),
            };
        }
    }
    for filter in &rules.row_filters {
        let filter = Expr::Nested(Box::new(condition(filter)?));
        select.selection = Some(match select.selection.take() {
            None => filter,
            Some(own) => Expr::BinaryOp {
                left: Box::new(own),
                op: BinaryOperator::And,
                right: Box::new(filter),
            },
        });
    }
    let text = query.to_string();
    // The printer leaves some quotes inside a name or a literal as they are.
    if parsed(&text)? != statements {
        return Err("a name or a literal in it does not print as it was read");
    }
    Ok(GovernedRead {
        text,
        table,
        columns,
    })
}

fn parsed(sql: &str) -> Result<Vec<Statement>, &'static str> {
    Parser::parse_sql(&PostgreSqlDialect {}, sql).map_err(|_| "the statement does not parse")
}

/// The one condition `text` holds.
fn condition(text: &str) -> Result<Expr, &'static str> {
    const UNREADABLE: &str = "a row filter of the graph is not a condition";
    let mut parser = Parser::new(&PostgreSqlDialect {})
        .try_with_sql(text)
        .map_err(|_| UNREADABLE)?;
    let condition = parser.parse_expr().map_err(|_| UNREADABLE)?;
    if parser.peek_token().token != Token::EOF {
        return Err(UNREADABLE);
    }
    Ok(condition)
}

/// The expression that answers `column` under `mask`.
fn masked_value(mask: ColumnMask, column: &str) -> Result<Expr, &'static str> {
    let column = column.replace('"', "\"\"");
    condition(&match mask {
        ColumnMask::Null => "NULL".to_owned(),
        ColumnMask::Redact => "'[REDACTED]'".to_owned(),
        ColumnMask::Hash => format!("sha256(\"{column}\")"),
        ColumnMask::Partial => format!("mask_partial(\"{column}\")"),
    })
}

/// The table and the columns of `query` when it has the one form a policy can be kept in.
fn one_form(
    query: &Query,
    masked: &dyn Fn(&str) -> bool,
) -> Result<(String, Vec<String>), &'static str> {
    let SetExpr::Select(select) = query.body.as_ref() else {
        return Err("it is not one SELECT");
    };
    let [from] = select.from.as_slice() else {
        return Err("it does not read one table");
    };
    let TableFactor::Table { name, .. } = &from.relation else {
        return Err("it does not read one table");
    };
    let mut columns = Vec::new();
    for item in &select.projection {
        let SelectItem::UnnamedExpr(expr) = item else {
            return Err("its columns are not plain names");
        };
        columns.push(column(expr)?.to_owned());
    }
    let mut text = format!("SELECT {} FROM {name}", list(&select.projection));
    if let Some(condition) = &select.selection {
        check_condition(condition, masked)?;
        text += &format!(" WHERE {condition}");
    }
    if let Some(order) = &query.order_by {
        let OrderByKind::Expressions(keys) = &order.kind else {
            return Err("its order is not a list of columns");
        };
        for key in keys {
            if masked(column(&key.expr)?) {
                return Err("its order reads a masked column");
            }
        }
        text += &format!(" ORDER BY {}", list(keys));
    }
    if let Some(LimitClause::LimitOffset { limit, offset, .. }) = &query.limit_clause {
        let offset = offset.as_ref().map(|offset| &offset.value);
        for (word, count) in [("LIMIT", limit.as_ref()), ("OFFSET", offset)] {
            let Some(count) = count else { continue };
            if !matches!(count, Expr::Value(value) if matches!(value.value, Value::Number(..))) {
                return Err("its limit is not a number");
            }
            text += &format!(" {word} {count}");
        }
    }
    // A part the form does not name, also one the parser learns later, is missing in `text`.
    if text != query.to_string() {
        return Err("it holds more than columns, one table, conditions, an order and a limit");
    }
    let table = name.0.last().and_then(|part| part.as_ident());
    let table = table.map(|name| name.value.clone()).unwrap_or_default();
    Ok((table, columns))
}

fn list<T: ToString>(items: &[T]) -> String {
    let items: Vec<String> = items.iter().map(T::to_string).collect();
    items.join(", ")
}

/// The column a plain name reads. An unquoted name in upper case reads the lower one, which no
/// rule of the policies would find.
fn column(expr: &Expr) -> Result<&str, &'static str> {
    match expr {
        Expr::Identifier(name) if name.value.eq_ignore_ascii_case(WHOLE_ROW) => {
            Err("it reads the whole stored row")
        }
        Expr::Identifier(name)
            if name.quote_style.is_some() || !name.value.contains(char::is_uppercase) =>
        {
            Ok(&name.value)
        }
        _ => Err("it reads something other than a plain column name"),
    }
}

/// Conditions `column <op> literal` on free columns, joined by AND.
fn check_condition(expr: &Expr, masked: &dyn Fn(&str) -> bool) -> Result<(), &'static str> {
    use BinaryOperator::{And, Eq, Gt, GtEq, Lt, LtEq, NotEq};
    let Expr::BinaryOp { left, op, right } = expr else {
        return Err("a condition is not a comparison of a column with a literal");
    };
    match op {
        And => {
            check_condition(left, masked)?;
            check_condition(right, masked)
        }
        Eq | NotEq | Lt | LtEq | Gt | GtEq => {
            if masked(column(left)?) {
                return Err("a condition reads a masked column");
            }
            let Expr::Value(literal) = right.as_ref() else {
                return Err("a condition is not a comparison of a column with a literal");
            };
            match &literal.value {
                Value::Number(..) | Value::Boolean(_) | Value::SingleQuotedString(_) => Ok(()),
                _ => Err("a condition is not a comparison of a column with a literal"),
            }
        }
        _ => Err("a condition is not a comparison of a column with a literal"),
    }
}

#[cfg(test)]
mod tests {
    use super::{governed_read, ColumnMask, ReadRules};

    fn mask(column: &str) -> Option<ColumnMask> {
        match column {
            "email" | "pii.email" => Some(ColumnMask::Redact),
            "born" => Some(ColumnMask::Null),
            "ssn" => Some(ColumnMask::Hash),
            "phone" | "a\"b" => Some(ColumnMask::Partial),
            _ => None,
        }
    }

    fn text(sql: &str, row_filters: &[&str]) -> Result<String, &'static str> {
        let rules = ReadRules {
            mask: &mask,
            row_filters: row_filters.to_vec(),
        };
        governed_read(sql, &rules).map(|read| read.text)
    }

    // spec: MEDULLA-FEDERATED-QUERY-R706.3
    // spec: MEDULLA-FEDERATED-QUERY-R706.13
    #[test]
    fn a_read_holds_its_masks_and_row_filters() {
        for (sql, governed) in [
            ("SELECT note FROM nodes", "SELECT note FROM nodes"),
            (
                "select \"pii.email\", born, ssn, phone from t;",
                "SELECT '[REDACTED]' AS \"pii.email\", NULL AS \"born\", sha256(\"ssn\") AS \"ssn\", \
                 mask_partial(\"phone\") AS \"phone\" FROM t",
            ),
            (
                "SELECT \"a\"\"b\" FROM t",
                "SELECT mask_partial(\"a\"\"b\") AS \"a\"\"b\" FROM t",
            ),
            (
                "SELECT id FROM nodes -- all\n WHERE type = 'P' AND n > 3 ORDER BY note DESC LIMIT 5 OFFSET 2",
                "SELECT id FROM nodes WHERE type = 'P' AND n > 3 ORDER BY note DESC LIMIT 5 OFFSET 2",
            ),
        ] {
            assert_eq!(text(sql, &[]).as_deref(), Ok(governed));
        }
        let filters = ["region = 'eu'", "a = 1 OR b = 2"];
        assert_eq!(
            text("SELECT id FROM t WHERE n > 3 ORDER BY id LIMIT 5", &filters).as_deref(),
            Ok(
                "SELECT id FROM t WHERE n > 3 AND (region = 'eu') AND (a = 1 OR b = 2) \
                ORDER BY id LIMIT 5"
            )
        );
        for unreadable in [
            "region = 'eu') OR (1 = 1",
            "region = 'eu' LIMIT 1",
            "",
            "a = 1; b",
        ] {
            assert!(
                text("SELECT id FROM t", &[unreadable]).is_err(),
                "{unreadable}"
            );
        }
    }

    // spec: MEDULLA-FEDERATED-QUERY-R706.13
    #[test]
    fn a_word_of_the_language_in_a_name_or_a_literal_moves_nothing() {
        for word in [
            " FROM ",
            " WHERE ",
            " LIMIT ",
            " ORDER BY ",
            " GROUP BY ",
            "SELECT ",
            " AS ",
            ",",
            "(",
            "--",
            "/*",
            ";",
        ] {
            let sql = format!(
                "SELECT \"x{word}y\", email FROM t WHERE note = 'x{word}y' ORDER BY \"x{word}y\""
            );
            let governed = format!(
                "SELECT \"x{word}y\", '[REDACTED]' AS \"email\" FROM t \
                 WHERE note = 'x{word}y' AND (region = 'eu') ORDER BY \"x{word}y\""
            );
            assert_eq!(text(&sql, &["region = 'eu'"]), Ok(governed));
        }
        // The printer would end each of these early.
        for sql in [
            "SELECT \"x\\\"\", email FROM t --\" FROM t",
            "SELECT \"x\"\"\"\"y\" FROM t",
            "SELECT note FROM t WHERE note = 'x\\'' OR 1 = 1 --'",
            "SELECT note FROM \"t\\\"\" WHERE 1 = 1 --\"",
        ] {
            assert!(text(sql, &[]).is_err(), "{sql}");
        }
    }

    // spec: MEDULLA-FEDERATED-QUERY-R706.13
    #[test]
    fn a_read_in_another_form_is_refused() {
        for sql in [
            "SELECT * FROM nodes",
            "SELECT EMAIL FROM nodes",
            "SELECT props FROM nodes",
            "SELECT email AS e FROM nodes",
            "SELECT n.email FROM nodes n",
            "SELECT note FROM nodes n",
            "SELECT nodes.email FROM nodes",
            "SELECT upper(email) FROM nodes",
            "SELECT email || '' FROM nodes",
            "SELECT DISTINCT email FROM nodes",
            "SELECT note FROM nodes WHERE email = 'a'",
            "SELECT note FROM nodes WHERE \"email\" > 'a'",
            "SELECT note FROM nodes WHERE EMAIL = 'a'",
            "SELECT note FROM nodes WHERE type = 'P' OR 1 = 1",
            "SELECT note FROM nodes WHERE NOT type = 'P'",
            "SELECT note FROM nodes WHERE type = email",
            "SELECT note FROM nodes WHERE 'a' = email",
            "SELECT note FROM nodes WHERE email LIKE 'a%'",
            "SELECT note FROM nodes WHERE email IS NULL",
            "SELECT note FROM nodes WHERE id IN (SELECT id FROM nodes)",
            "SELECT note FROM nodes ORDER BY email",
            "SELECT note FROM nodes ORDER BY 1",
            "SELECT note FROM nodes GROUP BY note",
            "SELECT note FROM nodes HAVING email = 'a'",
            "SELECT note FROM nodes FOR UPDATE",
            "SELECT note FROM nodes LIMIT (SELECT count(*) FROM nodes)",
            "SELECT note INTO t FROM nodes",
            "SELECT note FROM nodes, other",
            "SELECT note FROM nodes JOIN other ON true",
            "SELECT note FROM (SELECT email AS note FROM nodes) AS t",
            "SELECT note FROM generate_series(1, 2)",
            "SELECT note FROM nodes UNION SELECT email FROM nodes",
            "WITH t AS (SELECT email AS note FROM nodes) SELECT note FROM t",
            "SELECT note FROM nodes; SELECT email FROM nodes",
            "EXPLAIN SELECT note FROM nodes",
            "UPDATE nodes SET note = email RETURNING note",
            "TABLE nodes",
            "SELECT note FROM nodes TABLESAMPLE SYSTEM (10)",
        ] {
            assert!(text(sql, &[]).is_err(), "{sql}");
        }
    }
}
