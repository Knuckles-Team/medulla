//! The SQL read that keeps the query policies of a graph (MEDULLA-FEDERATED-QUERY-R706.13).
//!
//! A mask and a row filter are written into the text of a statement, which is right for one form
//! only. The parsed statement decides: one table, plain column names, conditions on free columns.

use datafusion::sql::sqlparser::ast::{
    BinaryOperator, Expr, LimitClause, OrderByKind, SelectItem, SetExpr, Statement, TableFactor,
    Value,
};
use datafusion::sql::sqlparser::dialect::PostgreSqlDialect;
use datafusion::sql::sqlparser::parser::Parser;

/// The words the rewrite looks for in the text; a literal that holds one would mislead it.
const CLAUSES: [&str; 7] = [
    "SELECT", "FROM", "WHERE", "GROUP", "HAVING", "ORDER", "LIMIT",
];

/// The column that holds all properties of a stored row.
const WHOLE_ROW: &str = "props";

/// A read in the one form a policy can be kept in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GovernedRead {
    /// The statement as it is parsed, on one line and without comments.
    pub text: String,
    /// The last name of the table it reads.
    pub table: String,
    /// The columns it answers.
    pub columns: Vec<String>,
}

/// `sql` in the one form a policy can be kept in, else what it holds beside it. `masked` tells the
/// columns a mask covers.
pub fn governed_read(
    sql: &str,
    masked: &dyn Fn(&str) -> bool,
) -> Result<GovernedRead, &'static str> {
    let statements = Parser::parse_sql(&PostgreSqlDialect {}, sql)
        .map_err(|_| "the statement does not parse")?;
    let [Statement::Query(query)] = statements.as_slice() else {
        return Err("it is not one SELECT");
    };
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
    Ok(GovernedRead {
        table: table.map(|name| name.value.clone()).unwrap_or_default(),
        text,
        columns,
    })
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
                Value::Number(..) | Value::Boolean(_) => Ok(()),
                Value::SingleQuotedString(text) => {
                    let text = text.to_ascii_uppercase();
                    if CLAUSES.iter().any(|clause| text.contains(clause)) {
                        return Err("a literal holds a word of the language");
                    }
                    Ok(())
                }
                _ => Err("a condition is not a comparison of a column with a literal"),
            }
        }
        _ => Err("a condition is not a comparison of a column with a literal"),
    }
}

#[cfg(test)]
mod tests {
    use super::governed_read;

    // spec: MEDULLA-FEDERATED-QUERY-R706.13
    #[test]
    fn one_form_of_a_read_keeps_the_policies() {
        let masked = |column: &str| column == "email" || column == "pii.email";
        for (sql, text) in [
            ("SELECT email, note FROM nodes", "SELECT email, note FROM nodes"),
            ("select \"pii.email\" from t;", "SELECT \"pii.email\" FROM t"),
            (
                "SELECT id FROM nodes -- all\n WHERE type = 'P' AND n > 3 ORDER BY note DESC LIMIT 5 OFFSET 2",
                "SELECT id FROM nodes WHERE type = 'P' AND n > 3 ORDER BY note DESC LIMIT 5 OFFSET 2",
            ),
        ] {
            assert_eq!(governed_read(sql, &masked).map(|read| read.text).as_deref(), Ok(text));
        }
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
            "SELECT note FROM nodes WHERE type = 'x ORDER BY y'",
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
            assert!(governed_read(sql, &masked).is_err(), "{sql}");
        }
    }
}
