//! The rows the row filters of a graph leave (MEDULLA-FEDERATED-QUERY-R706.13).

use medulla_exec_incremental::exec::PlanCtx;
use medulla_exec_incremental::rowset::RowSet;
use medulla_graph_core::graph::GraphView;
use medulla_sql_lang::sql::governed_read::condition;
use medulla_sql_lang::sql::row_condition::RowCondition;
use serde_json::Value;

/// What a caller is told of a condition that failed on a stored value while a policy binds it.
const NOT_JUDGED: &str = "a condition of the query cannot be judged on the rows it meets";

/// `error`, or the one text for every error when a policy binds the caller: the error of a
/// comparison quotes the stored value.
pub(super) fn told(ctx: &PlanCtx, error: String) -> String {
    let principal = ctx.principal.map_or("", |principal| principal.0);
    if !ctx.policies.is_some_and(|set| set.binds(principal)) {
        return error;
    }
    tracing::warn!("a condition of a query under a policy failed on the rows it met");
    NOT_JUDGED.to_owned()
}

/// The row filters of the graph, each judged on one row at a time.
pub(super) struct Permitted<'a> {
    view: &'a GraphView,
    /// `None` when one of them is no condition on a row: nothing is permitted then.
    filters: Option<Vec<RowCondition>>,
}

impl<'a> Permitted<'a> {
    /// The row filters `ctx` runs under; `None` when there is none.
    pub(super) fn of(ctx: &PlanCtx<'a>) -> Option<Self> {
        let policies = ctx.policies.filter(|policies| policies.hides_rows())?;
        let filters = policies.row_filters.iter();
        let read = filters.map(|filter| condition(&filter.predicate));
        Some(Self {
            view: ctx.view,
            filters: read.collect::<Result<_, _>>().ok(),
        })
    }

    /// The rows of `found` every filter keeps, in their order.
    pub(super) fn rows(&self, found: RowSet) -> RowSet {
        let ids = found.rows().iter().map(|row| row.id.as_str());
        let kept = ids.filter(|id| self.keeps(id)).collect();
        found.intersect_keep_order(&kept)
    }

    fn keeps(&self, id: &str) -> bool {
        let (Some(filters), Some(blob)) = (&self.filters, self.view.node_properties.get(id)) else {
            return false;
        };
        let Ok(row) = medulla_types::msgpack::decode_property_object(blob.as_slice()) else {
            return false;
        };
        // A property of the name `id` is not the id of the node.
        let value = |column: &str| match column {
            "id" => Some(Value::String(id.to_owned())),
            _ => row.get(column).cloned(),
        };
        filters
            .iter()
            .all(|filter| filter.holds(&value) == Some(true))
    }
}
