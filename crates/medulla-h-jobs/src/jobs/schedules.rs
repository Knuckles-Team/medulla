//! Owned schedule records served as `AnalyticsJob` ops (MEDULLA-PLACEMENT-R751.754).
//!
//! A schedule is a `Schedule` node in the tenant graph, written through the
//! ordinary `BatchUpdate` request boundary (so graph write access applies) and
//! read straight from the graph core. The jobs store stays the executor's
//! queue only. The owner check runs before any write or any validation of the
//! new body: a foreign principal is refused with `SCHEDULE_NOT_OWNER`.

use medulla_protocol_types::protocol::Method;
use medulla_protocol_types_result_contract::support_04::{Response, ResultPayload};
use medulla_server_api::state::ServerState;

use medulla_jobs::schedule::{
    ScheduleError, ScheduleRecord, ScheduleSpec, INVALID_SCHEDULE, SCHEDULE_EXISTS,
    SCHEDULE_NOT_FOUND,
};
use medulla_jobs::schedule_run::ScheduleBudget;
use medulla_protocol_types::protocol::Request;
use medulla_protocol_types_result_contract::result_contract::coordination::{
    JobScheduleCalendar, JobScheduleCreate, JobScheduleDelete, JobScheduleGet, JobScheduleList,
    JobSchedulePause, JobScheduleResume, JobScheduleTicks, JobScheduleUpdate, ScheduleCalendar,
    ScheduleCalendarEntry, ScheduleCalendarLog, ScheduleRemoved, ScheduleTickList,
    ScheduleTickView, ScheduleView, ScheduleViewList,
};
use medulla_protocol_types_result_contract::result_contract::MethodResult;
use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;
use medulla_server_api_knob_config::carrier::{CarrierAuthority, GraphReadAuthority};
use medulla_types_contract::schedule_machine::{ScheduleEvent, ScheduleState};
use serde_json::{json, Map, Value};

use super::submit::resolve_submit_graph_core;
use super::unix_ms;
use medulla_h_jobs_executor_quality::jobs::prelude_std::*;

const NODE_TYPE: &str = "Schedule";
const BODY: &str = "schedule_body";

/// The caller, graph and request a schedule op runs under.
pub(super) struct ScheduleCall<'a> {
    pub state: &'a Arc<RwLock<ServerState>>,
    pub req_id: u64,
    pub authority: &'a CarrierAuthority,
    pub verified_context: &'a VerifiedRequestContext,
}

fn refuse(error: ScheduleError) -> String {
    error.to_string()
}

fn typed<M: MethodResult>(req_id: u64, result: Result<M::Body, String>) -> Response {
    match result.and_then(ResultPayload::of::<M>) {
        Ok(payload) => Response::ok(req_id, payload),
        Err(error) => Response::err(req_id, error),
    }
}

impl ScheduleCall<'_> {
    /// Whether the engine has sign-in. One without it runs every schedule as the one local caller.
    fn signed_in(&self) -> bool {
        self.verified_context.is_authenticated()
    }
}

/// What a person asks a schedule to do.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Switch {
    Pause,
    Resume,
}

impl Switch {
    fn event(self) -> ScheduleEvent {
        match self {
            Self::Pause => ScheduleEvent::Pause,
            Self::Resume => ScheduleEvent::Resume,
        }
    }

    /// The state the switch leaves a schedule with an owner in.
    fn target(self) -> ScheduleState {
        match self {
            Self::Pause => ScheduleState::Paused,
            Self::Resume => ScheduleState::Enabled,
        }
    }
}

/// Whether `record` names an agent that is its owner. A record of a release without the
/// `originator` field does not (MEDULLA-IDENTITY-R761.1.3).
pub(super) fn names_its_owner(record: &ScheduleRecord) -> bool {
    medulla_kernel::authority_guard::names_agent(&record.owner, &record.originator)
}

/// The stored `body` of a schedule. A record of a release without the state `awaiting_owner`, and
/// one written while the engine had no sign-in, moves to it here when it does not name its owner;
/// its next write stores that. Without sign-in the one local caller owns every schedule.
pub(super) fn read_body(body: &str, signed_in: bool) -> Result<ScheduleRecord, String> {
    let mut record: ScheduleRecord =
        serde_json::from_str(body).map_err(|e| format!("INTERNAL: schedule body invalid: {e}"))?;
    let waits = record.state == ScheduleState::AwaitingOwner;
    let event = match signed_in {
        true if !waits && !names_its_owner(&record) => ScheduleEvent::OwnerLost,
        false if waits => ScheduleEvent::OwnerRecorded,
        _ => return Ok(record),
    };
    record.transition(event).map_err(|e| e.to_string())?;
    Ok(record)
}

