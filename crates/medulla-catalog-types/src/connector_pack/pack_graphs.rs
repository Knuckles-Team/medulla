//! The graphs of a tenant's connector packs, before the rights of a reader are asked.

/// The pack graphs a question reads although its caller did not name them. The names come out
/// only through [`PackGraphs::judged`], so no graph of a pack is opened before the rules of the
/// reader are asked (MEDULLA-FEDERATED-QUERY-R768). `medulla-server-api` has the one function
/// that opens them, `open_pack_graphs`.
///
/// ```compile_fail
/// use medulla_catalog_types::connector_pack::pack_graphs::PackGraphs;
///
/// fn names(packs: PackGraphs) -> Vec<(String, String)> {
///     packs.found
/// }
/// ```
#[must_use]
pub struct PackGraphs {
    found: Vec<(String, String)>,
}

impl PackGraphs {
    /// The packs of a tenant as `(connector, graph)`.
    pub fn found(found: Vec<(String, String)>) -> Self {
        Self { found }
    }

    /// The packs but the one whose graph is `graph`, which the question names itself.
    pub fn without(mut self, graph: &str) -> Self {
        self.found.retain(|(_, name)| name != graph);
        self
    }

    /// Whether the tenant has no such pack.
    pub fn is_empty(&self) -> bool {
        self.found.is_empty()
    }

    /// Each `(connector, graph)` whose graph the reader `may_read`.
    pub fn judged(self, may_read: impl Fn(&str) -> bool) -> Vec<(String, String)> {
        let judged = self.found.into_iter();
        judged.filter(|(_, graph)| may_read(graph)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::PackGraphs;

    // spec: MEDULLA-FEDERATED-QUERY-R768
    #[test]
    fn only_a_judged_pack_has_a_name() {
        let of = |names: [&str; 3]| {
            let found = names.map(|name| (name.to_string(), format!("pack__{name}")));
            PackGraphs::found(found.to_vec())
        };
        let judged = of(["a", "b", "c"])
            .without("pack__a")
            .judged(|graph| graph != "pack__b");
        assert_eq!(judged, [("c".to_string(), "pack__c".to_string())]);
        assert!(of(["a", "b", "c"]).judged(|_| false).is_empty());
        assert!(PackGraphs::found(Vec::new()).is_empty());
    }
}
