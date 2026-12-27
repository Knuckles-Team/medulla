//! The plan of a SQL text within the limits of a query (MEDULLA-FEDERATED-QUERY-R769).
//!
//! A text is short when it names a view, and the plan holds all that the view holds. So the text
//! is admitted before it is parsed, and the finished plan is measured before it is optimized.

use std::sync::Arc;

use datafusion::common::tree_node::TreeNodeRecursion;
use datafusion::logical_expr::LogicalPlan;
use datafusion::prelude::{DataFrame, SessionContext};
use datafusion::sql::sqlparser::dialect::GenericDialect;
use medulla_types::query_bounds::{admit_sql, tree_levels, QueryTooComplex};

/// The most steps that one level of a text becomes in a plan: a joined group is a scan under its
/// name, a projection and the join.
const STEPS_OF_A_LEVEL: usize = 2;

/// Plan `sql`, the dialect of the session being the default one.
pub(crate) async fn plan(ctx: &SessionContext, sql: &str) -> Result<DataFrame, String> {
    admit_sql(&GenericDialect {}, sql).map_err(|e| format!("sql: {e}"))?;
    let frame = ctx.sql(sql).await.map_err(|e| format!("sql: {e}"))?;
    admit(frame.logical_plan())?;
    Ok(frame)
}

/// Refuse a plan of more levels than an admitted text gives. The walk keeps its place in a list
/// and not on the stack.
pub(crate) fn admit(plan: &LogicalPlan) -> Result<(), String> {
    let most = STEPS_OF_A_LEVEL * tree_levels();
    // The plans of views and subqueries, each with the level it stands on.
    let mut held: Vec<(Arc<LogicalPlan>, usize)> = Vec::new();
    let mut within = walk(plan, 1, most, &mut held);
    while within {
        let Some((inner, level)) = held.pop() else {
            return Ok(());
        };
        within = walk(&inner, level, most, &mut held);
    }
    Err(format!("sql: {}", QueryTooComplex::Levels(most)))
}

/// Whether every step under `plan`, itself on `level`, stands on at most the level `most`.
fn walk(
    plan: &LogicalPlan,
    level: usize,
    most: usize,
    held: &mut Vec<(Arc<LogicalPlan>, usize)>,
) -> bool {
    let mut left = vec![(plan, level)];
    while let Some((step, level)) = left.pop() {
        if level > most {
            return false;
        }
        if let LogicalPlan::TableScan(scan) = step {
            if let Some(view) = scan.source.get_logical_plan() {
                held.push((Arc::new(view.into_owned()), level + 1));
            }
        }
        // The closure never fails, so neither does the walk over the conditions of the step.
        let _ = step.apply_subqueries(|subquery| {
            if let LogicalPlan::Subquery(inner) = subquery {
                held.push((Arc::clone(&inner.subquery), level + 1));
            }
            Ok(TreeNodeRecursion::Continue)
        });
        left.extend(step.inputs().into_iter().map(|inner| (inner, level + 1)));
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: MEDULLA-FEDERATED-QUERY-R769.2
    #[tokio::test]
    async fn views_over_views_are_measured_in_the_plan() {
        let ctx = SessionContext::new();
        let mut below = "(SELECT 1 AS a)".to_owned();
        let mut refused = None;
        for name in (0..2 * tree_levels()).map(|n| format!("v{n}")) {
            // Each text is short; the plan under it grows by some steps.
            let text = format!("SELECT a + 1 AS a FROM {below} AS t WHERE a > 0");
            match plan(&ctx, &text).await {
                Ok(frame) => ctx.register_table(&name, frame.into_view()).unwrap(),
                Err(error) => {
                    refused = Some(error);
                    break;
                }
            };
            below = name;
        }
        let refused = refused.expect("the plan of the last view is too deep");
        assert!(refused.contains("QUERY_TOO_COMPLEX"), "{refused}");
    }

    /// A worker of the server has four times this stack.
    // spec: MEDULLA-FEDERATED-QUERY-R769.2
    #[test]
    fn the_longest_queries_run_on_a_quarter_of_the_stack() {
        let longest = |first: &str, between: &str, count: usize| {
            format!("SELECT {}", vec![first; count].join(between))
        };
        let texts = [
            longest("1", " UNION ALL SELECT ", 499),
            longest("1", " + ", 499),
        ];
        let rows = std::thread::Builder::new()
            .stack_size(1 << 20)
            .spawn(move || {
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .build()
                    .unwrap();
                texts.map(|text| {
                    runtime.block_on(async {
                        let frame = plan(&SessionContext::new(), &text).await.unwrap();
                        let batches = frame.collect().await.unwrap();
                        batches.iter().map(|batch| batch.num_rows()).sum::<usize>()
                    })
                })
            })
            .unwrap()
            .join()
            .unwrap();
        assert_eq!(rows, [499, 1]);
    }
}
