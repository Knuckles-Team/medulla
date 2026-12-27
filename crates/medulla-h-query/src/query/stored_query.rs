//! Stored, versioned queries (MEDULLA-FEDERATED-QUERY-R708.2 to R708.8): `StoredQueryPut`,
//! `StoredQueryCall`, the UQL form `CALL STORED name(args)`, and the reads and retirement of
//! a name: `StoredQueryGet`, `StoredQueryList` and `StoredQueryRetire`
//! (MEDULLA-FEDERATED-QUERY-R708.12).
//!
//! One immutable version is one node of label `StoredQuery` (`stored_query:<name>:<version>`).
//! A head node (`stored_query_head:<name>`) names the author and the highest published version.
//! Retiring a name writes a tombstone (`retired`) on its head node: the versions stay, the name
//! stops being served and is never published again. A materialized result is one
//! `StoredQueryResult` node per (version, caller, binding)
//! (`stored_query_result:<name>:<version>:<reader digest>:<args digest>`): its rows are the
//! ones that caller could read, so nobody else is answered from it or sees the node. Put and
//! Call run over the staged graph of the query gateway, so a record and its refreshed result
//! commit together or not at all. UQL stored queries run through `handle_uql`, the one served
//! UQL path, so typed parameter binding and the dependency-keyed result cache are the ones
//! every UQL read uses. SQL stored queries run through `handle_sql` and SPARQL stored queries
//! through the served SPARQL handler (R708.10); each `$name` becomes one typed, escaped literal
//! (`StoredQuery::render`), and a put refuses text that is not a parse-clean read.

use std::collections::BTreeMap;

use medulla_identity_core_types_relations::segment::{ShareScope, UnitPrincipal};
use medulla_query_types::wire::{UqlParam, UqlResult, UqlRow};
use medulla_server_api_knob_config::caller_rows::RESULT_ID_PREFIX;
use medulla_server_api_knob_config::read_scope::ReadCaller;
use medulla_source_types::catalog_queries::HIDDEN_PARAM;
use medulla_source_types::stored_query::{
    args_digest, decode_list_cursor, encode_list_cursor, lint_stored_query, needs_run, refuse,
    serve_materialized, staleness_s, RefreshPolicy, Served, StoredCall, StoredParamType,
    StoredQuery, StoredQueryLanguage, StoredQueryListEntry, StoredQueryPage, StoredQueryReceipt,
    StoredQueryRefusal, StoredQueryRetireReason, StoredQueryRetired, StoredQueryTombstone,
    StoredQueryView, StoredQueryWarning, StoredResult, ACCESS_DENIED, MAX_STORED_QUERY_LIST_LIMIT,
    STORED_QUERY_IMMUTABLE, STORED_QUERY_INVALID, STORED_QUERY_NOT_FOUND,
};
use serde_json::{json, Value};

use super::live_artifact::{response_body, row_json};
use super::uql_statement::handle_uql;
use super::*;

const QUERY_LABEL: &str = "StoredQuery";
const HEAD_LABEL: &str = "StoredQueryHead";
const RESULT_LABEL: &str = "StoredQueryResult";
const INTERNAL: &str = "INTERNAL";
/// The node property that holds the assets a stored query version reads
/// (MEDULLA-FEDERATED-QUERY-R708.9).
const REFERENCES_PROPERTY: &str = "references";
/// The head-node property that holds the tombstone of a retired name
/// (MEDULLA-FEDERATED-QUERY-R708.12).
const RETIRED_PROPERTY: &str = "retired";
/// The property of a kept result that holds the moment from which it is not served.
const KEPT_UNTIL_PROPERTY: &str = "kept_until_ms";
/// The property of a kept result that holds the mark of the rights it was made under
/// (`GraphCore::rights_mark`).
const RIGHTS_PROPERTY: &str = "rights_mark";

fn query_node(name: &str, version: u32) -> String {
    format!("stored_query:{name}:{version}")
}

/// The node-id prefix of every stored-query head; the rest of the id is the name.
const HEAD_NODE_PREFIX: &str = "stored_query_head:";

fn head_node(name: &str) -> String {
    format!("{HEAD_NODE_PREFIX}{name}")
}

fn result_node(name: &str, version: u32, digest: &str) -> String {
    format!("{RESULT_ID_PREFIX}{name}:{version}:{digest}")
}

/// The digest one caller keeps the result of one binding under: the one key of everything kept
/// for a reader (MEDULLA-IDENTITY-R943), and the tenants it reaches, which are rows of the graph.
/// A result outlives the graph version it was made at, so a call after one of them changed runs
/// again.
fn result_digest(ctx: &QueryHandlerCtx<'_>, bound: &BTreeMap<String, Value>) -> String {
    let digest_of =
        |reader: &str| args_digest(&BTreeMap::from([("reader".to_string(), json!(reader))]));
    #[cfg(feature = "security")]
    let reader = ctx.read_authority.map_or_else(
        || digest_of(&ctx.rls.read_key(ctx.caller)),
        GraphReadAuthority::result_reader,
    );
    #[cfg(not(feature = "security"))]
    let reader = digest_of(ctx.caller);
    let reach = ctx.read_authority.map_or_else(String::new, |authority| {
        let mut reach = authority.tenant_reach_scopes();
        reach.sort_unstable();
        reach.join("\u{1f}")
    });
    let asked = BTreeMap::from([
        ("args".to_string(), json!(bound)),
        ("reach".to_string(), json!(reach)),
    ]);
    format!("{reader}:{}", args_digest(&asked))
}

/// When a record the caller reads now closes (`GraphView::kept_until_ms`). A result made from it
/// is served no longer.
fn closes_at_ms(ctx: &QueryHandlerCtx<'_>) -> Option<u64> {
    let (view, _) = sql_read_snapshot(
        ctx.core,
        #[cfg(feature = "security")]
        ctx.caller,
        #[cfg(feature = "security")]
        ctx.rls,
        #[cfg(feature = "security")]
        ctx.read_authority,
    );
    view.kept_until_ms
}

