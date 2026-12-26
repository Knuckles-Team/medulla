//! Predicates on a SQL source's declared columns (MEDULLA-FEDERATED-QUERY-R069.1).
//!
//! A `Sql` registration names the columns a query may read in `columns`. A `WHERE` that
//! directly follows the source's scan and names one of them speaks about the outside row, not
//! about a graph node: [`claim`] takes those predicates out of the local filter before the
//! plan is optimized, and [`filtered_statement`] puts them into the statement the source runs.
//! No local residual exists for them, because a graph node does not hold the column, so a
//! predicate the source cannot take is refused and never dropped.

use medulla_exec_incremental::sql_text::{quote_identifier, render_literal, SqlDialect};
use medulla_federation_foreign_sources::federation::ForeignSourceRegistry;
use medulla_federation_foreign_sources::federation_opt::session::{scans_of, FederationSession};
use medulla_query_types::wire::{CmpOp, ForeignSourceSpec, Op, Pred, PredLiteral};

use super::sql::{is_filtered_statement, statement_body, WRAP_ALIAS};

/// Move the predicates on declared source columns out of `ops` and onto `session`, keyed by
/// the scan they follow.
pub(super) fn claim(
    ops: Vec<Op>,
    registry: Option<&ForeignSourceRegistry>,
    session: &FederationSession,
) -> Vec<Op> {
    let mut claims = Vec::new();
    for (at, op) in ops.iter().enumerate() {
        let Op::ForeignScan { source, .. } = op else {
            continue;
        };
        let columns = declared_columns(source, registry);
        if columns.is_empty() {
            continue;
        }
        let (pushed, local) = match ops.get(at + 1) {
            Some(Op::Filter { preds }) => preds
                .iter()
                .cloned()
                .partition(|pred| names_any(pred, columns)),
            _ => (Vec::new(), Vec::new()),
        };
        let filter = if pushed.is_empty() || scans_of(&ops, source) == 1 {
            Ok(pushed.clone())
        } else {
            Err(
                "federation: a statement that filters a source by its own column may scan \
                 that source once"
                    .to_string(),
            )
        };
        session.set_source_filter(op, filter);
        if !pushed.is_empty() {
            claims.push((at + 1, local));
        }
    }
    let mut claims = claims.into_iter().peekable();
    let mut out = Vec::with_capacity(ops.len());
    for (at, op) in ops.into_iter().enumerate() {
        match claims.next_if(|(claimed, _)| *claimed == at) {
            Some((_, local)) if local.is_empty() => {}
            Some((_, preds)) => out.push(Op::Filter { preds }),
            None => out.push(op),
        }
    }
    out
}

/// The columns the registration of a `Sql` source permits a query to read; none for any other
/// source and for a name whose reads a host driver answers.
fn declared_columns<'a>(
    source: &'a ForeignSourceSpec,
    registry: Option<&'a ForeignSourceRegistry>,
) -> &'a [String] {
    let spec = match source {
        ForeignSourceSpec::Named { name } => registry
            .filter(|registry| registry.bound_entry(name).is_none())
            .and_then(|registry| registry.spec(name)),
        inline => Some(inline),
    };
    match spec {
        Some(ForeignSourceSpec::Sql { columns, .. }) => columns,
        _ => &[],
    }
}

/// Does `pred` read one of `columns`?
fn names_any(pred: &Pred, columns: &[String]) -> bool {
    match pred {
        Pred::And { preds } | Pred::Or { preds } => {
            preds.iter().any(|pred| names_any(pred, columns))
        }
        Pred::Not { pred } => names_any(pred, columns),
        leaf => column_of(leaf).is_some_and(|prop| columns.contains(prop)),
    }
}

/// The source columns `preds` name, sorted, for the fragment's trace.
pub(super) fn columns_of(preds: &[Pred]) -> Vec<String> {
    let mut columns: Vec<String> = preds.iter().filter_map(column_of).cloned().collect();
    columns.sort();
    columns.dedup();
    columns
}

