//! Who may write a foreign source into a query (MEDULLA-UNIFIED-DATA-PLANE-R942).
//!
//! A source is an address the engine connects to. Registering one needs `federation:admin`, and
//! so does writing one out in a query. Every other caller names a registered source it may read.

/// The action that registers a foreign source.
pub const REGISTER_ACTION: &str = "federation:admin";

/// The refusal code of a source written into a query by a caller who may not register one.
pub const INLINE_SOURCE_FORBIDDEN: &str = "INLINE_SOURCE_FORBIDDEN";

/// The refusal of such a source. It names neither the address nor the kind of the source.
pub fn refusal() -> String {
    format!(
        "{INLINE_SOURCE_FORBIDDEN}: a source written inside a query needs {REGISTER_ACTION}; \
         ask an administrator to register the source, then read it by its name"
    )
}

/// The right of one administrator to write sources into queries. It exists only for a caller who
/// may administer or whose scopes name [`REGISTER_ACTION`], so there is no way to switch the
/// check off.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InlineSourceGrant {
    administrator: String,
}

impl InlineSourceGrant {
    /// The grant of `agent`, whom the request's one verdict found to be an administrator
    /// (MEDULLA-IDENTITY-R945).
    pub fn for_administrator(agent: &str) -> Self {
        Self {
            administrator: agent.to_string(),
        }
    }

    /// The grant of `agent`, or `None` when its verified `scopes` do not name
    /// [`REGISTER_ACTION`]. A scope that covers everything is asked as the administrator right.
    pub fn for_scopes<S: AsRef<str>>(agent: &str, scopes: &[S]) -> Option<Self> {
        scopes
            .iter()
            .any(|scope| matches!(scope.as_ref(), "federation:*" | REGISTER_ACTION))
            .then(|| Self::for_administrator(agent))
    }

    /// The agent that holds the right.
    pub fn administrator(&self) -> &str {
        &self.administrator
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: MEDULLA-UNIFIED-DATA-PLANE-R942
    #[test]
    fn only_a_caller_who_may_register_a_source_gets_the_grant() {
        for scope in ["federation:*", "federation:admin"] {
            let grant = InlineSourceGrant::for_scopes("operator", &["kg:read", scope]);
            assert_eq!(grant.expect(scope).administrator(), "operator");
        }
        for scopes in [
            &[][..],
            &["kg:read", "kg:write", "query:unified", "sparql:read"][..],
            &["federation:read", "federation", "federation:admin:x"][..],
            &["*", "kg:admin"][..],
        ] {
            assert_eq!(InlineSourceGrant::for_scopes("reader", scopes), None);
        }
    }
}