/// Name the caller as the owner of the runs of `record`: the schedule goes back to the state it
/// had before it waited, or waits when the caller acts for somebody else.
fn record_owner(call: &ScheduleCall<'_>, record: &mut ScheduleRecord) -> Result<(), String> {
    record.originator = schedule_originator(call.authority);
    let waits = record.state == ScheduleState::AwaitingOwner;
    let event = match call.signed_in() && !names_its_owner(record) {
        true if !waits => ScheduleEvent::OwnerLost,
        false if waits => ScheduleEvent::OwnerRecorded,
        _ => return Ok(()),
    };
    record.transition(event).map_err(|e| e.to_string())
}

/// The served form of `record`.
fn view(record: ScheduleRecord) -> Result<ScheduleView, String> {
    Ok(ScheduleView {
        spec: serde_json::to_value(&record.spec).map_err(|e| e.to_string())?,
        name: record.name,
        owner: record.owner,
        tenant: record.tenant,
        task_kind: record.task_kind,
        state: record.state,
        resumed_ms: record.resumed_ms,
        max_run_s: record.budget.max_run_s,
        max_tokens: record.budget.max_tokens,
        period_s: record.budget.period_s,
        exclusion_group: record.exclusion_group,
        min_spacing_s: record.min_spacing_s,
    })
}

/// The budget and exclusion group fields a create or update op carries.
#[derive(Default)]
pub(super) struct PolicyInput {
    pub max_run_s: Option<u64>,
    pub max_tokens: Option<u64>,
    pub period_s: Option<u64>,
    pub exclusion_group: Option<String>,
    pub min_spacing_s: Option<u64>,
}

impl PolicyInput {
    /// The budget: a given limit, else the record's current one, else the knob default.
    fn budget(&self, current: Option<ScheduleBudget>) -> ScheduleBudget {
        let knobs = medulla_server_api_knob_config::knob_config::knobs();
        ScheduleBudget {
            max_run_s: self.max_run_s.unwrap_or_else(|| {
                current.map_or(knobs.jobs_schedule_budget_run_s, |b| b.max_run_s)
            }),
            max_tokens: self.max_tokens.unwrap_or_else(|| {
                current.map_or(knobs.jobs_schedule_budget_tokens, |b| b.max_tokens)
            }),
            period_s: self.period_s.unwrap_or_else(|| {
                current.map_or(knobs.jobs_schedule_budget_period_s, |b| b.period_s)
            }),
        }
    }
}

fn parse_spec(spec: Value) -> Result<ScheduleSpec, String> {
    serde_json::from_value(spec)
        .map_err(|e| refuse(ScheduleError::new(INVALID_SCHEDULE, e.to_string())))
}

fn load(
    core: &medulla_graph_core::graph::GraphCore,
    tenant: &str,
    name: &str,
    signed_in: bool,
) -> Result<ScheduleRecord, String> {
    load_with_body(core, tenant, name, signed_in).map(|(record, _)| record)
}

/// One stored schedule, and its body as the row holds it.
fn load_with_body(
    core: &medulla_graph_core::graph::GraphCore,
    tenant: &str,
    name: &str,
    signed_in: bool,
) -> Result<(ScheduleRecord, String), String> {
    let not_found = || format!("{SCHEDULE_NOT_FOUND}: {name}");
    let raw = core
        .get_node_properties(&ScheduleRecord::node_id(tenant, name))
        .ok_or_else(not_found)?;
    let body = stored_body(&raw)?;
    Ok((read_body(&body, signed_in)?, body))
}

/// The body of a stored schedule row, as the row holds it.
fn stored_body(raw: &[u8]) -> Result<String, String> {
    let node = medulla_types::msgpack::decode_property_value(raw)
        .map_err(|e| format!("INTERNAL: schedule node unreadable: {e:?}"))?;
    node.get(BODY)
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| "INTERNAL: schedule node has no body".to_string())
}

fn upsert_op(call: &ScheduleCall<'_>, record: &ScheduleRecord) -> Result<Value, String> {
    schedule_node_operation(
        record,
        call.verified_context.tenant(),
        call.authority.agent_id(),
    )
}