fn internal(error: impl std::fmt::Display) -> StoredQueryRefusal {
    refuse(INTERNAL, error.to_string())
}

/// Route one stored-query method to its handler.
pub(crate) async fn dispatch_stored_query(
    ctx: &QueryHandlerCtx<'_>,
    method: Method,
) -> Result<Response, Method> {
    use medulla_protocol_types::result_contract::query as results;
    match method {
        Method::StoredQueryPut { query } => Ok(reply::<results::StoredQueryPut>(
            ctx.req_id,
            handle_stored_put(ctx, query),
        )),
        Method::StoredQueryCall {
            name,
            version,
            args,
        } => Ok(reply::<results::StoredQueryCall>(
            ctx.req_id,
            handle_stored_call(ctx, &name, version, &args, Fresh::Keep).await,
        )),
        Method::StoredQueryGet { name, version } => Ok(reply::<results::StoredQueryGet>(
            ctx.req_id,
            handle_stored_get(ctx, &name, version),
        )),
        Method::StoredQueryList {
            limit,
            cursor,
            author,
            include_retired,
        } => Ok(reply::<results::StoredQueryList>(
            ctx.req_id,
            handle_stored_list(
                ctx,
                limit,
                cursor.as_deref(),
                author.as_deref(),
                include_retired,
            ),
        )),
        Method::StoredQueryRetire { name, reason } => Ok(reply::<results::StoredQueryRetire>(
            ctx.req_id,
            handle_stored_retire(ctx, &name, reason),
        )),
        other => Err(other),
    }
}

fn reply<M: MethodResult>(req_id: u64, out: Result<M::Body, StoredQueryRefusal>) -> Response {
    match out
        .map_err(|refusal| refusal.to_string())
        .and_then(ResultPayload::of::<M>)
    {
        Ok(payload) => Response::ok(req_id, payload),
        Err(error) => Response::err(req_id, error),
    }
}

// ── Storage ───────────────────────────────────────────────────────────────────────────

fn props_of(core: &GraphCore, node: &str) -> Option<serde_json::Map<String, Value>> {
    let blob = core.get_node_properties(node)?;
    medulla_types::msgpack::decode_property_object(&blob).ok()
}

fn write_node(core: &GraphCore, node: String, props: &Value) -> Result<(), StoredQueryRefusal> {
    core.add_node(node, msgpack_bytes(props).map_err(internal)?);
    Ok(())
}

/// The row scopes of a stored-query node: its owner only, or every reader of the graph in the
/// owner's tenant.
const OWNER_ROWS: &str = "private";
const TENANT_ROWS: &str = "org";

/// `props` with the row tags of a stored-query node: its owner, the owner's tenant and the row
/// scope, so the node is read as a graph row by the same readers as through its methods. A query
/// version follows its share scope and a head is shared when one of its versions is. A
/// stored-query node is engine-written, so no write path stamps it; the row rules would
/// otherwise hide every one from each reader but `System`, which is what a kept result wants:
/// it is a copy of rows, so it is served only through a call, under the rights of that call.
fn tagged(mut props: Value, owner: &str, tenant: &str, shared: bool) -> Value {
    let scope = if shared { TENANT_ROWS } else { OWNER_ROWS };
    if let Some(object) = props.as_object_mut() {
        object.insert("_owner_id".into(), json!(owner));
        object.insert("_shared_scope".into(), json!(scope));
        object.insert(
            medulla_types::tenant_identity::NODE_TENANT_PROPERTY.into(),
            json!(tenant),
        );
    }
    props
}

/// The head of one name: its author, its highest published version and, once the name is
/// retired, its tombstone.
struct Head {
    author: String,
    latest: u32,
    /// Whether a version of the name was published with a wider scope than its author.
    shared: bool,
    retired: Option<StoredQueryTombstone>,
}

fn load_head(core: &GraphCore, name: &str) -> Option<Head> {
    let props = props_of(core, &head_node(name))?;
    Some(Head {
        author: props.get("author")?.as_str()?.to_string(),
        latest: u32::try_from(props.get("latest")?.as_u64()?).ok()?,
        shared: props.get("_shared_scope").and_then(Value::as_str) == Some(TENANT_ROWS),
        retired: props
            .get(RETIRED_PROPERTY)
            .and_then(|tombstone| serde_json::from_value(tombstone.clone()).ok()),
    })
}

/// One stored version and the tenant its author published in.
struct Stored {
    query: StoredQuery,
    author_tenant: String,
    created_at_ms: Option<u64>,
}

fn load_query(core: &GraphCore, name: &str, version: u32) -> Option<Stored> {
    let props = props_of(core, &query_node(name, version))?;
    Some(Stored {
        query: serde_json::from_value(props.get("query")?.clone()).ok()?,
        author_tenant: props
            .get("author_tenant")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        created_at_ms: props.get("created_at_ms").and_then(Value::as_u64),
    })
}

/// The kept result under `digest`, when it may still be served at `now`.
fn load_result(
    core: &GraphCore,
    (name, version): (&str, u32),
    digest: &str,
    now: u64,
) -> Option<StoredResult> {
    let props = props_of(core, &result_node(name, version, digest))?;
    // A right that was taken away since then may be one the rows rest on.
    let mark = core.rights_mark()?;
    if props.get(RIGHTS_PROPERTY).and_then(Value::as_str) != Some(mark.as_str()) {
        return None;
    }
    // The engine names no owner in what it keeps, so a row with one was written by somebody.
    if ["_owner", "_owner_id"]
        .iter()
        .any(|key| props.get(*key).is_some())
    {
        return None;
    }
    let until = props.get(KEPT_UNTIL_PROPERTY).and_then(Value::as_u64);
    if until.is_some_and(|until| until <= now) {
        return None;
    }
    serde_json::from_value(props.get("result")?.clone()).ok()
}

fn now_ms() -> u64 {
    medulla_kernel::kernel::dispatch_support::authoritative_now_ms()
}

pub(super) fn reader_of(ctx: &QueryHandlerCtx<'_>) -> UnitPrincipal {
    let mut principal = ReadCaller::from_authority(ctx.read_authority, ctx.graph_name).principal;
    principal.id = ctx.caller.to_string();
    principal
}

