//! Which query policies bind a caller at a door (MEDULLA-FEDERATED-QUERY-R706.13).
//!
//! A door that does not apply the policies of a graph asks here whether one binds its caller,
//! and refuses when one does. A policy that cannot be read binds everybody.

use medulla_graph_core::graph::{GraphCore, GraphView};
use medulla_query_types::wire::{Op, Plan, Pred};

use crate::policy_mask::{
    load_policy_set, PolicyLoadError, PolicySet, CLASSIFICATION_CLAIM_LABEL, QUERY_POLICY_LABEL,
};

/// The refusal of a read or write that cannot keep the policies of its graph.
pub const UNSUPPORTED: &str = "POLICY_REWRITE_UNSUPPORTED_QUERY";

/// The policies of `tenant` in `core`, the complete graph; `None` when it holds none. A graph that
/// never stored a policy is told by a mark it keeps; in another only the rows a policy is made of
/// are decoded.
pub fn stored_policies(
    core: &GraphCore,
    tenant: &str,
) -> Result<Option<PolicySet>, PolicyLoadError> {
    if !core.names_policy() {
        return Ok(None);
    }
    let mut view = GraphView::default();
    if core.is_superseded() {
        // The request reads an older image. A policy written since binds it all the same.
        medulla_semantic_index::unreadable::at_present(|| policy_rows(core, &mut view));
        let now = std::mem::take(&mut view.node_properties);
        policy_rows(core, &mut view);
        for (id, row) in now {
            let known = view.node_properties.get(&id);
            if known.is_some_and(|known| *known == row) {
                continue;
            }
            let id = if known.is_some() {
                format!("{id}\0now")
            } else {
                id
            };
            view.node_properties.insert(id, row);
        }
    } else {
        policy_rows(core, &mut view);
    }
    if view.node_properties.is_empty() {
        return Ok(None);
    }
    load_policy_set(tenant, &view)
        .inspect_err(|error| {
            tracing::warn!(
                code = error.code,
                record = %error.record,
                field = error.field,
                "a query policy cannot be applied"
            );
        })
        .map(Some)
}

/// Put the rows a policy of `core` is made of into `view`; none when it holds no policy.
fn policy_rows(core: &GraphCore, view: &mut GraphView) {
    let policies = core.get_nodes_by_label(QUERY_POLICY_LABEL, 0);
    if policies.is_empty() {
        return;
    }
    for rows in [
        policies,
        core.get_nodes_by_label(CLASSIFICATION_CLAIM_LABEL, 0),
        core.get_nodes_by_label(medulla_identity_types::classification::MARKING_LABEL, 0),
    ] {
        view.node_properties
            .extend(rows.into_iter().map(|(id, row)| (id, row.into())));
    }
}

impl PolicySet {
    /// Whether a mask covers `column` for `principal`.
    pub fn masks_from(&self, column: &str, principal: &str) -> bool {
        self.binding_mask(column, principal).is_some()
    }

    /// Whether a row filter hides rows. It binds everybody.
    pub fn hides_rows(&self) -> bool {
        !self.row_filters.is_empty()
    }

    /// Whether a mask or a row filter holds values or rows back from `principal`.
    pub fn withholds(&self, principal: &str) -> bool {
        self.hides_rows()
            || self
                .masks
                .iter()
                .any(|mask| !mask.principals_exempt.iter().any(|name| name == principal))
    }

    /// Whether any policy binds `principal`.
    pub fn binds(&self, principal: &str) -> bool {
        self.has_shapes() || self.withholds(principal)
    }

    /// Whether `principal` may replace the stored row `row`: nothing of it is held back.
    pub fn may_replace(&self, row: &serde_json::Value, principal: &str) -> bool {
        !self.hides_rows()
            && !self.has_shapes()
            && row.as_object().is_some_and(|fields| {
                !fields
                    .keys()
                    .any(|column| self.masks_from(column, principal))
            })
    }

    /// Refuse a plan the policies cannot be kept in: a condition or an order on a masked column,
    /// a row filter behind a cut, and every step that reads rows beside the ones it is given.
    pub fn check_plan(&self, plan: &Plan, principal: &str) -> Result<(), String> {
        if !self.withholds(principal) {
            return Ok(());
        }
        let refuse = |what: &str| Err(format!("{UNSUPPORTED}: {what}"));
        let mut cut = false;
        for op in &plan.ops {
            match op {
                Op::Scan { .. } | Op::ScanAll {} | Op::RequireNonEmpty { .. } => {}
                Op::Filter { .. } if cut => return refuse("a filter follows a cut of the rows"),
                Op::Filter { preds } => {
                    if !preds.iter().all(|pred| self.reads_free(pred, principal)) {
                        return refuse("a condition reads a column a policy masks");
                    }
                }
                Op::Order { keys } => {
                    cut = true;
                    if keys
                        .iter()
                        .any(|key| self.masks_from(&key.field, principal))
                    {
                        return refuse("the order reads a column a policy masks");
                    }
                }
                Op::Skip { .. } | Op::Limit { .. } => cut = true,
                Op::Project { .. } => {}
                _ => return refuse("a step of the plan does not apply the policies of the graph"),
            }
        }
        Ok(())
    }

    /// Refuse a SPARQL read of `principal` under a mask or a row filter: the text of the query does
    /// not tell which variable holds which column. A proof (`explain`) names triples no shape judges.
    pub fn check_sparql(&self, principal: &str, explain: bool) -> Result<(), String> {
        if explain && self.binds(principal) {
            return Err(format!(
                "{UNSUPPORTED}: a proof does not apply the policies of the graph"
            ));
        }
        if self.hides_rows() {
            return Err(format!(
                "{UNSUPPORTED}: a row filter of the graph does not apply to SPARQL"
            ));
        }
        if self.withholds(principal) {
            return Err(
                "POLICY_SPARQL_MASK_UNSUPPORTED: SPARQL does not mask a column of the graph"
                    .to_string(),
            );
        }
        Ok(())
    }

    /// Whether `pred` reads only columns no mask covers; a condition of another kind may not.
    fn reads_free(&self, pred: &Pred, principal: &str) -> bool {
        match pred {
            Pred::Eq { prop, .. }
            | Pred::GtNum { prop, .. }
            | Pred::LtNum { prop, .. }
            | Pred::Cmp { prop, .. }
            | Pred::In { prop, .. }
            | Pred::Between { prop, .. }
            | Pred::IsNull { prop } => !self.masks_from(prop, principal),
            Pred::And { preds } | Pred::Or { preds } => {
                preds.iter().all(|pred| self.reads_free(pred, principal))
            }
            Pred::Not { pred } => self.reads_free(pred, principal),
            _ => false,
        }
    }
}

/// Why a door that applies no policy refuses `principal` in `core`; `None` when nothing binds.
pub fn refusal(core: &GraphCore, tenant: &str, principal: &str) -> Option<String> {
    match stored_policies(core, tenant) {
        Ok(None) => None,
        Ok(Some(set)) => set.binds(principal).then(|| {
            format!("{UNSUPPORTED}: a query policy of the graph binds the caller, and this way does not apply it")
        }),
        Err(unreadable) => Some(unreadable.to_string()),
    }
}