/// The `upsert_node` operation that stores `record` as a `Schedule` node of `tenant`: the one
/// shape the schedule ops and the boot registration (MEDULLA-REPO-INGEST-R006.6) both write.
/// The row belongs to `agent`, the verified agent that writes it, like every row a person
/// creates (MEDULLA-IDENTITY-R760.6); only its owner changes a stored schedule.
pub fn schedule_node_operation(
    record: &ScheduleRecord,
    tenant: &str,
    agent: &str,
) -> Result<Value, String> {
    let body = serde_json::to_string(record).map_err(|e| e.to_string())?;
    let mut properties = Map::new();
    properties.insert("type".into(), NODE_TYPE.into());
    properties.insert("name".into(), record.name.clone().into());
    properties.insert(BODY.into(), body.into());
    properties.insert("tenant_id".into(), tenant.into());
    properties.insert("_owner".into(), agent.into());
    Ok(json!({
        "op": "upsert_node",
        "id": ScheduleRecord::node_id(&record.tenant, &record.name),
        "properties": properties,
    }))
}

async fn commit(call: &ScheduleCall<'_>, graph: &str, op: Value) -> Result<(), String> {
    let operations_msgpack = rmp_serde::to_vec_named(&vec![op])
        .map_err(|_| "schedule batch encoding failed".to_string())?;
    let response = send(call, graph, Method::BatchUpdate { operations_msgpack }).await;
    response.refusal_text().map_or(Ok(()), Err)
}

/// Run one write of the caller through the served dispatch, under the caller's own context.
async fn send(call: &ScheduleCall<'_>, graph: &str, method: Method) -> Response {
    medulla_server_api::api::reentry::dispatch_verified_request(
        call.state,
        Request {
            id: call.req_id,
            graph: graph.to_string(),
            auth_token: String::new(),
            agent_id: Some(call.authority.agent_id().to_string()),
            method,
            trace_id: None,
        },
        call.verified_context.clone(),
    )
    .await
}

/// Store the confirmed `record` in place of the body `read` it was confirmed from. A schedule that
/// changed since is refused: its caller confirmed another one.
async fn commit_confirmed(
    call: &ScheduleCall<'_>,
    graph: &str,
    record: &ScheduleRecord,
    read: &str,
) -> Result<(), String> {
    let encoded = |fields: Value| {
        rmp_serde::to_vec_named(&fields).map_err(|_| "schedule encoding failed".to_string())
    };
    let body = serde_json::to_string(record).map_err(|e| e.to_string())?;
    let method = Method::CompareAndSetNodeFields {
        node_id: ScheduleRecord::node_id(&record.tenant, &record.name),
        conditions_msgpack: encoded(json!({ BODY: read }))?,
        updates_msgpack: encoded(json!({ BODY: body, "_owner": call.authority.agent_id() }))?,
    };
    let response = send(call, graph, method).await;
    if let Some(refusal) = response.refusal_text() {
        return Err(refusal);
    }
    match response.result {
        Some(ResultPayload::Bool(false)) | Some(ResultPayload::Json(Value::Bool(false))) => {
            let core = core_of(call, graph).await?;
            let tenant = call.verified_context.tenant();
            let present = load(&core, tenant, &record.name, call.signed_in())?;
            Err(changed(&view(present)?))
        }
        _ => Ok(()),
    }
}

/// The refusal of a resume whose caller has not read the schedule as it is now.
fn changed(present: &ScheduleView) -> String {
    let present = serde_json::to_string(present).unwrap_or_default();
    format!(
        "CONFLICT: the schedule is not the one named in `seen`; read it and resume it again. It \
         is now {present}"
    )
}

/// Whether `seen` is the schedule as `present` shows it. A field without a value may be left out.
fn is_present(seen: &Value, present: &ScheduleView) -> Result<bool, String> {
    let present = serde_json::to_value(present).map_err(|e| e.to_string())?;
    Ok(without_nulls(seen) == without_nulls(&present))
}

fn without_nulls(value: &Value) -> Value {
    match value {
        Value::Object(fields) => fields
            .iter()
            .filter(|(_, field)| !field.is_null())
            .map(|(name, field)| (name.clone(), without_nulls(field)))
            .collect(),
        Value::Array(items) => items.iter().map(without_nulls).collect(),
        other => other.clone(),
    }
}

