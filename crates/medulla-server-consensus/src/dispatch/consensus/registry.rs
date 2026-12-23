use super::*;
use medulla_server_graph_request_boundary::dispatch::shared::timed_read;
use medulla_server_graph_request_boundary::dispatch::shared::MAX_REGISTER_SERVER_RESOURCES_BYTES;
use medulla_server_graph_request_boundary::dispatch::shared::MAX_REGISTER_SERVER_TTL_SECS;
use medulla_server_graph_request_boundary::dispatch::shared::MAX_REGISTER_SERVER_URL_BYTES;
use medulla_server_graph_request_boundary::dispatch::shared::MIN_REGISTER_SERVER_TTL_SECS;

use medulla_catalog_types::fleet_catalog::{is_valid_server_name, REGISTRATION_ID_PREFIX};
use medulla_kernel::kernel::dispatch_support::{with_marked_row_work, MarkedRowWork};
use medulla_protocol_types_result_contract::result_contract::cluster::RegisteredServerCursor;
use medulla_protocol_types_result_contract::result_contract::cluster::RegisteredServerListPage;
use medulla_protocol_types_result_contract::result_contract::cluster::RegisteredServerListRequest;
use medulla_protocol_types_result_contract::result_contract::cluster::RegisteredServerView;
use medulla_protocol_types_result_contract::result_contract::cluster::ServerDesiredState;
use medulla_protocol_types_result_contract::result_contract::cluster::ServerTransport;
use medulla_protocol_types_result_contract::result_contract::cluster::MAX_REGISTERED_SERVER_PAGE_ENTRIES;
use medulla_protocol_types_result_contract::result_contract::cluster::REGISTERED_SERVER_LIST_SCHEMA_VERSION;
use medulla_types_contract::contract::{BoundedVec, Digest256};

pub const REGISTRY_GRAPH: &str = "__commons__";
const REGISTERED_SERVER_SNAPSHOT_DOMAIN: &[u8] = b"eg/registered-server-snapshot/v2";
const REGISTRY_CURSOR_STALE: &str =
    "REGISTRY_CURSOR_STALE: registered-server snapshot changed; restart from the first page";

/// Civil (proleptic Gregorian) `(year, month, day)` from a days-since-1970-01-01
/// count -- Howard Hinnant's `civil_from_days`, the SAME proven, dependency-free
/// algorithm `medulla-rdf`'s `sparql::civil_from_days` already uses for XSD `dateTime`
/// formatting (deliberately re-derived here rather than imported: the facade
/// does not otherwise depend on `medulla-rdf` internals, and this is a small, fully
/// self-contained pure function).
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097; // [0, 146096]
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365; // [0, 399]
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // [0, 365]
    let mp = (5 * doy + 2) / 153; // [0, 11]
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32; // [1, 31]
    let m = (if mp < 10 { mp + 3 } else { mp - 9 }) as u32; // [1, 12]
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// Render `unix_secs` as `%Y-%m-%dT%H:%M:%SZ` -- the SAME format au's
/// `engine_ingestion.ingest_mcp_server`/`engine_mcp_discovery.check_server_freshness`
/// already read/write for a `:Server` node's `timestamp` field, so an
/// engine-registered server stays readable by the existing au freshness check.
fn format_iso8601_seconds(unix_secs: u64) -> String {
    let secs = unix_secs as i64;
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    let (hh, mm, ss) = (rem / 3600, (rem % 3600) / 60, rem % 60);
    format!("{y:04}-{m:02}-{d:02}T{hh:02}:{mm:02}:{ss:02}Z")
}

/// Recursively sort JSON object keys so semantically identical resource maps
/// have one digest representation regardless of their original insertion order.
fn canonical_json(value: serde_json::Value) -> serde_json::Value {
    match value {
        serde_json::Value::Array(values) => {
            serde_json::Value::Array(values.into_iter().map(canonical_json).collect())
        }
        serde_json::Value::Object(values) => {
            let sorted: std::collections::BTreeMap<_, _> = values.into_iter().collect();
            serde_json::Value::Object(
                sorted
                    .into_iter()
                    .map(|(key, value)| (key, canonical_json(value)))
                    .collect(),
            )
        }
        scalar => scalar,
    }
}

