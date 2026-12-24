//! The SQL read that keeps the query policies of a graph (MEDULLA-FEDERATED-QUERY-R706.13).
//!
//! The statement has one form: one table, plain column names, conditions on free columns, an order
//! and a limit. It is parsed once. The names in it are resolved by the rule of the executor, then
//! judged, and what the executor plans is a statement made of the judged parts: no text goes to a
//! second parser, which might read it another way.

use datafusion::common::TableReference;
use datafusion::sql::planner::{object_name_to_table_reference, IdentNormalizer};
use datafusion::sql::sqlparser::ast::{
    BinaryOperator, Expr, Ident, LimitClause, ObjectName, Offset, OrderBy, OrderByExpr,
    OrderByKind, Query, SelectItem, SetExpr, Statement, TableFactor, Value,
};
use datafusion::sql::sqlparser::dialect::GenericDialect;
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

/// A read and the policies the relation it reads is held to.
#[derive(Debug, Clone, PartialEq)]
pub struct GovernedRead {
    /// What the caller asks of the relation, every name resolved.
    pub statement: Statement,
    /// The table it reads, in the default schema.
    pub table: String,
    /// The columns it answers.
    pub columns: Vec<String>,
    /// The value the relation holds under each column the statement names.
    pub values: Vec<(String, Expr)>,
    /// The conditions the rows of the relation meet.
    pub row_filters: Vec<Expr>,
}

/// A statement for the executor.
#[derive(Debug, Clone)]
pub enum ReadStatement {
    /// A text, read by the executor.
    Text(String),
    /// A read that keeps the query policies.
    Governed(Box<GovernedRead>),
}

/// `sql` as a read that keeps `rules`, else why it cannot.
pub fn governed_read(sql: &str, rules: &ReadRules<'_>) -> Result<GovernedRead, &'static str> {
    let statements =
        Parser::parse_sql(&GenericDialect {}, sql).map_err(|_| "the statement does not parse")?;
    let [Statement::Query(query)] = statements.as_slice() else {
        return Err("it is not one SELECT");
    };
    let form = Form::of(query, &|column| (rules.mask)(column).is_some())?;
    let mut values: Vec<(String, Expr)> = Vec::new();
    for column in form.names() {
        if !values.iter().any(|(known, _)| known == column) {
            let value = (rules.mask)(column).map_or_else(
                || Ok(Expr::Identifier(quoted(column))),
                |mask| masked_value(mask, column),
            )?;
            values.push((column.to_owned(), value));
        }
    }
    let row_filters = rules.row_filters.iter().map(|filter| condition(filter));
    Ok(GovernedRead {
        row_filters: row_filters.collect::<Result<_, _>>()?,
        statement: form.statement()?,
        table: form.table,
        columns: form.columns,
        values,
    })
}

/// The one condition `text` holds.
fn condition(text: &str) -> Result<Expr, &'static str> {
    const UNREADABLE: &str = "a row filter of the graph is not a condition";
    let mut parser = Parser::new(&GenericDialect {})
        .try_with_sql(text)
        .map_err(|_| UNREADABLE)?;
    let condition = parser.parse_expr().map_err(|_| UNREADABLE)?;
    if parser.peek_token().token != Token::EOF {
        return Err(UNREADABLE);
    }
    Ok(condition)
}

fn quoted(name: &str) -> Ident {
    Ident::with_quote('"', name)
}

/// The expression that answers `column` under `mask`.
fn masked_value(mask: ColumnMask, column: &str) -> Result<Expr, &'static str> {
    let mut value = condition(match mask {
        ColumnMask::Null => "NULL",
        ColumnMask::Redact => "'[REDACTED]'",
        ColumnMask::Hash => "sha256(\"\")",
        ColumnMask::Partial => "mask_partial(\"\")",
    })?;
    if let Expr::Function(call) = &mut value {
        use datafusion::sql::sqlparser::ast::{FunctionArg, FunctionArgExpr, FunctionArguments};
        if let FunctionArguments::List(list) = &mut call.args {
            let column = Expr::Identifier(quoted(column));
            list.args = vec![FunctionArg::Unnamed(FunctionArgExpr::Expr(column))];
        }
    }
    Ok(value)
}

/// The parts of a statement in the one form a policy can be kept in, every name resolved.
struct Form {
    table: String,
    columns: Vec<String>,
    /// `column <op> literal`, joined by AND.
    conditions: Vec<(String, BinaryOperator, Value)>,
    order: Vec<(String, OrderByExpr)>,
    limit: Option<Expr>,
    offset: Option<Expr>,
}