async fn core_of(
    call: &ScheduleCall<'_>,
    graph: &str,
) -> Result<Arc<medulla_graph_core::graph::GraphCore>, String> {
    resolve_submit_graph_core(call.state, call.req_id, call.authority, graph)
        .await
        .map_err(|response| response.refusal_text().unwrap_or_default())
}

/// The resolvable originator a schedule's fired jobs record (MEDULLA-IDENTITY-R761.1.3): the
/// writer's verified agent id, when the owner scope is that agent's own persistence id. The
/// tick submits the originator, and the served Submit derives the fired job's owner scope
/// from it, so the two must agree. A writer acting under a delegation whose agent is not the
/// owning principal records none, and its fired jobs fail rather than run as someone else.
fn schedule_originator(authority: &CarrierAuthority) -> String {
    let agent = authority.agent_id();
    if medulla_server_api_knob_config::mutation_batch::identity_metadata::principal_persistence_id(
        agent,
    ) == authority.actor_scope()
    {
        agent.to_string()
    } else {
        String::new()
    }
}

/// The schedules of the caller's tenant in `graph` as the caller sees them
/// (MEDULLA-IDENTITY-R944): every one whose row it may read, sorted by name. A schedule is open to
/// the readers of its graph unless its owner closed the row; a closed one answers like none.
struct SeenSchedules {
    core: Arc<medulla_graph_core::graph::GraphCore>,
    reader: GraphReadAuthority,
    signed_in: bool,
}

impl SeenSchedules {
    async fn open(call: &ScheduleCall<'_>, graph: &str) -> Result<Self, String> {
        let core = core_of(call, graph).await?;
        let reader = GraphReadAuthority::from_verified(
            call.verified_context,
            &call.state.read().await.isolation,
        )?;
        reader.attach_source(&core);
        Ok(Self {
            core,
            reader,
            signed_in: call.signed_in(),
        })
    }

    /// The schedule `name` of `tenant`, refused as an absent one when the caller does not see it.
    fn load(&self, tenant: &str, name: &str) -> Result<ScheduleRecord, String> {
        let id = ScheduleRecord::node_id(tenant, name);
        if !self.reader.row_readable(&self.core, &id) {
            return Err(format!("{SCHEDULE_NOT_FOUND}: {name}"));
        }
        load(&self.core, tenant, name, self.signed_in)
    }

    fn all(&self, tenant: &str) -> Result<Vec<ScheduleRecord>, String> {
        let prefix = ScheduleRecord::node_id(tenant, "");
        let ids = self
            .core
            .nodes_by_property("type", NODE_TYPE)
            .unwrap_or_else(|| self.core.node_ids());
        let mut records = Vec::new();
        for id in ids.iter().filter(|id| id.starts_with(&prefix)) {
            if !self.reader.row_readable(&self.core, id) {
                continue;
            }
            if let Some(raw) = self.core.get_node_properties(id) {
                records.push(read_body(&stored_body(&raw)?, self.signed_in)?);
            }
        }
        records.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(records)
    }

    /// The recorded ticks of the schedule `name` of `tenant`, in id order. The engine writes them
    /// and names no owner; a row somebody else planted under such an id is none.
    fn ticks(&self, tenant: &str, name: &str) -> Vec<ScheduleTickView> {
        let prefix = format!("schedule-tick:{tenant}:{name}:");
        self.core
            .node_ids()
            .iter()
            .filter(|id| id.starts_with(&prefix))
            .filter_map(|id| self.core.get_node_properties(id))
            .filter_map(|raw| medulla_types::msgpack::decode_property_value(&raw).ok())
            .filter(|fields| {
                let text = |key: &str| fields.get(key).and_then(Value::as_str);
                text("schedule") == Some(name)
                    && text(medulla_types::tenant_identity::NODE_TENANT_PROPERTY) == Some(tenant)
                    && ["_owner_id", "_owner"]
                        .iter()
                        .all(|key| fields.get(key).is_none())
            })
            .filter_map(|fields| tick_view(&fields))
            .collect()
    }
}