/// Decode one graph row into the closed registry view. Malformed lookalikes are
/// not registry authority: only the exact `srv:<name>` identity, exact
/// `node_type=Server`, complete typed fields, and a live server-time lease pass.
fn registered_server_view(
    node_id: &str,
    properties_msgpack: &[u8],
    observed_at_ms: u64,
) -> Option<RegisteredServerView> {
    let value = medulla_types::msgpack::decode_property_value(properties_msgpack).ok()?;
    if value.get("node_type").and_then(serde_json::Value::as_str) != Some("Server") {
        return None;
    }
    let name = value.get("name")?.as_str()?;
    if !is_valid_server_name(name) || node_id != format!("srv:{name}") {
        return None;
    }
    let url = value.get("url")?.as_str()?;
    let resources = value.get("resources")?.clone();
    let ttl_secs = value.get("ttl_secs")?.as_u64()?;
    let registered_at_ms = value.get("registered_at_ms")?.as_u64()?;
    let last_heartbeat_ms = value.get("last_heartbeat_ms")?.as_u64()?;
    let lease_expires_at_ms = value.get("lease_expires_at_ms")?.as_u64()?;
    if url.is_empty()
        || url.len() > MAX_REGISTER_SERVER_URL_BYTES
        || !resources.is_object()
        || !(MIN_REGISTER_SERVER_TTL_SECS..=MAX_REGISTER_SERVER_TTL_SECS).contains(&ttl_secs)
        || lease_expires_at_ms <= observed_at_ms
    {
        return None;
    }
    let (transport, desired) = registration_state(&value)?;
    Some(RegisteredServerView {
        name: name.to_string(),
        url: url.to_string(),
        transport,
        desired,
        resources: canonical_json(resources),
        ttl_secs,
        registered_at_ms,
        last_heartbeat_ms,
        lease_expires_at_ms,
    })
}

/// Whether the row `node_id` is a server registration that cannot be read: its bytes do not
/// decode, or it says that it is a server and lacks a valid field. The list of servers leaves such
/// a row out, and an expired lease is no damage (MEDULLA-TYPED-PACKS-R041.4).
pub fn registration_is_damaged(node_id: &str, properties_msgpack: &[u8]) -> bool {
    if !node_id.starts_with("srv:") {
        return false;
    }
    let Ok(value) = medulla_types::msgpack::decode_property_value(properties_msgpack) else {
        return true;
    };
    value.get("node_type").and_then(serde_json::Value::as_str) == Some("Server")
        && registered_server_view(node_id, properties_msgpack, 0).is_none()
}

/// The typed registration claim of one `:Server` row.
///
/// An ABSENT field is the default a pre-typed registration implies (`unspecified`
/// transport, `enabled`); a PRESENT field that is not one of the closed values is
/// a malformed row and not registry authority.
fn registration_state(value: &serde_json::Value) -> Option<(ServerTransport, ServerDesiredState)> {
    let transport = match value.get("transport") {
        Some(raw) => serde_json::from_value(raw.clone()).ok()?,
        None => ServerTransport::default(),
    };
    let desired = match value.get("desired") {
        Some(raw) => serde_json::from_value(raw.clone()).ok()?,
        None => ServerDesiredState::default(),
    };
    Some((transport, desired))
}

/// The desired state of every live, caller-visible registered server, by name.
///
/// The fleet catalog projection reads a component's `enabled` through this --
/// the SAME typed decode and lease filter `ListRegisteredServers` answers from,
/// never a second reading of `:Server` rows.
pub fn live_desired_states<F>(
    core: &medulla_graph_core::graph::GraphCore,
    observed_at_ms: u64,
    visible: F,
) -> std::collections::BTreeMap<String, ServerDesiredState>
where
    F: FnMut(&str, &[u8]) -> bool,
{
    live_registered_servers(core, observed_at_ms, visible)
        .into_iter()
        .map(|view| (view.name, view.desired))
        .collect()
}

fn live_registered_servers<F>(
    core: &medulla_graph_core::graph::GraphCore,
    observed_at_ms: u64,
    mut visible: F,
) -> Vec<RegisteredServerView>
where
    F: FnMut(&str, &[u8]) -> bool,
{
    let mut live = core
        .get_nodes_by_label("Server", 0)
        .into_iter()
        .filter(|(node_id, properties)| visible(node_id, properties))
        .filter_map(|(node_id, properties)| {
            registered_server_view(&node_id, &properties, observed_at_ms)
        })
        .collect::<Vec<_>>();
    live.sort_unstable_by(|left, right| left.name.cmp(&right.name));
    live
}

/// Digest the complete live, RLS-visible typed snapshot, not merely the page.
/// Named MessagePack is deterministic because struct field order is fixed and
/// every nested JSON object was recursively canonicalized above.
fn registered_server_snapshot_digest(live: &[RegisteredServerView]) -> Result<Digest256, String> {
    let canonical = rmp_serde::to_vec_named(live)
        .map_err(|error| format!("registered-server snapshot encoding failed: {error}"))?;
    Digest256::framed(
        REGISTERED_SERVER_SNAPSHOT_DOMAIN,
        &[
            &REGISTERED_SERVER_LIST_SCHEMA_VERSION.to_be_bytes(),
            canonical.as_slice(),
        ],
    )
}