impl Form {
    fn of(query: &Query, masked: &dyn Fn(&str) -> bool) -> Result<Self, &'static str> {
        let SetExpr::Select(select) = query.body.as_ref() else {
            return Err("it is not one SELECT");
        };
        let [from] = select.from.as_slice() else {
            return Err("it does not read one table");
        };
        let TableFactor::Table { name, .. } = &from.relation else {
            return Err("it does not read one table");
        };
        let mut form = Self {
            table: table(name)?,
            columns: Vec::new(),
            conditions: Vec::new(),
            order: Vec::new(),
            limit: None,
            offset: None,
        };
        for item in &select.projection {
            let SelectItem::UnnamedExpr(expr) = item else {
                return Err("its columns are not plain names");
            };
            form.columns.push(column(expr)?);
        }
        // What the parts say, in the words of the printer.
        let mut said = format!("SELECT {} FROM {name}", list(&select.projection));
        if let Some(condition) = &select.selection {
            conditions(condition, masked, &mut form.conditions)?;
            said += &format!(" WHERE {condition}");
        }
        if let Some(order) = &query.order_by {
            let OrderByKind::Expressions(keys) = &order.kind else {
                return Err("its order is not a list of columns");
            };
            for key in keys {
                let column = column(&key.expr)?;
                if masked(&column) {
                    return Err("its order reads a masked column");
                }
                form.order.push((column, key.clone()));
            }
            said += &format!(" ORDER BY {}", list(keys));
        }
        if let Some(LimitClause::LimitOffset { limit, offset, .. }) = &query.limit_clause {
            form.limit = limit.clone();
            form.offset = offset.as_ref().map(|offset| offset.value.clone());
            for (word, count) in [("LIMIT", &form.limit), ("OFFSET", &form.offset)] {
                let Some(count) = count else { continue };
                if !matches!(count, Expr::Value(value) if matches!(value.value, Value::Number(..)))
                {
                    return Err("its limit is not a number");
                }
                said += &format!(" {word} {count}");
            }
        }
        // A part the form does not name, also one the parser learns later, is refused here, and
        // one the printer does not show is not in the statement made of the parts.
        if said != query.to_string() {
            return Err("it holds more than columns, one table, conditions, an order and a limit");
        }
        Ok(form)
    }

    /// Every column the statement names.
    fn names(&self) -> impl Iterator<Item = &String> {
        let conditions = self.conditions.iter().map(|(column, ..)| column);
        let order = self.order.iter().map(|(column, _)| column);
        self.columns.iter().chain(conditions).chain(order)
    }

    /// The statement made of the parts and of nothing else.
    fn statement(&self) -> Result<Statement, &'static str> {
        const BROKEN: &str = "it cannot be put together";
        let mut statements =
            Parser::parse_sql(&GenericDialect {}, "SELECT c FROM t").map_err(|_| BROKEN)?;
        let Some(Statement::Query(query)) = statements.first_mut() else {
            return Err(BROKEN);
        };
        let SetExpr::Select(select) = query.body.as_mut() else {
            return Err(BROKEN);
        };
        let Some(TableFactor::Table { name, .. }) =
            select.from.first_mut().map(|from| &mut from.relation)
        else {
            return Err(BROKEN);
        };
        *name = ObjectName::from(vec![quoted(&self.table)]);
        let named = |column: &String| Expr::Identifier(quoted(column));
        select.projection = self
            .columns
            .iter()
            .map(|column| SelectItem::UnnamedExpr(named(column)))
            .collect();
        select.selection = self
            .conditions
            .iter()
            .map(|(column, op, literal)| Expr::BinaryOp {
                left: Box::new(named(column)),
                op: op.clone(),
                right: Box::new(Expr::Value(literal.clone().into())),
            })
            .reduce(|left, right| Expr::BinaryOp {
                left: Box::new(left),
                op: BinaryOperator::And,
                right: Box::new(right),
            });
        if !self.order.is_empty() {
            let keys = self.order.iter().map(|(column, key)| OrderByExpr {
                expr: named(column),
                options: key.options,
                with_fill: None,
            });
            query.order_by = Some(OrderBy {
                kind: OrderByKind::Expressions(keys.collect()),
                interpolate: None,
            });
        }
        if self.limit.is_some() || self.offset.is_some() {
            query.limit_clause = Some(LimitClause::LimitOffset {
                limit: self.limit.clone(),
                offset: self.offset.clone().map(|value| Offset {
                    value,
                    rows: datafusion::sql::sqlparser::ast::OffsetRows::None,
                }),
                limit_by: Vec::new(),
            });
        }
        statements.pop().ok_or(BROKEN)
    }
}

/// The table of the default schema `name` reads, by the rule of the executor.
fn table(name: &ObjectName) -> Result<String, &'static str> {
    match object_name_to_table_reference(name.clone(), true) {
        Ok(TableReference::Bare { table }) => Ok(table.to_string()),
        Ok(TableReference::Partial { schema, table }) if &*schema == "public" => {
            Ok(table.to_string())
        }
        _ => Err("it reads something other than a table of the graph"),
    }
}

fn list<T: ToString>(items: &[T]) -> String {
    let items: Vec<String> = items.iter().map(T::to_string).collect();
    items.join(", ")
}