/// Create one schedule. The name is domain-specific on purpose: the served
/// tree's lexical, name-keyed call graph (the pinned-reference gate's reach,
/// MEDULLA-CONTRACT-R036) would otherwise read a bare `create` as every
/// other layer's entry construction, and the template admission anchor would
/// borrow this module's commit through a same-named function elsewhere.
pub(super) async fn create_schedule(
    call: ScheduleCall<'_>,
    graph: String,
    name: String,
    spec: Value,
    task_kind: String,
    policy: PolicyInput,
) -> Response {
    let result = async {
        let core = core_of(&call, &graph).await?;
        let tenant = call.verified_context.tenant().to_string();
        if core
            .get_node_properties(&ScheduleRecord::node_id(&tenant, &name))
            .is_some()
        {
            return Err(format!("{SCHEDULE_EXISTS}: {name}"));
        }
        let mut record = ScheduleRecord {
            name,
            // The owner's hashed principal scope: the key its fired jobs are owned by.
            owner: call.authority.actor_scope().to_string(),
            originator: String::new(),
            tenant,
            spec: parse_spec(spec)?,
            task_kind,
            state: ScheduleState::default(),
            before_wait: None,
            resumed_ms: 0,
            budget: policy.budget(None),
            exclusion_group: policy.exclusion_group,
            min_spacing_s: policy.min_spacing_s.unwrap_or(0),
        };
        record_owner(&call, &mut record)?;
        record.validate().map_err(refuse)?;
        record.spec.refuse_past(unix_ms() as u64).map_err(refuse)?;
        commit(&call, &graph, upsert_op(&call, &record)?).await?;
        view(record)
    }
    .await;
    typed::<JobScheduleCreate>(call.req_id, result)
}

pub(super) async fn get(call: ScheduleCall<'_>, graph: String, name: String) -> Response {
    let result = async {
        let seen = SeenSchedules::open(&call, &graph).await?;
        view(seen.load(call.verified_context.tenant(), &name)?)
    }
    .await;
    typed::<JobScheduleGet>(call.req_id, result)
}

pub(super) async fn update(
    call: ScheduleCall<'_>,
    graph: String,
    name: String,
    spec: Value,
    task_kind: String,
    policy: PolicyInput,
) -> Response {
    let result = async {
        let core = core_of(&call, &graph).await?;
        let existing = load(
            &core,
            call.verified_context.tenant(),
            &name,
            call.signed_in(),
        )?;
        existing
            .authorize_write(call.authority.actor_scope())
            .map_err(refuse)?;
        let spec = parse_spec(spec)?;
        if spec != existing.spec {
            spec.refuse_past(unix_ms() as u64).map_err(refuse)?;
        }
        let mut record = ScheduleRecord {
            spec,
            task_kind,
            budget: policy.budget(Some(existing.budget)),
            exclusion_group: policy.exclusion_group.or(existing.exclusion_group.clone()),
            min_spacing_s: policy.min_spacing_s.unwrap_or(existing.min_spacing_s),
            ..existing
        };
        // The owner's update re-binds the originator (a schedule stored before the field
        // gains one the moment its owner updates it).
        record_owner(&call, &mut record)?;
        record.validate().map_err(refuse)?;
        commit(&call, &graph, upsert_op(&call, &record)?).await?;
        view(record)
    }
    .await;
    typed::<JobScheduleUpdate>(call.req_id, result)
}

pub(super) async fn delete(call: ScheduleCall<'_>, graph: String, name: String) -> Response {
    let result = async {
        let core = core_of(&call, &graph).await?;
        let existing = load(
            &core,
            call.verified_context.tenant(),
            &name,
            call.signed_in(),
        )?;
        existing
            .authorize_write(call.authority.actor_scope())
            .map_err(refuse)?;
        let id = ScheduleRecord::node_id(&existing.tenant, &existing.name);
        commit(&call, &graph, json!({"op": "remove_node", "id": id})).await?;
        Ok(ScheduleRemoved {
            name: existing.name,
        })
    }
    .await;
    typed::<JobScheduleDelete>(call.req_id, result)
}

pub(super) async fn list(call: ScheduleCall<'_>, graph: String) -> Response {
    let result = async {
        let seen = SeenSchedules::open(&call, &graph).await?;
        Ok(ScheduleViewList {
            schedules: seen
                .all(call.verified_context.tenant())?
                .into_iter()
                .map(view)
                .collect::<Result<_, _>>()?,
        })
    }
    .await;
    typed::<JobScheduleList>(call.req_id, result)
}