/// The one column a pushable predicate reads.
fn column_of(pred: &Pred) -> Option<&String> {
    match pred {
        Pred::Eq { prop, .. }
        | Pred::GtNum { prop, .. }
        | Pred::LtNum { prop, .. }
        | Pred::Cmp { prop, .. }
        | Pred::In { prop, .. }
        | Pred::Between { prop, .. }
        | Pred::IsNull { prop } => Some(prop),
        Pred::Not { pred } => column_of(pred),
        _ => None,
    }
}

/// `SELECT * FROM (<query>) AS medulla_fed WHERE <preds>` over the declared `columns`, parsed
/// again to prove the source's own statement did not swallow the filter.
pub(super) fn filtered_statement(
    query: &str,
    preds: &[Pred],
    columns: &[String],
    dialect: SqlDialect,
) -> Result<String, String> {
    let terms = preds
        .iter()
        .map(|pred| condition(pred, columns, dialect))
        .collect::<Result<Vec<_>, _>>()?;
    let statement = format!(
        "SELECT * FROM ({}) AS {WRAP_ALIAS} WHERE {}",
        statement_body(query),
        terms.join(" AND ")
    );
    if is_filtered_statement(&statement, dialect) {
        Ok(statement)
    } else {
        Err("federation: the source's statement cannot take a filter".to_string())
    }
}

/// One predicate as SQL. A shape whose answer on an absent value differs between the engine
/// and SQL is refused.
fn condition(pred: &Pred, columns: &[String], dialect: SqlDialect) -> Result<String, String> {
    let column = |prop: &str| -> Result<String, String> {
        if !columns.iter().any(|known| known == prop) {
            return Err(format!(
                "federation: a source filter names '{prop}', which the source does not declare"
            ));
        }
        Ok(format!("{WRAP_ALIAS}.{}", quote_identifier(prop, dialect)?))
    };
    let compare = |prop: &str, op: &str, value: String| -> Result<String, String> {
        Ok(format!("{} {op} {value}", column(prop)?))
    };
    match pred {
        Pred::Eq { prop, value } => compare(prop, "=", render_literal(value, false, dialect)?),
        Pred::GtNum { prop, n } => compare(prop, ">", number(*n, dialect)?),
        Pred::LtNum { prop, n } => compare(prop, "<", number(*n, dialect)?),
        Pred::Cmp { prop, op, value } => compare(prop, comparison(*op), literal(value, dialect)?),
        Pred::In { prop, values } => {
            let members = values
                .iter()
                .map(|value| literal(value, dialect))
                .collect::<Result<Vec<_>, _>>()?;
            compare(prop, "IN", format!("({})", members.join(", ")))
        }
        Pred::Between { prop, lo, hi } => compare(
            prop,
            "BETWEEN",
            format!("{} AND {}", literal(lo, dialect)?, literal(hi, dialect)?),
        ),
        Pred::IsNull { prop } => Ok(format!("{} IS NULL", column(prop)?)),
        Pred::Not { pred } => match pred.as_ref() {
            Pred::IsNull { prop } => Ok(format!("{} IS NOT NULL", column(prop)?)),
            _ => Err(unsupported()),
        },
        _ => Err(unsupported()),
    }
}

fn unsupported() -> String {
    "federation: a filter on a source column takes comparisons, IN, BETWEEN and IS NULL joined \
     by AND"
        .to_string()
}

fn comparison(op: CmpOp) -> &'static str {
    match op {
        CmpOp::Eq => "=",
        CmpOp::Ne => "<>",
        CmpOp::Gt => ">",
        CmpOp::Ge => ">=",
        CmpOp::Lt => "<",
        CmpOp::Le => "<=",
    }
}

fn number(n: f64, dialect: SqlDialect) -> Result<String, String> {
    render_literal(&n.to_string(), true, dialect)
}

fn literal(value: &PredLiteral, dialect: SqlDialect) -> Result<String, String> {
    match value {
        PredLiteral::Str(text) => render_literal(text, false, dialect),
        PredLiteral::Num(n) => number(*n, dialect),
        PredLiteral::Bool(true) => Ok("TRUE".to_string()),
        PredLiteral::Bool(false) => Ok("FALSE".to_string()),
    }
}