/// The author the built-in catalog queries report: they belong to the engine binary, not to a
/// principal, and no node of any graph holds them.
const BUILTIN_AUTHOR: &str = "engine";

/// The compiled catalog query of that name and version, when the graph holds no head of that
/// name (MEDULLA-TYPED-PACKS-R108.17). A graph that holds its own head of the name, retired or
/// not, wins: the built-in is only the answer for a name the graph never published. Only the
/// query text comes from the binary; it runs on the caller's own graph under the caller's own
/// read authority, so it adds no visibility.
fn builtin_query(
    ctx: &QueryHandlerCtx<'_>,
    name: &str,
    version: Option<u32>,
) -> Option<StoredQuery> {
    if ctx.core.has_node(&head_node(name)) {
        return None;
    }
    medulla_source_types::catalog_queries::catalog_queries()
        .into_iter()
        .find(|query| query.name == name && version.is_none_or(|wanted| wanted == query.version))
        .map(|mut query| {
            query.author = BUILTIN_AUTHOR.to_string();
            query
        })
}

// ── Lint (MEDULLA-FEDERATED-QUERY-R708.9) ─────────────────────────────────────────────

/// The assets a stored query reads, found by the extractor of its language: the SQL tables of a
/// SQL query, the scan labels of the plan a UQL query parses to. SPARQL has no extractor, so a
/// SPARQL stored query records no references and is never linted.
fn query_references(query: &StoredQuery) -> Vec<String> {
    match query.language {
        StoredQueryLanguage::Uql => {
            medulla_uql::parse_with(&query.text, &placeholder_params(query))
                .map(|plan| {
                    medulla_h_query_read_explain_handlers::query::asset_usage::plan_labels(&plan)
                })
                .unwrap_or_default()
        }
        #[cfg(feature = "federation-sql")]
        StoredQueryLanguage::Sql => query
            .render(&placeholder_values(query))
            .ok()
            .and_then(|text| {
                medulla_federation::sql_analysis::referenced_tables(
                    &text,
                    medulla_exec_incremental::sql_text::SqlDialect::Postgres,
                )
                .ok()
            })
            .unwrap_or_default(),
        #[cfg(not(feature = "federation-sql"))]
        StoredQueryLanguage::Sql => Vec::new(),
        StoredQueryLanguage::Sparql => Vec::new(),
    }
}

/// The assets the caller's tenant has flagged `deprecation`, read from the trust-flag nodes of
/// the graph.
fn deprecated_in(ctx: &QueryHandlerCtx<'_>) -> std::collections::BTreeSet<String> {
    let flags: Vec<serde_json::Map<String, Value>> = ctx
        .core
        .get_nodes_by_label(
            medulla_catalog_source_types::stewardship::TRUST_FLAG_LABEL,
            usize::MAX,
        )
        .into_iter()
        .filter_map(|(_, blob)| medulla_types::msgpack::decode_property_object(&blob).ok())
        .collect();
    medulla_catalog_source_types::stewardship::deprecated_assets(&flags, &reader_of(ctx).tenant)
}

/// The warnings of one stored version: its recorded references against the deprecated assets.
fn lint_version(ctx: &QueryHandlerCtx<'_>, references: &[String]) -> Vec<StoredQueryWarning> {
    if references.is_empty() {
        return Vec::new();
    }
    lint_stored_query(references, &deprecated_in(ctx))
}

/// The references recorded on a stored version node.
fn recorded_references(core: &GraphCore, name: &str, version: u32) -> Vec<String> {
    props_of(core, &query_node(name, version))
        .and_then(|props| serde_json::from_value(props.get(REFERENCES_PROPERTY)?.clone()).ok())
        .unwrap_or_default()
}

// ── Put ───────────────────────────────────────────────────────────────────────────────

/// Declared parameter types as placeholder bindings, so a put parses the text once.
fn placeholder_params(query: &StoredQuery) -> BTreeMap<String, UqlParam> {
    query
        .params
        .iter()
        .map(|(name, declared)| {
            let value = match declared {
                StoredParamType::String => UqlParam::Str(String::new()),
                StoredParamType::Int | StoredParamType::Float => UqlParam::Num(0.0),
                StoredParamType::Bool => UqlParam::Bool(false),
            };
            (name.clone(), value)
        })
        .collect()
}

/// Declared parameter types as placeholder JSON values, so a put renders the text once.
fn placeholder_values(query: &StoredQuery) -> BTreeMap<String, Value> {
    query
        .params
        .iter()
        .map(|(name, declared)| {
            let value = match declared {
                StoredParamType::String => json!(""),
                StoredParamType::Int => json!(0),
                StoredParamType::Float => json!(0.0),
                StoredParamType::Bool => json!(false),
            };
            (name.clone(), value)
        })
        .collect()
}

/// A SQL or SPARQL stored query must parse and must be a read; a stored query never writes.
fn check_text(language: StoredQueryLanguage, text: &str) -> Result<(), StoredQueryRefusal> {
    match language {
        StoredQueryLanguage::Sql => match medulla_sql_lang::sql::classify::classify(text) {
            Ok(medulla_sql_lang::sql::classify::StatementKind::Read)
            | Ok(medulla_sql_lang::sql::classify::StatementKind::Explain) => Ok(()),
            Ok(_) => Err(refuse(
                STORED_QUERY_INVALID,
                "a stored sql query must be a read statement",
            )),
            Err(error) => Err(refuse(STORED_QUERY_INVALID, error)),
        },
        #[cfg(feature = "sparql")]
        StoredQueryLanguage::Sparql => medulla_rdf::sparql::parse_query(text)
            .map(|_| ())
            .map_err(|error| refuse(STORED_QUERY_INVALID, error)),
        #[cfg(not(feature = "sparql"))]
        StoredQueryLanguage::Sparql => Err(refuse(
            STORED_QUERY_INVALID,
            "sparql is not served in this build",
        )),
        StoredQueryLanguage::Uql => Ok(()),
    }
}