/// Pause or resume a schedule. The owner only; a repeated pause or resume answers with the
/// unchanged record and writes nothing, so both are idempotent. The state is written only
/// through `ScheduleRecord::transition`.
///
/// A resume also confirms a schedule that waits for its owner: from then on it runs as the agent
/// of the caller. A pause leaves it waiting; it is paused when its owner is recorded. An administrator may confirm the one of somebody else, which makes it the
/// administrator's own. An `agent_run` is only its owner's to confirm: its task names the text of
/// the run by the schedule, and that text is the owner's.
///
/// `seen` is the schedule the caller has read. A resume of another one is refused, and an
/// administrator must name it, so that nobody takes over what it has not seen.
pub(super) async fn set_state(
    call: ScheduleCall<'_>,
    graph: String,
    name: String,
    switch: Switch,
    seen: Option<Value>,
) -> Response {
    let result = async {
        let core = core_of(&call, &graph).await?;
        let tenant = call.verified_context.tenant();
        let (existing, read) = load_with_body(&core, tenant, &name, call.signed_in())?;
        let waits = existing.state == ScheduleState::AwaitingOwner;
        let confirms = switch == Switch::Resume && waits;
        let owned = existing.authorize_write(call.authority.actor_scope());
        let takes_over = owned.is_err()
            && confirms
            && call.authority.is_admin()
            && existing.task_kind != medulla_jobs::schedule::AGENT_RUN_TASK_KIND;
        if !takes_over {
            owned.map_err(refuse)?;
        }
        let present = view(existing.clone())?;
        let known = match &seen {
            Some(seen) => is_present(seen, &present)?,
            None => !takes_over,
        };
        if !known {
            return Err(changed(&present));
        }
        let left_in = if waits {
            existing.before_wait
        } else {
            Some(existing.state)
        };
        if left_in == Some(switch.target()) && !confirms {
            return Ok(present);
        }
        let mut record = existing;
        if confirms {
            record.owner = call.authority.actor_scope().to_string();
            record_owner(&call, &mut record)?;
            if record.state == ScheduleState::AwaitingOwner {
                return Err(refuse(ScheduleError::new(
                    INVALID_SCHEDULE,
                    "an agent that acts for somebody else cannot start a schedule; resume it with \
                     the agent it shall run as",
                )));
            }
        }
        if record.state != switch.target() {
            record
                .transition(switch.event())
                .map_err(|e| e.to_string())?;
        }
        if switch == Switch::Resume {
            record.resumed_ms = unix_ms() as u64;
        }
        if confirms {
            commit_confirmed(&call, &graph, &record, &read).await?;
        } else {
            commit(&call, &graph, upsert_op(&call, &record)?).await?;
        }
        view(record)
    }
    .await;
    match switch {
        Switch::Pause => typed::<JobSchedulePause>(call.req_id, result),
        Switch::Resume => typed::<JobScheduleResume>(call.req_id, result),
    }
}

/// Ticks one schedule read returns when the op names no limit.
const DEFAULT_TICK_LIMIT: u32 = 20;
/// The most ticks one read returns.
const MAX_TICK_LIMIT: u32 = 200;

fn tick_view(fields: &Value) -> Option<ScheduleTickView> {
    let text = |key: &str| {
        fields
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string()
    };
    let number = |key: &str| fields.get(key).and_then(Value::as_u64).unwrap_or(0);
    let job = text("job_id");
    Some(ScheduleTickView {
        window_start_ms: fields.get("window_start_ms").and_then(Value::as_u64)?,
        outcome: text("outcome"),
        reason: text("reason"),
        host: text("host"),
        work_item_id: (!job.is_empty()).then_some(job),
        used_run_s: number("used_run_s"),
        used_tokens: number("used_tokens"),
    })
}

/// The last ticks of one schedule of the caller's tenant, oldest first. The schedule must
/// exist; a tick node belongs to it by its `schedule` and `tenant` fields.
pub(super) async fn ticks(
    call: ScheduleCall<'_>,
    graph: String,
    name: String,
    limit: Option<u32>,
) -> Response {
    let result = async {
        let seen = SeenSchedules::open(&call, &graph).await?;
        let tenant = call.verified_context.tenant();
        seen.load(tenant, &name)?;
        let mut found = seen.ticks(tenant, &name);
        found.sort_by_key(|tick| tick.window_start_ms);
        let keep = limit.unwrap_or(DEFAULT_TICK_LIMIT).clamp(1, MAX_TICK_LIMIT) as usize;
        let skip = found.len().saturating_sub(keep);
        Ok(ScheduleTickList {
            schedule: name,
            ticks: found.split_off(skip),
        })
    }
    .await;
    typed::<JobScheduleTicks>(call.req_id, result)
}