fn registered_server_page(
    live: &[RegisteredServerView],
    request: &RegisteredServerListRequest,
    observed_at_ms: u64,
    registry_revision: u64,
) -> Result<RegisteredServerListPage, String> {
    let limit = request
        .limit
        .map(usize::from)
        .unwrap_or(MAX_REGISTERED_SERVER_PAGE_ENTRIES);
    if !(1..=MAX_REGISTERED_SERVER_PAGE_ENTRIES).contains(&limit) {
        return Err(format!(
            "INVALID_ARGUMENT: ListRegisteredServers.limit must be between 1 and {MAX_REGISTERED_SERVER_PAGE_ENTRIES}"
        ));
    }
    let registry_digest = registered_server_snapshot_digest(live)?;
    let start = match request.cursor.as_ref() {
        Some(cursor) => {
            if !is_valid_server_name(&cursor.after_name) {
                return Err(
                    "INVALID_ARGUMENT: ListRegisteredServers cursor has an invalid after_name"
                        .to_string(),
                );
            }
            if cursor.registry_revision != registry_revision
                || cursor.registry_digest != registry_digest
            {
                return Err(REGISTRY_CURSOR_STALE.to_string());
            }
            live.partition_point(|entry| entry.name.as_str() <= cursor.after_name.as_str())
        }
        None => 0,
    };
    let end = start.saturating_add(limit).min(live.len());
    let entries = BoundedVec::new(live[start..end].to_vec())?;
    let next_cursor = (end < live.len()).then(|| RegisteredServerCursor {
        // A non-terminal page always contains at least one row because `limit`
        // is positive and `start < end` whenever `end < live.len()`.
        after_name: live[end - 1].name.clone(),
        registry_revision,
        registry_digest,
    });
    let total_live = u32::try_from(live.len())
        .map_err(|_| "REGISTRY_LIMIT: live server count exceeds u32".to_string())?;
    Ok(RegisteredServerListPage {
        schema_version: REGISTERED_SERVER_LIST_SCHEMA_VERSION,
        entries,
        next_cursor,
        observed_at_ms,
        total_live,
        registry_revision,
        registry_digest,
    })
}

/// Read the live server registry through the same ACL and row-level authority
/// as every graph read. The graph mutex serializes snapshot construction with
/// registration and expiry. This route intentionally reads the local committed
/// `__commons__` image and does not claim a cluster read barrier that does not
/// exist; the single-node/full deployment is the complete authority today.
pub async fn handle_list_registered_servers(
    state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    verified_context: &VerifiedRequestContext,
    request: RegisteredServerListRequest,
) -> Response {
    medulla_server_graph_request_boundary::dispatch::shared::ensure_graph_resident(
        state,
        REGISTRY_GRAPH,
    )
    .await;
    let _registry_guard =
        medulla_server_api_knob_config::routed_write_coalescer::lock_graph(REGISTRY_GRAPH).await;
    let (raw_core, read_authority) = {
        let current = timed_read(state).await;
        let Some(entry) = current.registry.get(REGISTRY_GRAPH) else {
            return Response::err(req_id, "registered-server authority is unavailable");
        };
        if let Err(error) = check_graph_access(
            &current.isolation,
            Some(verified_context.agent_id()),
            REGISTRY_GRAPH,
            entry.graph_type,
            entry.owner.as_deref(),
            entry.importing.as_deref(),
            AccessLevel::Read,
        ) {
            return Response::err(req_id, error);
        }
        let read_authority =
            match GraphReadAuthority::from_verified(verified_context, &current.isolation) {
                Ok(authority) => authority,
                Err(error) => return Response::err(req_id, error),
            };
        (entry.core.clone(), read_authority)
    };

    let registry_revision = raw_core.version();
    let observed_at_ms = medulla_kernel::kernel::dispatch_support::authoritative_now_ms();
    let live = live_registered_servers(&raw_core, observed_at_ms, |node_id, properties| {
        read_authority.can_see_node(properties, raw_core.is_schema_node(node_id))
    });
    medulla_server_graph_request_boundary::dispatch::shared::typed_response::<
        medulla_protocol_types_result_contract::result_contract::cluster::ListRegisteredServers,
    >(
        req_id,
        registered_server_page(&live, &request, observed_at_ms, registry_revision),
    )
}