/// Parse a stored UQL text and admit its sources for the caller: the author when it is stored,
/// and the caller of each run before a kept result is looked up. Answers whether the text writes
/// a source out in full (MEDULLA-UNIFIED-DATA-PLANE-R942).
fn admit_uql(ctx: &QueryHandlerCtx<'_>, query: &StoredQuery) -> Result<bool, StoredQueryRefusal> {
    let statement =
        medulla_uql::parse_statement_at(&query.text, &placeholder_params(query), ctx.now_secs)
            .map_err(|error| refuse(STORED_QUERY_INVALID, error.render(&query.text)))?;
    #[cfg(feature = "federation")]
    let written = medulla_server_ops::api::query_txn::inline_source::admit_plan(
        ctx.read_authority.and_then(GraphReadAuthority::carrier),
        &medulla_plan_uql::uql::serve::binding_plan(&statement).ops,
    )
    .map_err(|refused| match refused.split_once(": ") {
        Some((code, detail)) => refuse(code, detail),
        None => internal(refused),
    })?
    .is_some();
    #[cfg(not(feature = "federation"))]
    let written = {
        let _ = statement;
        false
    };
    Ok(written)
}

/// `StoredQueryPut`: validate, then publish one immutable version. The author is the
/// verified caller; the first author of a name owns every later version.
pub(crate) fn handle_stored_put(
    ctx: &QueryHandlerCtx<'_>,
    mut query: StoredQuery,
) -> Result<StoredQueryReceipt, StoredQueryRefusal> {
    query
        .validate(medulla_server_api_knob_config::knob_config::knobs().stored_query_min_period_s)?;
    match query.language {
        StoredQueryLanguage::Uql => {
            admit_uql(ctx, &query)?;
        }
        StoredQueryLanguage::Sql | StoredQueryLanguage::Sparql => {
            let text = query
                .render(&placeholder_values(&query))
                .map_err(|refusal| refuse(STORED_QUERY_INVALID, refusal.detail))?;
            check_text(query.language, &text)?;
        }
    }
    let head = load_head(ctx.core, &query.name);
    if let Some(head) = &head {
        if head.author != ctx.caller {
            return Err(refuse(
                ACCESS_DENIED,
                "the stored query belongs to another principal",
            ));
        }
    }
    if head.as_ref().is_some_and(|head| head.retired.is_some()) {
        return Err(refuse(
            STORED_QUERY_IMMUTABLE,
            format!("`{}` is retired and cannot be published again", query.name),
        ));
    }
    if ctx.core.has_node(&query_node(&query.name, query.version)) {
        return Err(refuse(
            STORED_QUERY_IMMUTABLE,
            format!(
                "version {} of `{}` is published and cannot change",
                query.version, query.name
            ),
        ));
    }
    query.author = ctx.caller.to_string();
    let references = query_references(&query);
    let shared = query.share != ShareScope::Private;
    let name_shared = shared || head.as_ref().is_some_and(|head| head.shared);
    let latest = head.map_or(0, |head| head.latest).max(query.version);
    let props = json!({
        "type": QUERY_LABEL,
        "name": query.name,
        "version": query.version,
        "author": query.author,
        "author_tenant": reader_of(ctx).tenant,
        "created_at_ms": now_ms(),
        "query": serde_json::to_value(&query).map_err(internal)?,
        (REFERENCES_PROPERTY): references,
    });
    let tenant = reader_of(ctx).tenant;
    write_node(
        ctx.core,
        query_node(&query.name, query.version),
        &tagged(props, ctx.caller, &tenant, shared),
    )?;
    let head = json!({
        "type": HEAD_LABEL,
        "name": query.name,
        "author": query.author,
        "latest": latest,
    });
    write_node(
        ctx.core,
        head_node(&query.name),
        &tagged(head, ctx.caller, &tenant, name_shared),
    )?;
    let warnings = lint_version(ctx, &references);
    Ok(StoredQueryReceipt { query, warnings })
}

// ── Get, List and Retire (MEDULLA-FEDERATED-QUERY-R708.12) ─────────────────────────────

/// The one refusal of every read and retirement that cannot name its target: a missing name,
/// a retired name, a version that was never published, a name outside the caller's share scope
/// and a name another principal authored all answer this exact text, so the answer is not an
/// existence oracle.
fn hidden(name: &str) -> StoredQueryRefusal {
    refuse(STORED_QUERY_NOT_FOUND, format!("no stored query `{name}`"))
}

/// How many head nodes one step of a list reads.
const LIST_READ: usize = 1_024;

/// The core a read runs over: the caller's row-security view.
fn visible_core(ctx: &QueryHandlerCtx<'_>) -> std::sync::Arc<GraphCore> {
    ctx.read_authority.map_or_else(
        || std::sync::Arc::clone(ctx.core),
        |authority| authority.project_core(ctx.core),
    )
}

/// Whether the verified caller may see this stored version: its author always, anyone else only
/// inside the share scope.
fn callable_by_reader(ctx: &QueryHandlerCtx<'_>, stored: &Stored) -> bool {
    let author = UnitPrincipal {
        id: stored.query.author.clone(),
        placement: ctx.graph_name.to_string(),
        tenant: stored.author_tenant.clone(),
    };
    stored.query.may_call(&reader_of(ctx), &author)
}

/// `StoredQueryGet`: one published version as written. A missing, retired or out-of-scope name
/// refuses the one `hidden` text.
pub(crate) fn handle_stored_get(
    ctx: &QueryHandlerCtx<'_>,
    name: &str,
    version: Option<u32>,
) -> Result<StoredQueryView, StoredQueryRefusal> {
    if let Some(query) = builtin_query(ctx, name, version) {
        return Ok(StoredQueryView {
            name: query.name,
            version: query.version,
            language: query.language,
            text: query.text,
            params: query.params,
            materialize: query.materialize,
            refresh: query.refresh,
            share: query.share,
            author: query.author,
            created_at_ms: None,
        });
    }
    let core = visible_core(ctx);
    let head = load_head(&core, name).ok_or_else(|| hidden(name))?;
    if head.retired.is_some() {
        return Err(hidden(name));
    }
    let version = version.unwrap_or(head.latest);
    let stored = load_query(&core, name, version).ok_or_else(|| hidden(name))?;
    if !callable_by_reader(ctx, &stored) {
        return Err(hidden(name));
    }
    let query = stored.query;
    Ok(StoredQueryView {
        name: query.name,
        version: query.version,
        language: query.language,
        text: query.text,
        params: query.params,
        materialize: query.materialize,
        refresh: query.refresh,
        share: query.share,
        author: query.author,
        created_at_ms: stored.created_at_ms,
    })
}

