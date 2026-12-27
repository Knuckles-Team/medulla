//! The tools a question may see (MEDULLA-DECISION-ENGINE-R134.110.8).
//!
//! The host knows which servers and tools a person, or a run on their behalf, may use; the
//! library of the tenant holds more. So every question about tools names its set, and the
//! ranking, the reasons and the sealed premises come from that set alone.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use medulla_types_contract::contract::BoundedVec;
use medulla_types_contract::refusal_code::RefusalCode;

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
    pub fn tool_set(&self) -> StatedSet {
        StatedSet::of(&self.servers, &self.tools)
    }
}

/// The servers and the single tools a question names. Without both it is the whole tenant; an
/// empty list names no tool.
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct ToolSet {
    servers: Option<BTreeSet<String>>,
    single: Option<BTreeSet<String>>,
}

/// The set as the asker states it. A stated set grants nothing: it opens no tool before
/// [`StatedSet::seen_by`] has left out what the rules take from the asker, so no reader of the
/// library can use it as it came (MEDULLA-DECISION-ENGINE-R134.110.10).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StatedSet(ToolSet);

impl StatedSet {
    /// The set of the `servers` and `tools` fields of a question.
    pub fn of(
        servers: &Option<BoundedVec<String, MAX_ASKED_SERVERS>>,
        tools: &Option<BoundedVec<String, MAX_ASKED_TOOLS>>,
    ) -> Self {
        let servers = servers.as_ref().map(BoundedVec::as_slice);
        Self(ToolSet::new(
            servers,
            tools.as_ref().map(BoundedVec::as_slice),
        ))
    }

    /// Whether the question names no set.
    pub fn is_whole(&self) -> bool {
        self.0.is_whole()
    }

    /// What of the set the asker may see. `shows` says whether a connector is shown to it; one
    /// that is not leaves the set with its tools, as if the question had not named it.
    pub fn seen_by(&self, shows: impl Fn(&str) -> bool) -> ToolSet {
        let kept = |names: &BTreeSet<String>, connector: fn(&str) -> Option<&str>| {
            let mut known: BTreeMap<String, bool> = BTreeMap::new();
            let mut shown =
                |name: &str| *known.entry(name.to_string()).or_insert_with(|| shows(name));
            names
                .iter()
                .filter(|name| connector(name.as_str()).is_none_or(&mut shown))
                .cloned()
                .collect()
        };
        let servers = self.0.servers.as_ref();
        let single = self.0.single.as_ref();
        ToolSet {
            servers: servers.map(|names| kept(names, |name| Some(name))),
            single: single.map(|names| kept(names, connector_of)),
        }
    }
}

/// The connector whose pack brought the component `id`, by its id: `mcp:<connector>/...`.
fn connector_of(id: &str) -> Option<&str> {
    let (connector, _) = id.strip_prefix("mcp:")?.split_once('/')?;
    Some(connector)
}

impl ToolSet {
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

    // spec: MEDULLA-DECISION-ENGINE-R134.110.10
    #[test]
    fn a_connector_that_is_not_shown_leaves_the_set_with_its_tools() {
        let list = |names: &[&str]| {
            names
                .iter()
                .map(|name| name.to_string())
                .collect::<Vec<_>>()
        };
        let named = |names: &[&str]| Some(BoundedVec::new(list(names)).unwrap());
        let stated = StatedSet::of(
            &named(&["shut", "open"]),
            &Some(BoundedVec::new(list(&["mcp:shut/tool/a", "mcp:far/tool/b", "own"])).unwrap()),
        );
        let seen = stated.seen_by(|connector| connector != "shut");
        assert!(!seen.holds("mcp:shut/tool/a", "shut"));
        assert!(!seen.names_server("shut"));
        assert!(seen.holds("mcp:open/tool/a", "open"));
        assert!(seen.holds("mcp:far/tool/b", "far"));
        assert!(seen.holds("own", ""));
        // A set of nothing but what is not shown is a set of nothing, not the whole tenant.
        let shut = StatedSet::of(&named(&["shut"]), &None).seen_by(|_| false);
        assert!(!shut.is_whole());
        assert!(!shut.holds("mcp:open/tool/a", "open"));
    }
}
