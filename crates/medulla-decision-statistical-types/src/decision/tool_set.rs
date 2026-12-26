//! The tools a question may see (MEDULLA-DECISION-ENGINE-R134.110.8).
//!
//! The host knows which servers and tools a person, or a run on their behalf, may use; the
//! library of the tenant holds more. So every question about tools names its set, and the
//! ranking, the reasons and the sealed premises come from that set alone.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use medulla_method_contract::contract::BoundedVec;
use medulla_method_contract::refusal_code::RefusalCode;

/// Most servers one request may name.
pub const MAX_ASKED_SERVERS: usize = 1024;
/// Most single tools one request may name beside its servers.
pub const MAX_ASKED_TOOLS: usize = 4096;

/// A question about tools names no set, and the asker is not the System identity.
pub const TOOL_SET_REQUIRED: RefusalCode = RefusalCode::new("TOOL_SET_REQUIRED");

/// The parameter of a question that carries its set by itself: [`AskedTools`].
pub const TOOL_SET_PARAM: &str = "tool_set";

/// The value of [`TOOL_SET_PARAM`], for a question whose own parameters have no place for a set.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct AskedTools {
    /// The servers all of whose tools, prompts, resources and skills take part.
    #[serde(default)]
    pub servers: Option<BoundedVec<String, MAX_ASKED_SERVERS>>,
    /// Single tools that take part beside them.
    #[serde(default)]
    pub tools: Option<BoundedVec<String, MAX_ASKED_TOOLS>>,
}

impl AskedTools {
    /// The set these fields name.
    pub fn tool_set(&self) -> ToolSet {
        ToolSet::of(&self.servers, &self.tools)
    }
}

/// The servers and the single tools a question names. Without both it is the whole tenant; an
/// empty list names no tool.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ToolSet {
    servers: Option<BTreeSet<String>>,
    single: Option<BTreeSet<String>>,
}

impl ToolSet {
    /// The set of the `servers` and `tools` fields of a question.
    pub fn of(
        servers: &Option<BoundedVec<String, MAX_ASKED_SERVERS>>,
        tools: &Option<BoundedVec<String, MAX_ASKED_TOOLS>>,
    ) -> Self {
        let servers = servers.as_ref().map(BoundedVec::as_slice);
        Self::new(servers, tools.as_ref().map(BoundedVec::as_slice))
    }

    /// The set of these names.
    pub fn new(servers: Option<&[String]>, tools: Option<&[String]>) -> Self {
        let names = |list: &[String]| list.iter().cloned().collect();
        Self {
            servers: servers.map(names),
            single: tools.map(names),
        }
    }

    /// Whether the question names no set.
    pub fn is_whole(&self) -> bool {
        self.servers.is_none() && self.single.is_none()
    }

    /// Whether the tool `tool_id`, served by `connector`, is in the set.
    pub fn holds(&self, tool_id: &str, connector: &str) -> bool {
        self.is_whole() || self.names_server(connector) || self.names_tool(tool_id)
    }

    /// Whether the set names this server.
    pub fn names_server(&self, connector: &str) -> bool {
        let servers = self.servers.as_ref();
        servers.is_some_and(|servers| servers.contains(connector))
    }

    fn names_tool(&self, tool_id: &str) -> bool {
        let single = self.single.as_ref();
        single.is_some_and(|single| single.contains(tool_id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: MEDULLA-DECISION-ENGINE-R134.110.8
    #[test]
    fn an_absent_set_is_the_tenant_and_an_empty_one_is_nothing() {
        let list =
            |names: &[&str]| -> Vec<String> { names.iter().map(|n| n.to_string()).collect() };
        let whole = ToolSet::new(None, None);
        assert!(whole.is_whole() && whole.holds("t", "s"));
        let empty = ToolSet::new(Some(&[]), None);
        assert!(!empty.is_whole() && !empty.holds("t", "s") && !empty.holds("t", ""));
        assert!(!ToolSet::new(None, Some(&[])).holds("t", "s"));
        let both = ToolSet::new(Some(&list(&["s"])), Some(&list(&["u"])));
        assert!(both.holds("t", "s") && both.holds("u", "other") && !both.holds("t", "other"));
    }
}
