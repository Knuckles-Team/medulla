//! The door of the graph right (MEDULLA-IDENTITY-R779.3): the right a request needs to each graph
//! it names, asked before anything of the request is read, opened, judged or proposed.
//!
//! Two lists hold what is asked. `named.txt` has one line for each field of a method that names a
//! graph, with the right it needs. `without_own.txt` has the methods that do not use the graph
//! their request itself is addressed to; every other method needs the right to that graph.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, LazyLock};

use medulla_isolation::isolation::AccessLevel;
use medulla_protocol_types::protocol::{Method, Request};
use medulla_server_api::state::ServerState;
use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;
use medulla_server_auth::access::{
    admits_tenant_control_work_item, graph_op_access_level, graph_right_refusal,
};
use tokio::sync::RwLock;

use super::policy_door::texts_under_graph_keys;

/// One line of `named.txt`.
#[derive(Debug, PartialEq, Eq)]
struct Named {
    /// The keys from the parameters of the method down to the name, joined by dots.
    path: &'static str,
    /// The right the method needs, or `None` for the one its operation needs.
    right: Option<AccessLevel>,
    /// Whether a request that leaves the name out means the graph it is addressed to.
    or_own: bool,
    /// Whether the name may be the feed of a view, `view:<name>`. The handler asks the right to
    /// the graph the view is defined over.
    or_view: bool,
}

static NAMED: LazyLock<HashMap<&'static str, Vec<Named>>> = LazyLock::new(|| {
    let mut found: HashMap<_, Vec<_>> = HashMap::new();
    for line in include_str!("graph_right/named.txt").lines() {
        let mut words = line.split(' ');
        let (Some(method), Some(path)) = (words.next(), words.next()) else {
            continue;
        };
        let right = match words.next() {
            Some("read") => Some(AccessLevel::Read),
            Some("method") => None,
            // A word nobody knows asks the stronger right.
            _ => Some(AccessLevel::Write),
        };
        let also = words.next();
        found.entry(method).or_default().push(Named {
            path,
            right,
            or_own: also == Some("own"),
            or_view: also == Some("view"),
        });
    }
    found
});

static WITHOUT_OWN: LazyLock<HashSet<&'static str>> = LazyLock::new(|| {
    include_str!("graph_right/without_own.txt")
        .lines()
        .collect()
});

/// The graphs `method`, addressed to `own`, needs a right to, each with that right.
fn asked(method: &Method, own: &str) -> Vec<(String, AccessLevel)> {
    let name: &'static str = method.into();
    let named = NAMED.get(name).map(Vec::as_slice).unwrap_or_default();
    let uses_own = !WITHOUT_OWN.contains(name);
    if !uses_own && named.is_empty() {
        return Vec::new();
    }
    let of_method = graph_op_access_level(method);
    let mut asked = Vec::new();
    if uses_own {
        asked.push((own.to_string(), of_method));
    }
    if !named.is_empty() {
        let texts = texts_under_graph_keys(method);
        asked.extend(asked_by_name(named, &texts, own, of_method));
    }
    asked
}

/// What the lines `named` ask about `texts`, the graph keys of a request with what they hold.
fn asked_by_name(
    named: &[Named],
    texts: &[(String, String)],
    own: &str,
    of_method: AccessLevel,
) -> Vec<(String, AccessLevel)> {
    let mut asked = Vec::new();
    for line in named {
        let right = line.right.unwrap_or(of_method);
        let before = asked.len();
        let names = texts
            .iter()
            .filter(|(path, graph)| path == line.path && !graph.is_empty())
            .filter(|(_, graph)| !(line.or_view && graph.starts_with("view:")));
        asked.extend(names.map(|(_, graph)| (graph.clone(), right)));
        if line.or_own && asked.len() == before {
            asked.push((own.to_string(), right));
        }
    }
    asked
}

/// Why `req` stops at the door: the caller lacks the right to a graph it names. A graph nobody
/// created is refused in the same words, unless the caller could use a graph of that name.
pub async fn refusal(
    state: &Arc<RwLock<ServerState>>,
    req: &Request,
    verified: &VerifiedRequestContext,
) -> Option<String> {
    let asked = asked(&req.method, &req.graph);
    if asked.is_empty() {
        return None;
    }
    let state = state.read().await;
    let caller = Some(verified.agent_id());
    asked.iter().find_map(|(graph, right)| {
        // MEDULLA-IDENTITY-R763: the rule of the row decides the calls of a tenant on its own
        // work items.
        if admits_tenant_control_work_item(&state.isolation, caller, graph, &req.method) {
            return None;
        }
        graph_right_refusal(&state, caller, graph, *right)
    })
}

#[cfg(test)]
mod tests;