/// Read one live registration while the caller holds the registry graph lock.
/// The lock must remain held through its dependent authority-row commit; the
/// caller makes the registry resident (`ensure_graph_resident`) before taking
/// it, since opening a cold graph takes that same lock.
pub async fn verified_served_registration(
    state: &Arc<RwLock<ServerState>>,
    verified: &VerifiedRequestContext,
    server_name: &str,
) -> Result<(u64, Digest256, RegisteredServerView), String> {
    let (core, authority) = {
        let current = timed_read(state).await;
        medulla_server_graph_request_boundary::dispatch::shared::authorized_graph_read(
            &current,
            REGISTRY_GRAPH,
            verified,
            "registered-server authority is unavailable",
        )?
    };
    let observed_at_ms = medulla_kernel::kernel::dispatch_support::authoritative_now_ms();
    if !is_valid_server_name(server_name) {
        return Err("invalid registered server name".into());
    }
    let live = live_registered_servers(&core, observed_at_ms, |node_id, properties| {
        authority.can_see_node(properties, core.is_schema_node(node_id))
    });
    let digest = registered_server_snapshot_digest(&live)?;
    let view = live
        .into_iter()
        .find(|entry| entry.name == server_name)
        .ok_or_else(|| "live registered server is unavailable".to_string())?;
    Ok((core.version(), digest, view))
}

/// One `RegisterServer` call's typed inputs, as the router unpacked them.
pub struct ServerRegistration {
    pub name: String,
    pub url: String,
    pub resources_json: String,
    pub ttl_secs: u64,
    pub transport: ServerTransport,
    pub desired: ServerDesiredState,
}

/// Validate a registration and parse its resource map. Every refusal names the
/// field it refuses.
fn validated_resources(registration: &ServerRegistration) -> Result<serde_json::Value, String> {
    if !is_valid_server_name(&registration.name) {
        return Err(
            "RegisterServer.name must be a bounded logical name (^[A-Za-z0-9_.-]{1,128}$)".into(),
        );
    }
    if registration.url.is_empty() || registration.url.len() > MAX_REGISTER_SERVER_URL_BYTES {
        return Err("RegisterServer.url exceeds resource limits".into());
    }
    if registration.resources_json.len() > MAX_REGISTER_SERVER_RESOURCES_BYTES {
        return Err("RegisterServer.resources_json exceeds resource limits".into());
    }
    if !(MIN_REGISTER_SERVER_TTL_SECS..=MAX_REGISTER_SERVER_TTL_SECS)
        .contains(&registration.ttl_secs)
    {
        return Err(format!(
            "RegisterServer.ttl_secs must be between {MIN_REGISTER_SERVER_TTL_SECS} and \
             {MAX_REGISTER_SERVER_TTL_SECS}"
        ));
    }
    if registration.resources_json.trim().is_empty() {
        return Ok(serde_json::Value::Object(serde_json::Map::new()));
    }
    match serde_json::from_str::<serde_json::Value>(&registration.resources_json) {
        Ok(value @ serde_json::Value::Object(_)) => Ok(value),
        _ => Err("RegisterServer.resources_json must be a JSON object".into()),
    }
}

/// The fields whose change leads the callers of a server elsewhere, or switches it on or off.
const CLAIMED_FIELDS: [&str; 4] = ["url", "transport", "desired", "resources"];

/// The right to change the registration of a server somebody else registered. It is the right the
/// overrides of the fleet catalog ask for.
const CHANGE_REGISTRATION: &str = "admin:fleet-catalog";

/// A stored registration that can be read, and what its caller may do to it.
struct StoredRegistration {
    row: serde_json::Value,
    view: RegisteredServerView,
    /// Whether the caller owns the row, administers the engine or holds [`CHANGE_REGISTRATION`].
    may_change: bool,
    /// Whether the caller reads the row.
    seen: bool,
}

/// The stored registration `node_id`, or `None` when there is none that can be read: then the
/// write is one of an ordinary row, and the row rules decide.
async fn stored_registration(
    state: &Arc<RwLock<ServerState>>,
    verified: &VerifiedRequestContext,
    node_id: &str,
) -> Option<StoredRegistration> {
    let current = timed_read(state).await;
    let core = &current.registry.get(REGISTRY_GRAPH)?.core;
    let blob = core.get_node_properties(node_id)?;
    if registration_is_damaged(node_id, &blob) {
        tracing::warn!(
            server = %node_id,
            "a new registration replaces the stored one, which could not be read"
        );
    }
    // An expired lease is no reason to forget whose the registration is.
    let view = registered_server_view(node_id, &blob, 0)?;
    let agent = verified.agent_id();
    let isolation = &current.isolation;
    // Without `security` no row has an owner, and the local owner is nobody's guest.
    let may_change = !cfg!(feature = "security")
        || current.local_anonymous
        || verified.allows_action(CHANGE_REGISTRATION)
        || isolation.is_system(agent)
        || isolation.has_admin_capability(agent)
        || medulla_server_api_knob_config::mutation_batch::node_stamp::row_owned_by(&blob, agent);
    let seen = GraphReadAuthority::from_verified(verified, isolation)
        .is_ok_and(|authority| authority.can_see_node(&blob, core.is_schema_node(node_id)));
    Some(StoredRegistration {
        row: medulla_types::msgpack::decode_property_value(&blob).ok()?,
        view,
        may_change,
        seen,
    })
}