/// `StoredQueryList`: one name-ordered page of the names whose latest version the caller may
/// call. The cursor resumes strictly after the last name of the previous page and is bound to
/// the reader's tenant.
pub(crate) fn handle_stored_list(
    ctx: &QueryHandlerCtx<'_>,
    limit: Option<u32>,
    cursor: Option<&str>,
    author: Option<&str>,
    include_retired: bool,
) -> Result<StoredQueryPage, StoredQueryRefusal> {
    let limit = limit.unwrap_or(MAX_STORED_QUERY_LIST_LIMIT);
    if limit == 0 || limit > MAX_STORED_QUERY_LIST_LIMIT {
        return Err(refuse(
            STORED_QUERY_INVALID,
            format!("stored query list limit must be 1..={MAX_STORED_QUERY_LIST_LIMIT}"),
        ));
    }
    let tenant = reader_of(ctx).tenant;
    let resume_after = cursor
        .map(|cursor| decode_list_cursor(&tenant, cursor))
        .transpose()?;
    let core = visible_core(ctx);
    // Head node ids sort exactly as names do (one shared prefix), so the label's keyset page
    // resumes strictly after the cursor's name. The read goes on until it holds one entry more
    // than the page: a page is full or the last one, however many heads are not the reader's.
    let mut after = resume_after.as_deref().map(head_node);
    let wanted = limit as usize;
    let mut queries: Vec<StoredQueryListEntry> = Vec::new();
    'heads: loop {
        let heads = core.get_nodes_by_label_page(HEAD_LABEL, after.as_deref(), LIST_READ);
        let last = heads.len() < LIST_READ;
        for (id, _) in heads {
            if let Some(entry) = listed(ctx, &core, &id, author, include_retired) {
                queries.push(entry);
                if queries.len() > wanted {
                    break 'heads;
                }
            }
            after = Some(id);
        }
        if last {
            break;
        }
    }
    // The built-in catalog queries the graph holds no head of join the page in name order, up
    // to the last head that was read (all of them once the heads are exhausted).
    let bound = (queries.len() > wanted)
        .then(|| queries.last().map(|entry| entry.name.clone()))
        .flatten();
    if author.is_none_or(|wanted| wanted == BUILTIN_AUTHOR) {
        for query in medulla_source_types::catalog_queries::catalog_queries() {
            let after_cursor = resume_after
                .as_deref()
                .is_none_or(|resume| query.name.as_str() > resume);
            let within_bound = bound
                .as_deref()
                .is_none_or(|last| query.name.as_str() <= last);
            if after_cursor && within_bound && !ctx.core.has_node(&head_node(&query.name)) {
                queries.push(StoredQueryListEntry {
                    name: query.name,
                    latest_version: query.version,
                    author: BUILTIN_AUTHOR.to_string(),
                    retired: None,
                });
            }
        }
        queries.sort_by(|left, right| left.name.cmp(&right.name));
    }
    let more = queries.len() > wanted;
    queries.truncate(wanted);
    let next_cursor = queries
        .last()
        .filter(|_| more)
        .map(|entry| encode_list_cursor(&tenant, &entry.name));
    Ok(StoredQueryPage {
        queries,
        next_cursor,
    })
}

/// The list entry of one head, or nothing when it is not one the reader asked for or may call.
fn listed(
    ctx: &QueryHandlerCtx<'_>,
    core: &GraphCore,
    id: &str,
    author: Option<&str>,
    include_retired: bool,
) -> Option<StoredQueryListEntry> {
    let name = id.strip_prefix(HEAD_NODE_PREFIX)?.to_string();
    let head = load_head(core, &name)?;
    if (head.retired.is_some() && !include_retired)
        || author.is_some_and(|author| head.author != author)
    {
        return None;
    }
    let stored = load_query(core, &name, head.latest)?;
    callable_by_reader(ctx, &stored).then_some(StoredQueryListEntry {
        name,
        latest_version: head.latest,
        author: head.author,
        retired: head.retired,
    })
}

/// `StoredQueryRetire`: write the tombstone on the head of a name the verified caller authored.
/// The versions and results stay; the name stops being served and cannot be published again. A
/// missing name and another principal's name refuse the one `hidden` text. Retiring a retired
/// name answers its existing tombstone and writes nothing.
pub(crate) fn handle_stored_retire(
    ctx: &QueryHandlerCtx<'_>,
    name: &str,
    reason: StoredQueryRetireReason,
) -> Result<StoredQueryRetired, StoredQueryRefusal> {
    let head = load_head(ctx.core, name)
        .filter(|head| head.author == ctx.caller)
        .ok_or_else(|| hidden(name))?;
    if let Some(tombstone) = head.retired {
        return Ok(StoredQueryRetired {
            name: name.to_string(),
            retired: true,
            tombstone,
        });
    }
    let tombstone = StoredQueryTombstone {
        reason,
        retired_at_ms: now_ms(),
        retired_by: ctx.caller.to_string(),
    };
    let props = json!({
        "type": HEAD_LABEL,
        "name": name,
        "author": head.author,
        "latest": head.latest,
        (RETIRED_PROPERTY): serde_json::to_value(&tombstone).map_err(internal)?,
    });
    let tenant = reader_of(ctx).tenant;
    write_node(
        ctx.core,
        head_node(name),
        &tagged(props, ctx.caller, &tenant, head.shared),
    )?;
    Ok(StoredQueryRetired {
        name: name.to_string(),
        retired: true,
        tombstone,
    })
}

