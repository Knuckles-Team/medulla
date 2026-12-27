//! The door of the graph right (MEDULLA-IDENTITY-R779.3): the right a request needs to each graph
//! it names, asked before anything of the request is read, opened, judged or proposed.
//!
//! Two lists hold what is asked. `named.txt` has one line for each field of a method that names a
//! graph, with the right it needs. `without_own.txt` has the methods that do not use the graph
//! their request itself is addressed to, each with the reason and the place that shows it; every
//! other method needs the right to that graph. A form of a listed method that does use the graph
//! is in [`own_of_a_form`]. A graph inside a statement, a query or an update, is asked about where
//! the statement is parsed, before any graph is opened.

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
        .filter_map(|line| Some(line.split_once(": ")?.0))
        .collect()
});

/// The right a form of a method in `without_own.txt` needs to the graph it is addressed to,
/// although the other forms do not use that graph.
fn own_of_a_form(method: &Method) -> Option<AccessLevel> {
    use medulla_agent_types::agent_library::AgentLibraryOp;
    use medulla_identity_core_types::acl::RbacAdminOp;
    match method {
        // The entry is published and then cataloged in the graph.
        Method::AgentLibrary {
            op: AgentLibraryOp::Publish { .. },
        } => Some(AccessLevel::Write),
        // The datasets of a product are nodes of the graph; the share of each has its own rule.
        Method::AccessRequestDecide { .. } => Some(AccessLevel::Read),
        // The share of a node; its owner need not be an administrator.
        Method::RbacAdmin {
            op: RbacAdminOp::ShareGrant(_) | RbacAdminOp::ShareRevoke(_),
        } => Some(AccessLevel::Read),
        // The scoped index is committed into the graph; an unscoped one is only computed.
        Method::IndexRepository { scope, .. } => scope.as_ref().map(|_| AccessLevel::Write),
        // Who may write a shared key has a right of its own on top of this one.
        Method::KvGet { shared, .. }
        | Method::KvPut { shared, .. }
        | Method::KvDelete { shared, .. }
        | Method::KvScan { shared, .. }
        | Method::KvCas { shared, .. }
        | Method::KvDeclareNamespace { shared, .. }
        | Method::KvNamespaceDeclaration { shared, .. } => shared.then_some(AccessLevel::Read),
        _ => None,
    }
}

/// The graph whose watermark `method` awaits. A projection without a consumer belongs to the
/// tenant, and its graph may not exist yet.
fn awaited(method: &Method) -> Option<String> {
    use medulla_catalog_source_types::await_watermark::WatermarkResource;
    let Method::AwaitWatermark { resource, .. } = method else {
        return None;
    };
    match WatermarkResource::parse(resource)? {
        WatermarkResource::Graph(graph) => Some(graph),
        WatermarkResource::Projection { consumer, graph } => consumer.map(|_| graph),
        WatermarkResource::Catalog(_) => None,
    }
}

/// Whether `method` writes and answers with rows of the graph, made now or kept from before. Who
/// is denied reading the graph is told none, whatever it may write (MEDULLA-FEDERATED-QUERY-R770.9).
fn answers_with_kept_rows(method: &Method) -> bool {
    matches!(
        method,
        Method::StoredQueryCall { .. } | Method::LiveArtifactRefresh { .. }
    )
}

/// The graphs `method`, addressed to `own`, needs a right to, each with that right.
fn asked(method: &Method, own: &str) -> Vec<(String, AccessLevel)> {
    let name: &'static str = method.into();
    let named = NAMED.get(name).map(Vec::as_slice).unwrap_or_default();
    let of_method = graph_op_access_level(method);
    let of_own = if WITHOUT_OWN.contains(name) {
        own_of_a_form(method)
    } else {
        Some(of_method)
    };
    let mut asked: Vec<_> = of_own
        .map(|right| (own.to_string(), right))
        .into_iter()
        .collect();
    asked.extend(awaited(method).map(|graph| (graph, AccessLevel::Read)));
    if answers_with_kept_rows(method) {
        asked.push((own.to_string(), AccessLevel::Read));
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