/// The write that renews or changes `stored` (MEDULLA-TYPED-PACKS-R072.102). Whoever may register
/// servers renews a registration as it stands. Its address, transport, resources and state change
/// only for a caller who `may_change` them. The row keeps its owner.
fn registration_update(
    node_id: &str,
    stored: &StoredRegistration,
    registration: &ServerRegistration,
    resources: serde_json::Value,
    now_ms: u64,
) -> Result<Method, String> {
    let view = &stored.view;
    let unchanged = view.url == registration.url
        && view.transport == registration.transport
        && view.desired == registration.desired
        && view.resources == canonical_json(resources.clone());
    if !unchanged && !stored.may_change {
        // A row the caller cannot read answers like a missing one.
        return Err(if stored.seen {
            format!(
                "ACCESS_DENIED: the server '{}' is registered by somebody else. Its address, \
                 transport, resources and state are changed by the agent that registered it, by \
                 an administrator, or with the right '{CHANGE_REGISTRATION}'",
                registration.name
            )
        } else {
            format!("INVALID_ARGUMENT: node '{node_id}' does not exist")
        });
    }
    let mut lease = (
        registration.ttl_secs,
        now_ms.saturating_add(registration.ttl_secs.saturating_mul(1_000)),
    );
    // A shorter lease would remove the server, so a renewal by somebody else does not shorten it.
    if !stored.may_change && lease.1 < view.lease_expires_at_ms {
        lease = (view.ttl_secs, view.lease_expires_at_ms);
    }
    let judged = CLAIMED_FIELDS
        .iter()
        .chain((!stored.may_change).then_some(&"lease_expires_at_ms"));
    let conditions: serde_json::Map<_, _> = judged
        .map(|field| {
            let value = stored.row.get(*field).cloned().unwrap_or_default();
            ((*field).to_string(), value)
        })
        .collect();
    let updates = serde_json::json!({
        "url": registration.url,
        "transport": registration.transport,
        "desired": registration.desired,
        "resources": resources,
        "timestamp": format_iso8601_seconds(now_ms / 1_000),
        "ttl_secs": lease.0,
        "last_heartbeat_ms": now_ms,
        "lease_expires_at_ms": lease.1,
    });
    let encoded =
        |error: rmp_serde::encode::Error| format!("RegisterServer payload encode failed: {error}");
    Ok(Method::CompareAndSetNodeFields {
        node_id: node_id.to_string(),
        conditions_msgpack: rmp_serde::to_vec_named(&conditions).map_err(encoded)?,
        updates_msgpack: rmp_serde::to_vec_named(&updates).map_err(encoded)?,
    })
}

/// The write of a server nobody registered, or whose stored registration cannot be read.
fn first_registration(
    node_id: String,
    registration: &ServerRegistration,
    resources: serde_json::Value,
    now_ms: u64,
) -> Result<Method, String> {
    let lease_expires_at_ms = now_ms.saturating_add(registration.ttl_secs.saturating_mul(1_000));
    let properties = serde_json::json!({
        "node_type": "Server",
        "name": registration.name,
        "url": registration.url,
        "transport": registration.transport,
        "desired": registration.desired,
        "resources": resources,
        "timestamp": format_iso8601_seconds(now_ms / 1_000),
        "ttl_secs": registration.ttl_secs,
        "registered_at_ms": now_ms,
        "last_heartbeat_ms": now_ms,
        "lease_expires_at_ms": lease_expires_at_ms,
    });
    Ok(Method::AddNode {
        node_id,
        properties_msgpack: rmp_serde::to_vec_named(&properties)
            .map_err(|error| format!("RegisterServer payload encode failed: {error}"))?,
    })
}