// ── Call ──────────────────────────────────────────────────────────────────────────────

fn uql_params(bound: &BTreeMap<String, Value>) -> BTreeMap<String, UqlParam> {
    bound
        .iter()
        .filter_map(|(name, value)| {
            let param = match value {
                Value::String(text) => UqlParam::Str(text.clone()),
                Value::Bool(flag) => UqlParam::Bool(*flag),
                Value::Number(number) => UqlParam::Num(number.as_f64()?),
                _ => return None,
            };
            Some((name.clone(), param))
        })
        .collect()
}

/// Run one UQL text through the served UQL path: the columns, the rows as objects and the
/// snapshot revision they were read at.
async fn run_uql(
    ctx: &QueryHandlerCtx<'_>,
    text: &str,
    bound: &BTreeMap<String, Value>,
) -> Result<(Vec<String>, Value, u64), String> {
    let response = handle_uql(
        ctx,
        text.to_string(),
        uql_params(bound),
        false,
        Default::default(),
        None,
    )
    .await
    .map_err(|_| "UQL is not served in this build".to_string())?;
    match response_body::<UqlResult>(response)? {
        UqlResult::Rows {
            columns,
            rows,
            snapshot_revision,
            ..
        } => {
            let objects = rows
                .into_iter()
                .map(|row| row_json(&columns, row))
                .collect();
            Ok((columns, Value::Array(objects), snapshot_revision))
        }
        _ => Err("the stored UQL statement does not return rows".to_string()),
    }
}

/// Whether every row `query` reads is one of the graph it is stored in, as its text says. What
/// is not known to stay in the graph counts as another place.
fn reads_only_this_graph(query: &StoredQuery, bound: &BTreeMap<String, Value>) -> bool {
    match query.language {
        StoredQueryLanguage::Uql => medulla_uql::parse_with(&query.text, &uql_params(bound))
            .is_ok_and(|plan| medulla_query_types::wire::reads_one_graph(&plan.ops)),
        StoredQueryLanguage::Sql => {
            let tables = query_references(query);
            !tables.is_empty()
                && tables.iter().all(|table| {
                    let name = table.rsplit('.').next().unwrap_or(table);
                    !table.contains('.') && ["nodes", "edges"].contains(&name)
                })
        }
        StoredQueryLanguage::Sparql => {
            let text = query.text.to_ascii_uppercase();
            !["GRAPH", "FROM", "SERVICE"]
                .iter()
                .any(|word| text.contains(word))
        }
    }
}

/// Run one stored query in its own language through the served handler of that language.
/// SQL rows and SPARQL bindings become one object per row keyed by column, like UQL rows.
async fn run_stored(
    ctx: &QueryHandlerCtx<'_>,
    query: &StoredQuery,
    bound: &BTreeMap<String, Value>,
) -> Result<(Vec<String>, Value, u64), String> {
    let text = query.render(bound).map_err(|refusal| refusal.to_string())?;
    match query.language {
        StoredQueryLanguage::Uql => run_uql(ctx, &text, bound).await,
        StoredQueryLanguage::Sql => run_sql(ctx, &text).await,
        StoredQueryLanguage::Sparql => run_sparql_stored(ctx, &text).await,
    }
}

fn objects(columns: &[String], rows: Vec<Vec<Value>>) -> Value {
    Value::Array(
        rows.into_iter()
            .map(|cells| {
                Value::Object(
                    columns
                        .iter()
                        .cloned()
                        .zip(cells.into_iter().chain(std::iter::repeat(Value::Null)))
                        .collect(),
                )
            })
            .collect(),
    )
}

#[cfg(feature = "query")]
async fn run_sql(
    ctx: &QueryHandlerCtx<'_>,
    text: &str,
) -> Result<(Vec<String>, Value, u64), String> {
    let response = handle_sql(ctx, text.to_string(), Vec::new())
        .await
        .map_err(|_| "SQL is not served in this build".to_string())?;
    let result =
        response_body::<medulla_protocol_types_result_contract::support_01::QueryResult>(response)?;
    let rows = result
        .rows
        .iter()
        .map(|blob| rmp_serde::from_slice::<Vec<Value>>(blob).map_err(|e| e.to_string()))
        .collect::<Result<Vec<_>, _>>()?;
    let objects = objects(&result.columns, rows);
    Ok((result.columns, objects, ctx.core.version()))
}

#[cfg(not(feature = "query"))]
async fn run_sql(
    _ctx: &QueryHandlerCtx<'_>,
    _text: &str,
) -> Result<(Vec<String>, Value, u64), String> {
    Err("SQL is not served in this build".to_string())
}

#[cfg(feature = "sparql")]
async fn run_sparql_stored(
    ctx: &QueryHandlerCtx<'_>,
    text: &str,
) -> Result<(Vec<String>, Value, u64), String> {
    let response = super::live_artifact::sparql_response(ctx, text).await?;
    let result = response_body::<medulla_protocol_types_result_contract::support_01::SparqlResult>(
        response,
    )?;
    let rows = result
        .rows
        .into_iter()
        .map(|cells| {
            cells
                .into_iter()
                .map(|cell| cell.map_or(Value::Null, |term| Value::String(term.display_text())))
                .collect()
        })
        .collect();
    let objects = objects(&result.vars, rows);
    Ok((result.vars, objects, ctx.core.version()))
}

#[cfg(not(feature = "sparql"))]
async fn run_sparql_stored(
    _ctx: &QueryHandlerCtx<'_>,
    _text: &str,
) -> Result<(Vec<String>, Value, u64), String> {
    Err("SPARQL is not served in this build".to_string())
}

/// A run failure as a refusal: the engine's own code when the text carries one.
fn run_refusal(text: String) -> StoredQueryRefusal {
    let code = text
        .split(':')
        .next()
        .filter(|head| {
            !head.is_empty()
                && head
                    .chars()
                    .all(|c| c.is_ascii_uppercase() || c == '_' || c.is_ascii_digit())
        })
        .unwrap_or(INTERNAL);
    refuse(code, text.clone())
}

