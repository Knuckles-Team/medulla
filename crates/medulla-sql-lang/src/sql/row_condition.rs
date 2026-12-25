//! The condition of a row filter policy, judged one row at a time
//! (MEDULLA-FEDERATED-QUERY-R706.13).
//!
//! Each row is judged by its own values: what another row holds changes neither the answer nor the
//! type a value is compared as, and no value makes the condition fail.

use std::cmp::Ordering;

use datafusion::sql::sqlparser::ast::{BinaryOperator, Expr, UnaryOperator, Value as Literal};
use serde_json::{Number, Value};

/// A condition on the columns of one row.
#[derive(Debug, Clone, PartialEq)]
pub enum RowCondition {
    /// `column <op> literal`.
    Compare(String, Comparison, Value),
    /// `column IN (literal, ...)`.
    In(String, Vec<Value>),
    /// `column IS NULL`.
    IsNull(String),
    /// Every condition holds.
    And(Box<RowCondition>, Box<RowCondition>),
    /// One of the conditions holds.
    Or(Box<RowCondition>, Box<RowCondition>),
    /// The condition does not hold.
    Not(Box<RowCondition>),
}

/// How a value is compared with a literal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Comparison {
    /// `=`
    Eq,
    /// `<>`
    NotEq,
    /// `<`
    Lt,
    /// `<=`
    LtEq,
    /// `>`
    Gt,
    /// `>=`
    GtEq,
}

impl RowCondition {
    /// `expr` as a condition on one row; `None` for any other expression.
    pub fn of(expr: &Expr) -> Option<Self> {
        let both = |left: &Expr, right: &Expr| {
            Some((Box::new(Self::of(left)?), Box::new(Self::of(right)?)))
        };
        let not = |condition: Self, negated: bool| match negated {
            true => Self::Not(Box::new(condition)),
            false => condition,
        };
        match expr {
            Expr::Nested(inner) => Self::of(inner),
            Expr::UnaryOp {
                op: UnaryOperator::Not,
                expr,
            } => Some(not(Self::of(expr)?, true)),
            Expr::IsNull(column) => Some(Self::IsNull(name(column)?)),
            Expr::IsNotNull(column) => Some(not(Self::IsNull(name(column)?), true)),
            Expr::InList {
                expr,
                list,
                negated,
            } => {
                let values = list.iter().map(literal).collect::<Option<_>>()?;
                Some(not(Self::In(name(expr)?, values), *negated))
            }
            Expr::BinaryOp { left, op, right } => {
                let comparison = match op {
                    BinaryOperator::And => {
                        return both(left, right).map(|(left, right)| Self::And(left, right))
                    }
                    BinaryOperator::Or => {
                        return both(left, right).map(|(left, right)| Self::Or(left, right))
                    }
                    BinaryOperator::Eq => Comparison::Eq,
                    BinaryOperator::NotEq => Comparison::NotEq,
                    BinaryOperator::Lt => Comparison::Lt,
                    BinaryOperator::LtEq => Comparison::LtEq,
                    BinaryOperator::Gt => Comparison::Gt,
                    BinaryOperator::GtEq => Comparison::GtEq,
                    _ => return None,
                };
                Some(Self::Compare(name(left)?, comparison, literal(right)?))
            }
            _ => None,
        }
    }

    /// Adds the columns the condition reads to `found`.
    pub fn columns<'a>(&'a self, found: &mut Vec<&'a str>) {
        match self {
            Self::Compare(column, ..) | Self::In(column, _) | Self::IsNull(column) => {
                if !found.contains(&column.as_str()) {
                    found.push(column);
                }
            }
            Self::And(left, right) | Self::Or(left, right) => {
                left.columns(found);
                right.columns(found);
            }
            Self::Not(condition) => condition.columns(found),
        }
    }

    /// Whether the condition holds for the row whose values `value` tells; `None` when a missing
    /// value, or one of another kind than the literal, leaves it open. A row filter keeps a row
    /// only on `Some(true)`.
    pub fn holds(&self, value: &dyn Fn(&str) -> Option<Value>) -> Option<bool> {
        match self {
            Self::Compare(column, comparison, literal) => {
                let order = order(&value(column)?, literal)?;
                Some(match comparison {
                    Comparison::Eq => order.is_eq(),
                    Comparison::NotEq => order.is_ne(),
                    Comparison::Lt => order.is_lt(),
                    Comparison::LtEq => order.is_le(),
                    Comparison::Gt => order.is_gt(),
                    Comparison::GtEq => order.is_ge(),
                })
            }
            Self::In(column, literals) => {
                let value = value(column)?;
                let told: Vec<Option<bool>> = literals
                    .iter()
                    .map(|literal| order(&value, literal).map(Ordering::is_eq))
                    .collect();
                match told.contains(&Some(true)) {
                    true => Some(true),
                    false => (!told.contains(&None)).then_some(false),
                }
            }
            Self::IsNull(column) => Some(value(column).is_none_or(|value| value.is_null())),
            Self::And(left, right) => match (left.holds(value), right.holds(value)) {
                (Some(false), _) | (_, Some(false)) => Some(false),
                (Some(true), Some(true)) => Some(true),
                _ => None,
            },
            Self::Or(left, right) => match (left.holds(value), right.holds(value)) {
                (Some(true), _) | (_, Some(true)) => Some(true),
                (Some(false), Some(false)) => Some(false),
                _ => None,
            },
            Self::Not(condition) => condition.holds(value).map(|holds| !holds),
        }
    }
}