/// `Method::RegisterServer`'s handler (CONCEPT:MEDULLA-KG.sharding.server-registry, W2.5):
/// validate, compute the server-authoritative lease fields, and delegate to the ordinary graph
/// gateway against `__commons__`: a first registration as a `Method::AddNode`, a repeat call with
/// the same `name` (a heartbeat, or a change) as a `Method::CompareAndSetNodeFields` that leaves
/// `registered_at_ms` and the owner of the row alone. See the `Method::RegisterServer` doc comment
/// in `protocol.rs` and `server::mutation::NON_GATEWAY_COORDINATED`'s `RegisterServer` entry. Never
/// trusts a caller-supplied timestamp: every lease field is derived from
/// [`crate::kernel::dispatch_support::authoritative_now_ms`].
pub async fn handle_register_server(
    state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    caller: Option<&str>,
    verified_context: &VerifiedRequestContext,
    registration: ServerRegistration,
) -> Response {
    let resources = match validated_resources(&registration) {
        Ok(resources) => resources,
        Err(error) => return Response::err(req_id, format!("INVALID_ARGUMENT: {error}")),
    };
    let node_id = format!("{REGISTRATION_ID_PREFIX}{}", registration.name);
    let now_ms = medulla_kernel::kernel::dispatch_support::authoritative_now_ms();
    let stored = stored_registration(state, verified_context, &node_id).await;
    let method = match &stored {
        Some(stored) => registration_update(&node_id, stored, &registration, resources, now_ms),
        None => first_registration(node_id, &registration, resources, now_ms),
    };
    let method = match method {
        Ok(method) => method,
        Err(error) => return Response::err(req_id, error),
    };
    // The caller was judged above, so the write is the registry's own. A row somebody else holds
    // under this name is still refused, and so is a registration made since it was read.
    let commit = dispatch_graph_op(
        state,
        REGISTRY_GRAPH,
        req_id,
        caller,
        verified_context,
        method,
    );
    let response = with_marked_row_work(MarkedRowWork::RegistryRecord, commit).await;
    register_server_response(&registration.name, response)
}

/// `RegisterServer` answers with the acknowledgement of the server-row write it performs, declared
/// under its own marker. A refusal keeps its reason.
fn register_server_response(name: &str, response: Response) -> Response {
    let id = response.id;
    if let Some(refusal) = response.refusal_text() {
        return Response::err(id, refusal);
    }
    let acknowledgement = match response.result {
        Some(ResultPayload::String(acknowledgement)) => acknowledgement,
        Some(ResultPayload::Bool(true)) => "ok".to_string(),
        Some(ResultPayload::Bool(false)) => {
            return Response::err(
                id,
                format!(
                    "FLEET_REVISION_CONFLICT: the registration of '{name}' changed concurrently; \
                     re-read and retry"
                ),
            )
        }
        _ => {
            return Response::err(
                id,
                "RegisterServer: the server-row write answered no acknowledgement",
            )
        }
    };
    Response::ok(
        id,
        ResultPayload::scalar::<
            medulla_protocol_types_result_contract::result_contract::cluster::RegisterServer,
        >(acknowledgement),
    )
}

#[cfg(test)]
mod list_registered_servers_tests {
    use super::*;

    fn row(name: &str, lease_expires_at_ms: u64) -> Vec<u8> {
        rmp_serde::to_vec_named(&serde_json::json!({
            "node_type": "Server",
            "name": name,
            "url": format!("http://{name}"),
            "transport": "streamable_http",
            "desired": "disabled",
            "resources": {"z": 1, "a": {"y": 2, "b": 3}},
            "ttl_secs": 60,
            "registered_at_ms": 1,
            "last_heartbeat_ms": 2,
            "lease_expires_at_ms": lease_expires_at_ms,
        }))
        .unwrap()
    }

    #[cfg(feature = "security")]
    fn private_row(name: &str, owner: &str) -> Vec<u8> {
        rmp_serde::to_vec_named(&serde_json::json!({
            "node_type": "Server",
            "name": name,
            "url": format!("http://{name}"),
            "resources": {},
            "ttl_secs": 60,
            "registered_at_ms": 1,
            "last_heartbeat_ms": 2,
            "lease_expires_at_ms": 100_000,
            "_owner": owner,
            "_visibility": "private",
        }))
        .unwrap()
    }

    fn live(names: &[&str]) -> Vec<RegisteredServerView> {
        let core = medulla_graph_core::graph::GraphCore::new();
        for name in names {
            core.add_node(format!("srv:{name}"), row(name, 100_000));
        }
        live_registered_servers(&core, 50_000, |_, _| true)
    }

    #[test]
    fn typed_live_snapshot_is_name_sorted_and_filters_invalid_or_expired_rows() {
        let core = medulla_graph_core::graph::GraphCore::new();
        core.add_node("srv:zeta".to_string(), row("zeta", 100_000));
        core.add_node("srv:alpha".to_string(), row("alpha", 100_000));
        core.add_node("srv:expired".to_string(), row("expired", 50_000));
        core.add_node("wrong-id".to_string(), row("lookalike", 100_000));
        core.add_node(
            "srv:not-server".to_string(),
            rmp_serde::to_vec_named(&serde_json::json!({
                "node_type": "Other",
                "name": "not-server",
            }))
            .unwrap(),
        );

        let snapshot = live_registered_servers(&core, 50_000, |_, _| true);
        assert_eq!(
            snapshot
                .iter()
                .map(|entry| entry.name.as_str())
                .collect::<Vec<_>>(),
            ["alpha", "zeta"]
        );
        assert_eq!(
            snapshot[0].resources,
            serde_json::json!({"a": {"b": 3, "y": 2}, "z": 1})
        );
        assert_eq!(snapshot[0].transport, ServerTransport::StreamableHttp);
        assert_eq!(snapshot[0].desired, ServerDesiredState::Disabled);
    }