/// What a call does with a result it had to compute.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Fresh {
    /// It is kept for the next call. The graph of the request is a staged one, which is committed.
    Keep,
    /// It is only answered. The request is a read and its graph is the served one.
    Answer,
}

/// `StoredQueryCall`: resolve the version, check the share scope, bind the arguments, then
/// serve the rows (materialized or fresh) with their freshness.
pub(crate) async fn handle_stored_call(
    ctx: &QueryHandlerCtx<'_>,
    name: &str,
    version: Option<u32>,
    args: &BTreeMap<String, Value>,
    fresh: Fresh,
) -> Result<StoredCall, StoredQueryRefusal> {
    let not_found = || refuse(STORED_QUERY_NOT_FOUND, format!("no stored query `{name}`"));
    if let Some(query) = builtin_query(ctx, name, version) {
        return call_builtin(ctx, query, args).await;
    }
    let head = load_head(ctx.core, name);
    if head.as_ref().is_some_and(|head| head.retired.is_some()) {
        return Err(not_found());
    }
    let version = match version {
        Some(version) => version,
        None => head.ok_or_else(not_found)?.latest,
    };
    let stored = load_query(ctx.core, name, version).ok_or_else(not_found)?;
    let query = &stored.query;
    let author = UnitPrincipal {
        id: query.author.clone(),
        placement: ctx.graph_name.to_string(),
        tenant: stored.author_tenant,
    };
    if !query.may_call(&reader_of(ctx), &author) {
        // The same refusal as a missing or retired name: the caller learns nothing about
        // whether the name exists.
        return Err(not_found());
    }
    let written = matches!(query.language, StoredQueryLanguage::Uql) && admit_uql(ctx, query)?;
    let bound = query.bind(args)?;
    let now = now_ms();
    // The lint runs before each run; it warns and never stops the run.
    let warnings = lint_version(ctx, &recorded_references(ctx.core, name, version));
    // The rows of a source written out in full are answered and not kept, so none stay behind
    // for a caller who loses the right. Neither are rows of anything beside this graph, where
    // no mark tells that a right was taken away.
    let kept_over_writes = matches!(query.refresh, RefreshPolicy::Period { .. });
    if !query.materialize || written || kept_over_writes && !reads_only_this_graph(query, &bound) {
        let (columns, rows, generation) =
            run_stored(ctx, query, &bound).await.map_err(run_refusal)?;
        let row_count = rows.as_array().map_or(0, |rows| rows.len() as u64);
        return Ok(StoredCall {
            name: name.to_string(),
            version,
            materialized: false,
            columns,
            rows,
            row_count,
            input_generation: generation,
            refreshed_at_ms: now,
            staleness_s: 0,
            warnings,
        });
    }
    let digest = result_digest(ctx, &bound);
    let prior = load_result(ctx.core, (name, version), &digest, now);
    let mut closes = None;
    let rights = ctx.core.rights_mark();
    let outcome = if needs_run(query.refresh, prior.as_ref(), now) {
        let before = closes_at_ms(ctx);
        let outcome = run_stored(ctx, query, &bound).await.map_err(run_refusal)?;
        // The run read the graph between these two looks at it.
        closes = [before, closes_at_ms(ctx)].into_iter().flatten().min();
        Some(outcome)
    } else {
        None
    };
    let (mut result, served) = serve_materialized(query.refresh, prior, now, || {
        outcome.ok_or_else(|| "the run was skipped".to_string())
    })
    .map_err(internal)?;
    if served == Served::Recomputed && fresh == Fresh::Keep {
        result.warnings = warnings.clone();
        let props = json!({
            "type": RESULT_LABEL,
            "name": name,
            "version": version,
            "args_digest": digest,
            "result": serde_json::to_value(&result).map_err(internal)?,
            (KEPT_UNTIL_PROPERTY): closes,
            (RIGHTS_PROPERTY): rights,
            (medulla_types::tenant_identity::NODE_TENANT_PROPERTY): reader_of(ctx).tenant,
        });
        write_node(ctx.core, result_node(name, version, &digest), &props)?;
    }
    Ok(StoredCall {
        name: name.to_string(),
        version,
        materialized: true,
        staleness_s: staleness_s(result.refreshed_at_ms, now),
        columns: result.columns,
        rows: result.rows,
        row_count: result.row_count,
        input_generation: result.input_generation,
        refreshed_at_ms: result.refreshed_at_ms,
        warnings,
    })
}

/// The connectors and assets of withdrawn packs (MEDULLA-TYPED-PACKS-R106.9), each between two
/// spaces; empty when nothing is withdrawn. Read from memory, once for a call.
#[cfg(feature = "redb")]
async fn withdrawn_assets(ctx: &QueryHandlerCtx<'_>) -> Result<String, String> {
    use medulla_catalog::connector::{asset_node, encode};
    use medulla_catalog_types::connector_pack::PackEntryKind;

    if ctx.state.read().await.persist_dir.is_none() {
        // Without a library there is no pack to withdraw.
        return Ok(String::new());
    }
    let store = medulla_persistence_records::agent_library::shared_agent_library(ctx.state).await?;
    let bootstrap = ctx.state.read().await.connector_pack_importers.clone();
    let withdrawn = medulla_persistence_catalog_ledgers::connector_pack::withdrawn::withdrawn(
        &store,
        &reader_of(ctx).tenant,
        bootstrap.as_deref(),
    )?;
    let connectors = withdrawn.connectors.iter().map(|name| encode(name));
    let members = withdrawn
        .members
        .iter()
        .filter_map(|(connector, kind, name)| {
            let kind = match kind {
                PackEntryKind::Tool => "tool",
                PackEntryKind::Prompt => "prompt",
                PackEntryKind::Skill => "skill",
                PackEntryKind::Resource => "mcp-resource",
                _ => return None,
            };
            Some(asset_node(connector, kind, name))
        });
    let hidden: String = connectors
        .chain(members)
        .map(|name| format!(" {name} "))
        .collect();
    Ok(hidden)
}

/// A build without the library holds no pack.
#[cfg(not(feature = "redb"))]
async fn withdrawn_assets(_ctx: &QueryHandlerCtx<'_>) -> Result<String, String> {
    Ok(String::new())
}