/// The order of `value` and `literal` when they are of one kind. A text compared with a number or a
/// boolean is read as one when it is the literal, never when it is the stored value.
fn order(value: &Value, literal: &Value) -> Option<Ordering> {
    match (value, literal) {
        (Value::String(value), Value::String(literal)) => Some(value.cmp(literal)),
        (Value::Bool(value), Value::Bool(literal)) => Some(value.cmp(literal)),
        (Value::Number(number), Value::Number(literal)) => match (whole(number), whole(literal)) {
            (Some(number), Some(literal)) => Some(number.cmp(&literal)),
            _ => number.as_f64()?.partial_cmp(&literal.as_f64()?),
        },
        (Value::Number(_), Value::String(text)) => {
            order(value, &Value::Number(number(text.trim())?))
        }
        (Value::Bool(_), Value::String(text)) => match text.trim() {
            "true" => order(value, &Value::Bool(true)),
            "false" => order(value, &Value::Bool(false)),
            _ => None,
        },
        _ => None,
    }
}

/// A whole number, exactly.
fn whole(number: &Number) -> Option<i128> {
    let signed = number.as_i64().map(i128::from);
    signed.or_else(|| number.as_u64().map(i128::from))
}

/// The number `text` says; `None` for a whole number no stored value can be, which would be read as
/// its neighbour.
fn number(text: &str) -> Option<Number> {
    let number: Number = serde_json::from_str(text).ok()?;
    let is_whole = !text.contains(['.', 'e', 'E']);
    (!is_whole || whole(&number).is_some()).then_some(number)
}

/// The column a plain name reads: the name as it is written, in any case. A policy that names no
/// column of a row must not find another one.
fn name(expr: &Expr) -> Option<String> {
    match expr {
        Expr::Identifier(name) => Some(name.value.clone()),
        Expr::Nested(inner) => name(inner),
        _ => None,
    }
}

fn literal(expr: &Expr) -> Option<Value> {
    match expr {
        Expr::Value(literal) => match &literal.value {
            Literal::Number(text, _) => number(&text.to_string()).map(Value::Number),
            Literal::SingleQuotedString(text) => Some(Value::String(text.clone())),
            Literal::Boolean(value) => Some(Value::Bool(*value)),
            _ => None,
        },
        Expr::UnaryOp {
            op: UnaryOperator::Minus,
            expr,
        } => match literal(expr)? {
            Value::Number(positive) => number(&format!("-{positive}")).map(Value::Number),
            _ => None,
        },
        Expr::Nested(inner) => literal(inner),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::RowCondition;
    use datafusion::sql::sqlparser::dialect::GenericDialect;
    use datafusion::sql::sqlparser::parser::Parser;
    use serde_json::json;

    fn condition(text: &str) -> Option<RowCondition> {
        let mut parser = Parser::new(&GenericDialect {}).try_with_sql(text).unwrap();
        RowCondition::of(&parser.parse_expr().unwrap())
    }

    // spec: MEDULLA-FEDERATED-QUERY-R706.13
    #[test]
    fn a_row_is_judged_by_its_own_values() {
        let row = json!({
            "region": "eu", "n": 5, "rate": 0.5, "open": true, "none": null, "code": "5",
            "list": [1], "tenantId": "a", "big": u64::MAX, "low": i64::MIN,
        });
        for (text, holds) in [
            ("region = 'eu'", Some(true)),
            ("region <> 'us' AND n >= 5", Some(true)),
            // A name is read as it is written, in quotes or not.
            ("REGION <> 'us'", None),
            ("tenantId = 'a' AND \"tenantId\" = 'a'", Some(true)),
            ("tenantid IS NULL AND tenantId IS NOT NULL", Some(true)),
            (
                "big = 18446744073709551615 AND big > 18446744073709551614",
                Some(true),
            ),
            ("big = '18446744073709551615'", Some(true)),
            ("low = -9223372036854775808", Some(true)),
            ("\"REGION\" = 'eu'", None),
            ("region = 'us' OR (n > 4 AND rate < 1)", Some(true)),
            ("n = '5' AND open = 'true'", Some(true)),
            ("n > -1 AND n < 5.5", Some(true)),
            ("NOT region = 'eu'", Some(false)),
            ("region IN ('us', 'eu')", Some(true)),
            ("region NOT IN ('us', 'eu')", Some(false)),
            ("n IN (1, 'x')", None),
            ("none = 1", None),
            ("NOT none = 1", None),
            ("none IS NULL AND missing IS NULL", Some(true)),
            ("region IS NOT NULL", Some(true)),
            ("missing = 'x' OR region = 'eu'", Some(true)),
            ("missing = 'x' AND region = 'us'", Some(false)),
            // A text is no number, and says nothing instead of an error.
            ("code = 5", None),
            ("region > 1", None),
            ("list = 1", None),
        ] {
            let told = condition(text)
                .and_then(|condition| condition.holds(&|column| row.get(column).cloned()));
            assert_eq!(told, holds, "{text}");
        }
        for other in [
            "lower(region) = 'eu'",
            "region = other",
            // Two columns, or a text in the wrong quotes: nobody can tell.
            "owner <> \"editor\"",
            "region IN (\"eu\")",
            "n = 18446744073709551616",
            "n > -9223372036854775809",
            "region LIKE 'e%'",
            "t.region = 'eu'",
            "region = (SELECT 'eu')",
            "1 = 1",
        ] {
            assert_eq!(condition(other), None, "{other}");
        }
    }
}