    #[test]
    fn registration_state_defaults_when_absent_and_refuses_when_malformed() {
        assert_eq!(
            registration_state(&serde_json::json!({})),
            Some((ServerTransport::Unspecified, ServerDesiredState::Enabled))
        );
        assert_eq!(
            registration_state(&serde_json::json!({"transport": "stdio", "desired": "disabled"})),
            Some((ServerTransport::Stdio, ServerDesiredState::Disabled))
        );
        assert_eq!(
            registration_state(&serde_json::json!({"transport": "carrier-pigeon"})),
            None
        );
        let core = medulla_graph_core::graph::GraphCore::new();
        core.add_node("srv:alpha".to_string(), row("alpha", 100_000));
        let desired = live_desired_states(&core, 50_000, |_, _| true);
        assert_eq!(desired.get("alpha"), Some(&ServerDesiredState::Disabled));
    }

    // spec: MEDULLA-TYPED-PACKS-R072.102
    #[test]
    fn a_renewal_by_somebody_else_changes_and_shortens_nothing() {
        let stored = |may_change, seen| {
            let blob = row("alpha", 100_000);
            StoredRegistration {
                row: medulla_types::msgpack::decode_property_value(&blob).unwrap(),
                view: registered_server_view("srv:alpha", &blob, 0).unwrap(),
                may_change,
                seen,
            }
        };
        let write = |stored: &StoredRegistration, url: &str, desired, resources: &str, ttl_secs| {
            let registration = ServerRegistration {
                name: "alpha".into(),
                url: url.into(),
                resources_json: resources.into(),
                ttl_secs,
                transport: ServerTransport::StreamableHttp,
                desired,
            };
            let resources = validated_resources(&registration).unwrap();
            let method = registration_update("srv:alpha", stored, &registration, resources, 1_000);
            method.map(|method| {
                let Method::CompareAndSetNodeFields {
                    conditions_msgpack,
                    updates_msgpack,
                    ..
                } = method
                else {
                    panic!("a repeated registration is a compare-and-set");
                };
                [conditions_msgpack, updates_msgpack]
                    .map(|blob| medulla_types::msgpack::decode_property_value(&blob).unwrap())
            })
        };
        let same = r#"{"a": {"b": 3, "y": 2}, "z": 1}"#;
        let off = ServerDesiredState::Disabled;
        let guest = stored(false, true);
        // A shorter lease leaves the stored one, a longer one extends it.
        let [conditions, updates] = write(&guest, "http://alpha", off, same, 60).unwrap();
        assert_eq!(updates["lease_expires_at_ms"], 100_000);
        assert_eq!(conditions["lease_expires_at_ms"], 100_000);
        let [_, updates] = write(&guest, "http://alpha", off, same, 600).unwrap();
        assert_eq!(updates["lease_expires_at_ms"], 601_000);
        assert_eq!(updates["ttl_secs"], 600);
        let on = ServerDesiredState::Enabled;
        for (url, desired, resources) in [
            ("http://elsewhere", off, same),
            ("http://alpha", on, same),
            ("http://alpha", off, "{}"),
        ] {
            let refused = write(&guest, url, desired, resources, 600).unwrap_err();
            assert!(refused.starts_with("ACCESS_DENIED"), "{refused}");
            assert!(refused.contains(CHANGE_REGISTRATION), "{refused}");
            let hidden = write(&stored(false, false), url, desired, resources, 600);
            assert_eq!(
                hidden.unwrap_err(),
                "INVALID_ARGUMENT: node 'srv:alpha' does not exist"
            );
            let [conditions, updates] =
                write(&stored(true, false), url, desired, resources, 60).unwrap();
            assert_eq!(updates["url"], url);
            assert_eq!(updates["lease_expires_at_ms"], 61_000);
            // The change holds only while the row is the one that was judged.
            assert_eq!(conditions["url"], "http://alpha");
            assert!(conditions.get("lease_expires_at_ms").is_none());
        }
    }