/// The longest range one calendar read covers.
const MAX_CALENDAR_RANGE_MS: u64 = 31 * 24 * 60 * 60 * 1_000;
/// Most entries (and, separately, logs) one calendar read returns.
const MAX_CALENDAR_ROWS: usize = 2_048;

/// The calendar of the caller's tenant over `[from_ms, to_ms)`: the windows each enabled
/// schedule fires in (a paused schedule fires none; its due windows record skipped ticks, which
/// the logs show) and the ticks already recorded in the range. Reads only the graph core; a
/// range over 31 days or an empty one refuses `INVALID_ARGUMENT`.
pub(super) async fn calendar(
    call: ScheduleCall<'_>,
    graph: String,
    from_ms: u64,
    to_ms: u64,
) -> Response {
    let result = async {
        if to_ms <= from_ms || to_ms - from_ms > MAX_CALENDAR_RANGE_MS {
            return Err(
                "INVALID_ARGUMENT: a schedule calendar range is 1 ms to 31 days".to_string(),
            );
        }
        let seen = SeenSchedules::open(&call, &graph).await?;
        let tenant = call.verified_context.tenant();
        let records = seen.all(tenant)?;
        let mut entries = Vec::new();
        let mut logs = Vec::new();
        for record in &records {
            if record.state == ScheduleState::Enabled {
                for at_ms in record.spec.due_windows(from_ms, to_ms).map_err(refuse)? {
                    entries.push(ScheduleCalendarEntry {
                        schedule_id: record.name.clone(),
                        at_ms,
                        agent_id: record.owner.clone(),
                    });
                }
            }
            for tick in seen.ticks(tenant, &record.name) {
                if (from_ms..to_ms).contains(&tick.window_start_ms) {
                    logs.push(ScheduleCalendarLog {
                        schedule_id: record.name.clone(),
                        at_ms: tick.window_start_ms,
                        outcome: tick.outcome,
                    });
                }
            }
        }
        entries.sort_by(|a, b| (a.at_ms, &a.schedule_id).cmp(&(b.at_ms, &b.schedule_id)));
        logs.sort_by(|a, b| (a.at_ms, &a.schedule_id).cmp(&(b.at_ms, &b.schedule_id)));
        entries.truncate(MAX_CALENDAR_ROWS);
        logs.truncate(MAX_CALENDAR_ROWS);
        Ok(ScheduleCalendar { entries, logs })
    }
    .await;
    typed::<JobScheduleCalendar>(call.req_id, result)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stored(state: &str, originator: &str) -> String {
        json!({
            "name": "nightly",
            "owner": "alice",
            "tenant": "t1",
            "spec": {"one_shot": {"at_ms": 1}},
            "task_kind": "association.refresh",
            "state": state,
            "budget": {"max_run_s": 1, "max_tokens": 1, "period_s": 1},
            "originator": originator,
        })
        .to_string()
    }

    // spec: MEDULLA-IDENTITY-R761.1.3
    // spec: MEDULLA-PLACEMENT-R751.756
    #[test]
    fn a_record_of_the_last_release_that_names_no_owner_waits_for_it() {
        for (state, before) in [
            ("enabled", ScheduleState::Enabled),
            ("paused", ScheduleState::Paused),
        ] {
            let read = read_body(&stored(state, ""), true).unwrap();
            assert_eq!(read.state, ScheduleState::AwaitingOwner);
            assert_eq!(read.before_wait, Some(before));

            // Its next write stores that, and a later read finds it as it is.
            let written = serde_json::to_string(&read).unwrap();
            assert_eq!(read_body(&written, true).unwrap(), read);
            // The one caller of an engine without sign-in owns every schedule.
            assert_eq!(read_body(&written, false).unwrap().state, before);

            let named = read_body(&stored(state, "alice"), true).unwrap();
            assert_eq!((named.state, named.before_wait), (before, None));
        }
    }

    // spec: MEDULLA-IDENTITY-R761.1.3
    #[test]
    fn a_waiting_record_is_not_started_by_the_names_it_holds() {
        let mut waiting: Value = serde_json::from_str(&stored("awaiting_owner", "alice")).unwrap();
        waiting["before_wait"] = "enabled".into();
        let read = read_body(&waiting.to_string(), true).unwrap();
        assert_eq!(read.state, ScheduleState::AwaitingOwner);
    }
}