#[cfg(all(test, feature = "federation-sql"))]
mod tests {
    use super::*;

    fn source(columns: &[&str]) -> ForeignSourceSpec {
        ForeignSourceSpec::Sql {
            dsn: "postgres://h/db".into(),
            query: "SELECT id, k FROM ext".into(),
            id_field: "id".into(),
            score_field: None,
            columns: columns.iter().map(|c| c.to_string()).collect(),
        }
    }

    fn scan(columns: &[&str]) -> Op {
        Op::ForeignScan {
            source: Box::new(source(columns)),
            join: true,
        }
    }

    fn eq(prop: &str, value: &str) -> Pred {
        Pred::Eq {
            prop: prop.into(),
            value: value.into(),
        }
    }

    fn statement(preds: &[Pred]) -> Result<String, String> {
        filtered_statement(
            "SELECT id, k FROM ext;",
            preds,
            &["k".to_string()],
            SqlDialect::Postgres,
        )
    }

    // spec: MEDULLA-FEDERATED-QUERY-R069.1
    #[test]
    fn a_declared_column_leaves_the_local_filter_and_an_undeclared_one_stays() {
        let session = FederationSession::from_env();
        let filter = Op::Filter {
            preds: vec![eq("k", "hit"), eq("type", "Row")],
        };
        let ops = claim(vec![scan(&["k"]), filter.clone()], None, &session);
        assert_eq!(
            ops,
            [
                scan(&["k"]),
                Op::Filter {
                    preds: vec![eq("type", "Row")]
                }
            ]
        );
        assert_eq!(
            session.source_filter(&scan(&["k"])),
            Ok(vec![eq("k", "hit")])
        );

        // A source that declares no column keeps the whole filter local.
        let untouched = claim(vec![scan(&[]), filter.clone()], None, &session);
        assert_eq!(untouched, [scan(&[]), filter]);
    }

    // spec: MEDULLA-FEDERATED-QUERY-R069.1
    #[test]
    fn a_filter_that_names_only_source_columns_leaves_no_local_stage() {
        let session = FederationSession::from_env();
        let ops = vec![
            scan(&["k"]),
            Op::Filter {
                preds: vec![eq("k", "hit")],
            },
            Op::Limit { k: 3 },
        ];
        assert_eq!(
            claim(ops, None, &session),
            [scan(&["k"]), Op::Limit { k: 3 }]
        );
    }

    // spec: MEDULLA-FEDERATED-QUERY-R069.1
    #[test]
    fn two_scans_of_a_filtered_source_are_refused() {
        let session = FederationSession::from_env();
        let ops = vec![
            scan(&["k"]),
            Op::Filter {
                preds: vec![eq("k", "hit")],
            },
            scan(&["k"]),
        ];
        claim(ops, None, &session);
        assert!(session.source_filter(&scan(&["k"])).is_err());
    }

    // spec: MEDULLA-FEDERATED-QUERY-R069.1
    #[test]
    fn the_filter_wraps_the_sources_statement_with_escaped_literals() {
        assert_eq!(
            statement(&[
                eq("k", "O'b"),
                Pred::Cmp {
                    prop: "k".into(),
                    op: CmpOp::Ge,
                    value: PredLiteral::Num(2.5),
                },
            ])
            .unwrap(),
            "SELECT * FROM (SELECT id, k FROM ext) AS medulla_fed \
             WHERE medulla_fed.\"k\" = 'O''b' AND medulla_fed.\"k\" >= 2.5"
        );
    }

    // spec: MEDULLA-FEDERATED-QUERY-R069.1
    #[test]
    fn a_filter_the_source_cannot_take_is_refused() {
        let either = Pred::Or {
            preds: vec![eq("k", "a"), eq("k", "b")],
        };
        assert!(statement(&[either]).is_err());
        assert!(statement(&[eq("other", "a")]).is_err());
        for query in ["SELECT id FROM ext --", "SELECT id FROM ext) AS x --"] {
            assert!(filtered_statement(
                query,
                &[eq("k", "a")],
                &["k".to_string()],
                SqlDialect::Postgres
            )
            .is_err());
        }
    }
}