/// The column a plain name reads, by the rule of the executor.
fn column(expr: &Expr) -> Result<String, &'static str> {
    let Expr::Identifier(name) = expr else {
        return Err("it reads something other than a plain column name");
    };
    let name = IdentNormalizer::default().normalize(name.clone());
    if name.eq_ignore_ascii_case(WHOLE_ROW) {
        return Err("it reads the whole stored row");
    }
    Ok(name)
}

/// Conditions `column <op> literal` on free columns, joined by AND, added to `found`.
fn conditions(
    expr: &Expr,
    masked: &dyn Fn(&str) -> bool,
    found: &mut Vec<(String, BinaryOperator, Value)>,
) -> Result<(), &'static str> {
    use BinaryOperator::{And, Eq, Gt, GtEq, Lt, LtEq, NotEq};
    const OTHER: &str = "a condition is not a comparison of a column with a literal";
    let Expr::BinaryOp { left, op, right } = expr else {
        return Err(OTHER);
    };
    match op {
        And => {
            conditions(left, masked, found)?;
            conditions(right, masked, found)
        }
        Eq | NotEq | Lt | LtEq | Gt | GtEq => {
            let column = column(left)?;
            if masked(&column) {
                return Err("a condition reads a masked column");
            }
            match right.as_ref() {
                Expr::Value(literal)
                    if matches!(
                        literal.value,
                        Value::Number(..) | Value::Boolean(_) | Value::SingleQuotedString(_)
                    ) =>
                {
                    found.push((column, op.clone(), literal.value.clone()));
                    Ok(())
                }
                _ => Err(OTHER),
            }
        }
        _ => Err(OTHER),
    }
}

#[cfg(test)]
mod tests {
    use super::{governed_read, ColumnMask, GovernedRead, ReadRules};

    fn mask(column: &str) -> Option<ColumnMask> {
        match column {
            "email" | "pii.email" => Some(ColumnMask::Redact),
            "born" => Some(ColumnMask::Null),
            "ssn" => Some(ColumnMask::Hash),
            "phone" | "a\"b" => Some(ColumnMask::Partial),
            _ => None,
        }
    }

    fn read(sql: &str, row_filters: &[&str]) -> Result<GovernedRead, &'static str> {
        let rules = ReadRules {
            mask: &mask,
            row_filters: row_filters.to_vec(),
        };
        governed_read(sql, &rules)
    }

    fn values(read: &GovernedRead) -> Vec<String> {
        let shown = read
            .values
            .iter()
            .map(|(name, value)| format!("{name}={value}"));
        shown.collect()
    }

    // spec: MEDULLA-FEDERATED-QUERY-R706.3
    // spec: MEDULLA-FEDERATED-QUERY-R706.13
    #[test]
    fn a_read_holds_its_masks_and_row_filters() {
        for (sql, statement, held) in [
            (
                "select \"pii.email\", born, SSN, phone from public.T;",
                "SELECT \"pii.email\", \"born\", \"ssn\", \"phone\" FROM \"t\"",
                vec![
                    "pii.email='[REDACTED]'",
                    "born=NULL",
                    "ssn=sha256(\"ssn\")",
                    "phone=mask_partial(\"phone\")",
                ],
            ),
            (
                "SELECT \"a\"\"b\" FROM \"T\"",
                "SELECT \"a\"\"b\" FROM \"T\"",
                vec!["a\"b=mask_partial(\"a\"\"b\")"],
            ),
            (
                "SELECT id FROM nodes -- all\n WHERE Type = 'P' AND n > 3 \
                 ORDER BY note DESC LIMIT 5 OFFSET 2",
                "SELECT \"id\" FROM \"nodes\" WHERE \"type\" = 'P' AND \"n\" > 3 \
                 ORDER BY \"note\" DESC LIMIT 5 OFFSET 2",
                vec!["id=\"id\"", "type=\"type\"", "n=\"n\"", "note=\"note\""],
            ),
        ] {
            let read = read(sql, &["a = 1 OR b = 2"]).expect(sql);
            assert_eq!(read.statement.to_string(), statement);
            assert_eq!(values(&read), held);
            assert_eq!(read.row_filters[0].to_string(), "a = 1 OR b = 2");
        }
        for unreadable in [
            "region = 'eu') OR (1 = 1",
            "region = 'eu' LIMIT 1",
            "",
            "a = 1; b",
        ] {
            assert!(
                read("SELECT id FROM t", &[unreadable]).is_err(),
                "{unreadable}"
            );
        }
    }

    // spec: MEDULLA-FEDERATED-QUERY-R706.13
    #[test]
    fn a_read_in_another_form_is_refused() {
        for sql in [
            "SELECT * FROM nodes",
            "SELECT PROPS FROM nodes",
            "SELECT note FROM pg_catalog.pg_class",
            "SELECT email\u{a0}x FROM nodes",
            "SELECT note FROM nodes WHERE id\u{a0}is\u{a0}not\u{a0}null",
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
            assert!(read(sql, &[]).is_err(), "{sql}");
        }
    }
}