    #[test]
    fn registration_validation_names_the_refused_field() {
        let registration = |name: &str, resources_json: &str, ttl_secs| ServerRegistration {
            name: name.to_string(),
            url: "mcp-ref://alpha".to_string(),
            resources_json: resources_json.to_string(),
            ttl_secs,
            transport: ServerTransport::Stdio,
            desired: ServerDesiredState::Enabled,
        };
        assert_eq!(
            validated_resources(&registration("alpha", "", 60)).unwrap(),
            serde_json::json!({})
        );
        for (candidate, field) in [
            (registration("bad name", "", 60), "RegisterServer.name"),
            (
                registration("alpha", "[1]", 60),
                "RegisterServer.resources_json",
            ),
            (registration("alpha", "", 0), "RegisterServer.ttl_secs"),
        ] {
            assert!(validated_resources(&candidate)
                .unwrap_err()
                .starts_with(field));
        }
    }

    #[test]
    fn cursor_is_exclusive_and_fenced_by_revision_and_full_snapshot_digest() {
        let snapshot = live(&["charlie", "alpha", "bravo"]);
        let first = registered_server_page(
            &snapshot,
            &RegisteredServerListRequest {
                limit: Some(1),
                cursor: None,
            },
            50_000,
            7,
        )
        .unwrap();
        assert_eq!(first.entries.as_slice()[0].name, "alpha");
        let cursor = first.next_cursor.expect("the first page continues");

        let second = registered_server_page(
            &snapshot,
            &RegisteredServerListRequest {
                limit: Some(1),
                cursor: Some(cursor.clone()),
            },
            50_001,
            7,
        )
        .unwrap();
        assert_eq!(second.entries.as_slice()[0].name, "bravo");

        let wrong_revision = registered_server_page(
            &snapshot,
            &RegisteredServerListRequest {
                limit: Some(1),
                cursor: Some(cursor.clone()),
            },
            50_001,
            8,
        )
        .unwrap_err();
        assert_eq!(wrong_revision, REGISTRY_CURSOR_STALE);

        let changed = live(&["charlie", "alpha", "bravo", "delta"]);
        let wrong_digest = registered_server_page(
            &changed,
            &RegisteredServerListRequest {
                limit: Some(1),
                cursor: Some(cursor),
            },
            50_001,
            7,
        )
        .unwrap_err();
        assert_eq!(wrong_digest, REGISTRY_CURSOR_STALE);
    }

    #[test]
    fn digest_is_independent_of_json_object_insertion_order() {
        let mut left = live(&["alpha"]);
        let mut right = left.clone();
        left[0].resources = canonical_json(serde_json::json!({"z": 1, "a": 2}));
        right[0].resources = canonical_json(serde_json::json!({"a": 2, "z": 1}));
        assert_eq!(
            registered_server_snapshot_digest(&left).unwrap(),
            registered_server_snapshot_digest(&right).unwrap()
        );
    }

    #[cfg(feature = "security")]
    #[test]
    fn hidden_server_row_is_absent_from_count_and_snapshot_digest() {
        let core = medulla_graph_core::graph::GraphCore::new();
        core.add_node(
            "srv:alice-server".to_string(),
            private_row("alice-server", "alice"),
        );
        core.add_node(
            "srv:bob-server".to_string(),
            private_row("bob-server", "bob"),
        );
        let isolation = medulla_server_auth::access::two_agent_isolation();
        let context = VerifiedRequestContext::verified_for_test("alice");
        let authority = GraphReadAuthority::from_verified(&context, &isolation).unwrap();
        let visible = live_registered_servers(&core, 50_000, |node_id, properties| {
            authority.can_see_node(properties, core.is_schema_node(node_id))
        });
        let unfiltered = live_registered_servers(&core, 50_000, |_, _| true);
        assert_eq!(
            visible
                .iter()
                .map(|entry| entry.name.as_str())
                .collect::<Vec<_>>(),
            ["alice-server"]
        );
        let page = registered_server_page(
            &visible,
            &RegisteredServerListRequest {
                limit: None,
                cursor: None,
            },
            50_000,
            core.version(),
        )
        .unwrap();
        assert_eq!(page.total_live, 1);
        assert_ne!(
            page.registry_digest,
            registered_server_snapshot_digest(&unfiltered).unwrap(),
            "a hidden row must not influence the caller-visible registry digest"
        );
    }

    #[test]
    fn page_limit_is_positive_and_bounded() {
        let snapshot = live(&["alpha"]);
        for limit in [Some(0), Some(257)] {
            let error = registered_server_page(
                &snapshot,
                &RegisteredServerListRequest {
                    limit,
                    cursor: None,
                },
                50_000,
                1,
            )
            .unwrap_err();
            assert!(error.starts_with("INVALID_ARGUMENT:"));
        }
    }
}