/// Run one built-in catalog query on the caller's own graph. It is never materialized, so the
/// call writes nothing into the graph.
async fn call_builtin(
    ctx: &QueryHandlerCtx<'_>,
    query: StoredQuery,
    args: &BTreeMap<String, Value>,
) -> Result<StoredCall, StoredQueryRefusal> {
    let mut args = args.clone();
    if query.params.contains_key(HIDDEN_PARAM) {
        // Bound by the engine for whoever asks, over anything the caller says.
        let hidden = withdrawn_assets(ctx).await.map_err(run_refusal)?;
        args.insert(HIDDEN_PARAM.to_string(), json!(hidden));
    }
    let bound = query.bind(&args)?;
    let (columns, rows, generation) = run_stored(ctx, &query, &bound).await.map_err(run_refusal)?;
    let row_count = rows.as_array().map_or(0, |rows| rows.len() as u64);
    Ok(StoredCall {
        name: query.name,
        version: query.version,
        materialized: false,
        columns,
        rows,
        row_count,
        input_generation: generation,
        refreshed_at_ms: now_ms(),
        staleness_s: 0,
        warnings: Vec::new(),
    })
}

// ── UQL: CALL STORED name[@version](arg = literal, …) ─────────────────────────────────

/// Serve a `CALL STORED` statement through the same handler as `StoredQueryCall`, answering
/// in the shape of every UQL read. A statement is a read: it is answered from a kept result
/// that is not due, and one it computes anew is not kept.
pub(crate) async fn handle_call_stored_statement(
    ctx: &QueryHandlerCtx<'_>,
    call: medulla_uql::CallStored,
) -> Response {
    use medulla_protocol_types::result_contract::query as results;
    let args = call
        .args
        .into_iter()
        .map(|(name, arg)| {
            let value = match arg {
                medulla_uql::CallArg::Str(text) => Value::String(text),
                medulla_uql::CallArg::Num(number) => {
                    if number.fract() == 0.0 && number.abs() < 9.0e15 {
                        json!(number as i64)
                    } else {
                        json!(number)
                    }
                }
                medulla_uql::CallArg::Bool(flag) => Value::Bool(flag),
            };
            (name, value)
        })
        .collect();
    let called = match handle_stored_call(ctx, &call.name, call.version, &args, Fresh::Answer).await
    {
        Ok(called) => called,
        Err(refusal) => return Response::err(ctx.req_id, refusal.to_string()),
    };
    let rows = called
        .rows
        .as_array()
        .map(|objects| {
            objects
                .iter()
                .map(|object| UqlRow {
                    id: object
                        .get("id")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string(),
                    score: object
                        .get("score")
                        .and_then(Value::as_f64)
                        .map(|s| s as f32),
                    channels: called
                        .columns
                        .iter()
                        .map(|column| object.get(column).and_then(Value::as_f64))
                        .collect(),
                    knowledge: None,
                    proof: None,
                    provenance: Default::default(),
                })
                .collect()
        })
        .unwrap_or_default();
    let body = UqlResult::Rows {
        columns: called.columns,
        rows,
        warnings: vec![format!(
            "stored query `{}` version {}: staleness_s={}",
            called.name, called.version, called.staleness_s
        )],
        snapshot_revision: called.input_generation,
        knowledge_revision: 0,
        source_coverage: Vec::new(),
        historical_risk: Vec::new(),
        cost: None,
    };
    match ResultPayload::of::<results::Uql>(body) {
        Ok(payload) => Response::ok(ctx.req_id, payload),
        Err(error) => Response::err(ctx.req_id, error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: MEDULLA-FEDERATED-QUERY-R708.5
    #[test]
    fn a_kept_result_is_served_until_a_record_it_was_made_from_closes() {
        let result = StoredResult {
            columns: vec!["id".into()],
            rows: json!([{"id": "a"}]),
            row_count: 1,
            input_generation: 1,
            refreshed_at_ms: 10,
            warnings: Vec::new(),
        };
        let kept = |until: Value, now: u64| {
            let core = GraphCore::new();
            let props = json!({
                "result": serde_json::to_value(&result).unwrap(),
                (KEPT_UNTIL_PROPERTY): until,
                (RIGHTS_PROPERTY): core.rights_mark(),
            });
            write_node(&core, result_node("q", 1, "digest"), &props).unwrap();
            load_result(&core, ("q", 1), "digest", now).is_some()
        };
        assert!(kept(Value::Null, u64::MAX));
        assert!(kept(json!(100), 99));
        assert!(!kept(json!(100), 100));
    }

    // spec: MEDULLA-FEDERATED-QUERY-R770.9
    #[test]
    fn a_result_is_kept_over_writes_only_when_it_stays_in_its_graph() {
        let stays = |language: &str, text: &str| {
            let query: StoredQuery = serde_json::from_value(json!({
                "name": "q", "version": 1, "language": language, "text": text, "params": {},
                "materialize": true, "refresh": {"kind": "period", "seconds": 3600},
            }))
            .unwrap();
            reads_only_this_graph(&query, &BTreeMap::new())
        };
        assert!(stays("uql", "MATCH (:Doc) |> LIMIT 1"));
        assert!(stays("sparql", "SELECT ?s WHERE { ?s ?p ?o }"));
        for beyond in [
            "SELECT ?s WHERE { GRAPH <urn:other> { ?s ?p ?o } }",
            "SELECT ?s FROM <urn:other> WHERE { ?s ?p ?o }",
            "SELECT ?s WHERE { SERVICE <urn:other> { ?s ?p ?o } }",
        ] {
            assert!(!stays("sparql", beyond), "{beyond}");
        }
        #[cfg(feature = "federation-sql")]
        {
            assert!(stays("sql", "SELECT id FROM nodes"));
            assert!(!stays("sql", "SELECT id FROM warehouse"));
            assert!(!stays(
                "sql",
                "SELECT n.id FROM nodes n JOIN lake.nodes l ON l.id = n.id"
            ));
        }
    }
}
