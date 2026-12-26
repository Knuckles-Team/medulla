use std::sync::Arc;

use medulla_graph_core::graph::GraphCore;
use medulla_graph_core::graph::GraphView;
use medulla_protocol_types_result_contract::support_04::Response;
use medulla_protocol_types_result_contract::support_04::ResultPayload;
use medulla_server_api::compute::compute_off_lock;

/// Whether a SPARQL response carries per-row witness proofs (EH-197).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SparqlProofMode {
    Rows,
    RowsWithProofs,
}

impl SparqlProofMode {
    /// The mode a request's `explain` flag asks for.
    pub(super) fn of(explain: bool) -> Self {
        if explain {
            Self::RowsWithProofs
        } else {
            Self::Rows
        }
    }
}

/// The shape policies a SPARQL read is held to, and where the record of their evaluation goes
/// (MEDULLA-FEDERATED-QUERY-R706.12).
pub(super) struct SparqlShapeGate {
    pub(super) policies: medulla_exec_incremental::policy_mask::PolicySet,
    pub(super) principal: String,
    pub(super) log: Arc<medulla_exec_incremental::policy_mask::PolicyEvaluationLog>,
}

/// The query of one SPARQL read: its text, its LPG→RDF projection, whether rows carry proofs,
/// the solution budget and the negotiated graph media type.
pub(super) struct SparqlQuery {
    pub(super) query: String,
    pub(super) proj: medulla_rdf::sparql::Projection,
    pub(super) mode: SparqlProofMode,
    pub(super) max_solutions: usize,
    pub(super) graph_media_type: Option<&'static str>,
    /// The graphs the query is evaluated over when it names any
    /// (MEDULLA-FEDERATED-QUERY-R746.2); `None` is a query over the request graph alone.
    pub(super) dataset: Option<super::dataset::ResolvedDataset>,
}

/// The graph node a bound term names, if any: an IRI as its bracketed or bare key or as the
/// node a projected IRI of the core ontology namespace stands for, and a blank node as its
/// `_:` key. A literal or a quoted triple names no node.
fn node_of_cell(
    view: &GraphView,
    cell: &medulla_protocol_types_result_contract::support_01::SparqlTerm,
) -> Option<String> {
    use medulla_protocol_types_result_contract::support_01::SparqlTermKind;
    let candidates: Vec<String> = match cell.kind {
        SparqlTermKind::Iri => {
            let bare = cell.value.as_str();
            let local = bare.strip_prefix(medulla_types::ontology_base::CORE_NAMESPACE);
            [
                Some(format!("<{bare}>")),
                Some(bare.to_string()),
                local.map(str::to_string),
            ]
            .into_iter()
            .flatten()
            .collect()
        }
        SparqlTermKind::Bnode => vec![format!("_:{}", cell.value)],
        SparqlTermKind::Literal | SparqlTermKind::Triple => return None,
    };
    candidates
        .into_iter()
        .find(|candidate| view.node_properties.contains_key(candidate.as_str()))
}

/// The wire form of one solution term (MEDULLA-FEDERATED-QUERY-R742.3).
pub(super) fn wire_term(
    term: &medulla_rdf::sparql::Binding,
) -> medulla_protocol_types_result_contract::support_01::SparqlTerm {
    use medulla_protocol_types_result_contract::support_01::{SparqlTerm, SparqlTermKind};
    use medulla_rdf::sparql::Binding;
    match term {
        Binding::Iri(iri) => SparqlTerm {
            kind: SparqlTermKind::Iri,
            value: iri.clone(),
            datatype: None,
            language: None,
        },
        Binding::Blank(label) => SparqlTerm {
            kind: SparqlTermKind::Bnode,
            value: label.clone(),
            datatype: None,
            language: None,
        },
        Binding::Literal(literal) => SparqlTerm {
            kind: SparqlTermKind::Literal,
            value: literal.lexical.clone(),
            datatype: Some(literal.datatype.clone()),
            language: literal.language.clone(),
        },
        Binding::Triple(_) => SparqlTerm {
            kind: SparqlTermKind::Triple,
            value: term.to_ntriples(),
            datatype: None,
            language: None,
        },
    }
}

/// The wire rows of a solution table: each bound term in its wire form, `None` for unbound.
pub(super) fn wire_rows(
    rows: Vec<Vec<Option<medulla_rdf::sparql::Binding>>>,
) -> Vec<Vec<Option<medulla_protocol_types_result_contract::support_01::SparqlTerm>>> {
    rows.into_iter()
        .map(|row| {
            row.iter()
                .map(|cell| cell.as_ref().map(wire_term))
                .collect()
        })
        .collect()
}

/// The revision of the wire result shape the result cache stores. It joins the cache key, so
/// an entry written under an earlier shape is never served (MEDULLA-FEDERATED-QUERY-R742.3).
#[cfg(feature = "result-cache")]
const SPARQL_RESULT_SHAPE_REVISION: u32 = 2;

/// Hold a SPARQL result to the shape policies (MEDULLA-FEDERATED-QUERY-R706.12).
///
/// A SPARQL solution's nodes are every graph node bound in it: each bound IRI that names a
/// node of `view`. A solution is filtered, or the request refused, when any of its nodes
/// violates a shape; a solution that binds no node (only literals) is not shape-checked. The
/// witness proofs of the rows that stay are renumbered to their new row. The evaluation is
/// recorded once, answered or refused.
fn apply_sparql_shapes(
    wire: &mut medulla_protocol_types_result_contract::support_01::SparqlResult,
    gate: &SparqlShapeGate,
    view: &GraphView,
) -> Result<(), String> {
    use medulla_exec_incremental::policy_mask::PolicyAuditSink as _;
    let row_nodes: Vec<Vec<String>> = wire
        .rows
        .iter()
        .map(|row| {
            let mut nodes: Vec<String> = row
                .iter()
                .flatten()
                .filter_map(|cell| node_of_cell(view, cell))
                .collect();
            nodes.sort();
            nodes.dedup();
            nodes
        })
        .collect();
    let verdicts =
        medulla_exec_incremental::policy_mask::judge_rows(&gate.policies, view, &row_nodes)?;
    gate.log
        .record(medulla_exec_incremental::policy_mask::PolicyEvaluation {
            policy_digest: medulla_exec_incremental::policy_mask::policy_digest(&gate.policies),
            principal: gate.principal.clone(),
            counts: verdicts.counts,
        });
    if let Some(policy_id) = verdicts.violated_policy {
        return Err(medulla_exec_incremental::policy_mask::violation_refusal(
            &policy_id,
        ));
    }
    // Old row index -> new row index of the rows that stay.
    let mut renumbered: std::collections::HashMap<u64, u64> = std::collections::HashMap::new();
    let mut next = 0_u64;
    for (old, kept) in verdicts.keep.iter().enumerate() {
        if *kept {
            renumbered.insert(old as u64, next);
            next += 1;
        }
    }
    let mut keep = verdicts.keep.iter();
    wire.rows.retain(|_| keep.next().copied().unwrap_or(true));
    wire.proofs
        .retain_mut(|proof| match renumbered.get(&proof.row) {
            Some(new) => {
                proof.row = *new;
                true
            }
            None => false,
        });
    Ok(())
}

/// The graph a query asks, the pack graphs beside it by name, and the kept joined views.
#[cfg(feature = "sparql")]
pub(super) type AskedGraphs = (
    Arc<GraphCore>,
    Vec<(String, Arc<GraphCore>)>,
    Arc<medulla_server_api::joined_views::JoinedViews>,
);

/// Evaluate a SPARQL SELECT against the caller-visible graph snapshot, its default
/// graph unioned with the caller-filtered view of each of the tenant's visible pack
/// graphs in `packs` (MEDULLA-MEDIA-VOCAB-R655). `proj` is the
/// request's LPG→RDF projection: an empty `base_iri` keeps the identity projection; a
/// caller-supplied namespace and convention project the live property graph into
/// that vocabulary.
#[cfg(feature = "sparql")]
pub(super) async fn handle_sparql(
    req_id: u64,
    (core, packs, joined): AskedGraphs,
    request: SparqlQuery,
    shapes: Option<SparqlShapeGate>,
    #[cfg(feature = "security")] caller: &str,
    #[cfg(feature = "security")] rls: &Arc<medulla_isolation::isolation::IsolationLayer>,
    #[cfg(feature = "security")] authority: Option<
        &medulla_server_api_knob_config::carrier::GraphReadAuthority,
    >,
) -> Response {
    let SparqlQuery {
        query,
        proj,
        mode,
        max_solutions,
        graph_media_type,
        dataset,
    } = request;
    // The request graph's runtime-imported ontologies are read the same way as a pack
    // graph: their classes and properties join the default graph, so a served query
    // sees an imported class after its revision and not after its withdrawal
    // (MEDULLA-TYPED-PACKS-R103.6). The composed digest joins the cache key.
    let ontology = match runtime_ontology_view(&core) {
        Ok(ontology) => ontology,
        Err(error) => return Response::err(req_id, format!("SPARQL error: {error}")),
    };
    // Each pack view is taken before the key is built, so the key names the exact
    // pack versions the evaluation reads; a pack write changes the key.
    // Side by side: after a start every connector has a graph of its own to filter.
    let (names, cores): (Vec<String>, Vec<Arc<GraphCore>>) = packs.into_iter().unzip();
    let views = views_of_reader(
        req_id,
        cores,
        #[cfg(feature = "security")]
        caller,
        #[cfg(feature = "security")]
        rls,
        #[cfg(feature = "security")]
        authority,
    );
    let pack_views: Vec<(String, Arc<GraphView>, u64)> = match views.await {
        Ok(views) => names
            .into_iter()
            .zip(views)
            .map(|(name, (view, version))| (name, view, version))
            .collect(),
        Err(response) => return response,
    };
    #[cfg(feature = "result-cache")]
    let cache_key = {
        let mut key = format!(
            "{query}\u{0}{:?}\u{0}{}\u{0}{mode:?}\u{0}{graph_media_type:?}\u{0}shape@{SPARQL_RESULT_SHAPE_REVISION}",
            proj.base_iri, proj.camel_type
        );
        if let Some(usage) = &proj.usage {
            let mut entries: Vec<_> = usage.iter().collect();
            entries.sort();
            key.push_str(&format!("\u{0}usage@{entries:?}"));
        }
        for (name, _, version) in &pack_views {
            key.push_str(&format!("\u{0}{name}@{version}"));
        }
        key.push_str(&format!("\u{0}ontology@{}", ontology.digest));
        key
    };
    let mut pack_views: Vec<Arc<GraphView>> =
        pack_views.into_iter().map(|(_, view, _)| view).collect();
    pack_views.extend(ontology.view);
    #[cfg(feature = "result-cache")]
    let hash = sparql_cache_hash(
        &cache_key,
        #[cfg(feature = "security")]
        &authority.map_or_else(|| rls.read_key(caller), |a| a.view_cache_key()),
    );
    // MEDULLA-FEDERATED-QUERY-R706.12: a request under shape policies is evaluated, so its
    // record is owed and its answer is never cached or served from the cache.
    // MEDULLA-FEDERATED-QUERY-R746.2: a query whose dataset names graphs is never stored in or
    // read from the result cache: the key does not name those graphs' versions.
    #[cfg(feature = "result-cache")]
    if shapes.is_none() && dataset.is_none() {
        if let Some(response) = sparql_cache_hit(&core, req_id, hash) {
            return response;
        }
    }
    #[cfg(feature = "result-cache")]
    let (snap, version) = sparql_snapshot(
        &core,
        #[cfg(feature = "security")]
        caller,
        #[cfg(feature = "security")]
        rls,
        #[cfg(feature = "security")]
        authority,
    );
    #[cfg(not(feature = "result-cache"))]
    let snap = sparql_snapshot_uncached(
        &core,
        #[cfg(feature = "security")]
        caller,
        #[cfg(feature = "security")]
        rls,
        #[cfg(feature = "security")]
        authority,
    );
    // MEDULLA-FEDERATED-QUERY-R746.2: each graph of the dataset is held to the caller's
    // row-level filter before the dataset is built; the default set replaces the request
    // graph's snapshot as the default graph, and the named set becomes the named graphs.
    let (snap, named_views, (resolved, names_default)) = match dataset {
        None => (snap, Vec::new(), (false, false)),
        Some(dataset) => {
            let super::dataset::ResolvedDataset {
                names,
                graphs: filtered,
            } = dataset;
            let view_of = |wanted: &String| {
                filtered
                    .iter()
                    .find(|(name, _)| name == wanted)
                    .map(|(_, view)| Arc::clone(view))
            };
            let names_default = !names.default.is_empty();
            let snap = if !names_default {
                snap
            } else {
                let defaults = names.default.iter().filter_map(&view_of).collect();
                joined.of(defaults)
            };
            let named_views = names
                .named
                .iter()
                .filter_map(|name| view_of(name).map(|view| (name.clone(), view)))
                .collect();
            (snap, named_views, (true, names_default))
        }
    };
    #[cfg(feature = "result-cache")]
    let until_ms = std::iter::once(&snap)
        .chain(&pack_views)
        .filter_map(|view| view.kept_until_ms)
        .min();
    evaluate_sparql(
        req_id,
        std::iter::once(snap).chain(pack_views).collect(),
        joined,
        (query, proj, mode, max_solutions, graph_media_type),
        (named_views, resolved, names_default),
        shapes,
        #[cfg(feature = "result-cache")]
        (core, hash, (version, until_ms)),
    )
    .await
}

/// Run `work` for each item on as many threads as the processor ceiling allows, in the scope of
/// the request, and answer in the order of the items.
fn side_by_side<T: Send, R: Send>(items: Vec<T>, work: impl Fn(T) -> R + Sync) -> Vec<R> {
    use medulla_kernel::lock_recovery::LockRecovery as _;
    let width = medulla_resource::detect_capacity()
        .reserved_cpus()
        .clamp(1, items.len().max(1));
    if width == 1 {
        return items.into_iter().map(work).collect();
    }
    let count = items.len();
    let next = std::sync::Mutex::new(items.into_iter().enumerate());
    let mut done: Vec<(usize, R)> = Vec::with_capacity(count);
    std::thread::scope(|scope| {
        let runs: Vec<_> = (0..width)
            .map(|_| {
                scope.spawn(medulla_semantic_index::unreadable::carry(|| {
                    let mut own = Vec::new();
                    loop {
                        let item = next.lock_or_panic("the items of a request").next();
                        let Some((at, item)) = item else { break own };
                        own.push((at, work(item)));
                    }
                }))
            })
            .collect();
        for run in runs {
            match run.join() {
                Ok(own) => done.extend(own),
                Err(panic) => std::panic::resume_unwind(panic),
            }
        }
    });
    done.sort_unstable_by_key(|(at, _)| *at);
    done.into_iter().map(|(_, result)| result).collect()
}

/// The views of `cores` for this reader, each with its version, made side by side.
pub(super) async fn views_of_reader(
    req_id: u64,
    cores: Vec<Arc<GraphCore>>,
    #[cfg(feature = "security")] caller: &str,
    #[cfg(feature = "security")] rls: &Arc<medulla_isolation::isolation::IsolationLayer>,
    #[cfg(feature = "security")] authority: Option<
        &medulla_server_api_knob_config::carrier::GraphReadAuthority,
    >,
) -> Result<Vec<(Arc<GraphView>, u64)>, Response> {
    #[cfg(feature = "security")]
    let (caller, rls, authority) = (caller.to_string(), Arc::clone(rls), authority.cloned());
    // The tenants the reader reaches come from the request graph, whichever view is first.
    #[cfg(feature = "security")]
    if let Some(authority) = &authority {
        authority.tenant_reach_scopes();
    }
    let read = move || {
        side_by_side(cores, |core| {
            versioned_view(
                &core,
                #[cfg(feature = "security")]
                &caller,
                #[cfg(feature = "security")]
                &rls,
                #[cfg(feature = "security")]
                authority.as_ref(),
            )
        })
    };
    compute_off_lock(req_id, read).await
}

/// The view of `core` for this reader, with the version it was made at or a lower one.
fn versioned_view(
    core: &Arc<GraphCore>,
    #[cfg(feature = "security")] caller: &str,
    #[cfg(feature = "security")] rls: &Arc<medulla_isolation::isolation::IsolationLayer>,
    #[cfg(feature = "security")] authority: Option<
        &medulla_server_api_knob_config::carrier::GraphReadAuthority,
    >,
) -> (Arc<GraphView>, u64) {
    #[cfg(feature = "result-cache")]
    return sparql_snapshot(
        core,
        #[cfg(feature = "security")]
        caller,
        #[cfg(feature = "security")]
        rls,
        #[cfg(feature = "security")]
        authority,
    );
    #[cfg(not(feature = "result-cache"))]
    {
        let version = core.version();
        let view = sparql_snapshot_uncached(
            core,
            #[cfg(feature = "security")]
            caller,
            #[cfg(feature = "security")]
            rls,
            #[cfg(feature = "security")]
            authority,
        );
        (view, version)
    }
}

/// The runtime ontologies of one graph as a readable view, with the composed digest
/// that names exactly which revisions it holds.
struct RuntimeOntology {
    view: Option<Arc<GraphView>>,
    #[cfg_attr(not(feature = "result-cache"), allow(dead_code))]
    digest: String,
}

/// The view of every `SchemaSourceOrigin::Ontology` source composed into `core`'s GraphSchema:
/// the active revision's ontology Turtle lowered to graph rows with the same lowering a bulk RDF
/// load uses. Attached packs stay out, since each has a graph of its own, and of the core
/// vocabulary the evaluator adds the tree of classes and properties alone
/// (MEDULLA-FEDERATED-QUERY-R767). The view stands for the composed digest, so it never outlives
/// a revision or a withdrawal; the last ones are kept, because a joined view stands for the very
/// views it was made from (MEDULLA-FEDERATED-QUERY-R768.1).
fn runtime_ontology_view(core: &GraphCore) -> Result<RuntimeOntology, String> {
    use medulla_graph_schema_sources::SchemaSourceOrigin;
    use medulla_kernel::lock_recovery::LockRecovery as _;
    const KEPT: usize = 16;
    static VIEWS: std::sync::Mutex<Vec<(String, Arc<GraphView>)>> =
        std::sync::Mutex::new(Vec::new());
    let sources = core.schema_sources();
    let digest = sources.composed_digest().to_hex();
    let documents: Vec<(&str, &str)> = sources
        .all()
        .filter(|(_, source)| matches!(source.origin, SchemaSourceOrigin::Ontology { .. }))
        .filter_map(|(id, source)| Some((id, source.ontology_ttl.as_deref()?)))
        .collect();
    if documents.is_empty() {
        return Ok(RuntimeOntology { view: None, digest });
    }
    let mut views = VIEWS.lock_or_panic("runtime ontology views");
    let kept = match views.iter().position(|(of, _)| *of == digest) {
        Some(at) => views.remove(at).1,
        None => {
            let mut triples = Vec::new();
            for (id, document) in documents {
                let parsed = medulla_rdf::mapping::parse_turtle(document)
                    .map_err(|error| format!("ontology source '{id}': {error}"))?;
                triples.extend(parsed);
            }
            let scratch = GraphCore::new();
            let mut iris = medulla_rdf::mapping::IriStore::default();
            medulla_rdf::mapping::load_triples(&scratch, &mut iris, "runtime-ontology", triples)?;
            Arc::new(scratch.analysis_snapshot())
        }
    };
    if views.len() >= KEPT {
        views.remove(0);
    }
    views.push((digest.clone(), Arc::clone(&kept)));
    Ok(RuntimeOntology {
        view: Some(kept),
        digest,
    })
}

#[cfg(feature = "result-cache")]
fn sparql_cache_hash(cache_key: &str, #[cfg(feature = "security")] reader: &str) -> u128 {
    #[cfg(feature = "security")]
    {
        let kind = format!("rls:{reader}:sparql");
        medulla_query_cache::result_cache::ResultCache::hash_query(&kind, cache_key.as_bytes())
    }
    #[cfg(not(feature = "security"))]
    medulla_query_cache::result_cache::ResultCache::hash_query("sparql", cache_key.as_bytes())
}

/// Whether the query calls a function that answers anew each time (`NOW`, `RAND`, `UUID`,
/// `STRUUID`, `BNODE`), so its answer is not kept. A name in a literal counts too, which costs
/// only the keeping.
#[cfg(feature = "result-cache")]
fn asks_clock_or_chance(query: &str) -> bool {
    let calls: String = query
        .chars()
        .filter(|c| !c.is_whitespace())
        .map(|c| c.to_ascii_uppercase())
        .collect();
    ["NOW(", "RAND(", "UUID(", "BNODE("]
        .iter()
        .any(|call| calls.contains(call))
}

#[cfg(feature = "result-cache")]
fn sparql_cache_hit(core: &GraphCore, req_id: u64, hash: u128) -> Option<Response> {
    core.result_cache().get(hash, core.version()).map(|bytes| {
        Response::ok(
            req_id,
            ResultPayload::of_cache_hit::<
                medulla_protocol_types_result_contract::result_contract::reasoning::Sparql,
            >(bytes),
        )
    })
}

/// Acquire the snapshot used by the result-cache path. The whole-result probe is
/// performed by [`sparql_cache_hit`] before this per-actor filtered-view probe.
#[cfg(feature = "result-cache")]
fn sparql_snapshot(
    core: &Arc<GraphCore>,
    #[cfg(feature = "security")] caller: &str,
    #[cfg(feature = "security")] rls: &Arc<medulla_isolation::isolation::IsolationLayer>,
    #[cfg(feature = "security")] authority: Option<
        &medulla_server_api_knob_config::carrier::GraphReadAuthority,
    >,
) -> (Arc<GraphView>, u64) {
    #[cfg(feature = "security")]
    {
        let probe_version = core.version();
        let reader = read_view_key(rls, authority, caller);
        match core.cached_filtered_view(&reader, probe_version) {
            Some(cached) => (cached, probe_version),
            None => {
                let generation = core.filtered_view_cache_generation();
                let (mut snap, built_version) = core.analysis_snapshot_versioned();
                rls_filter(rls, authority, caller, &mut snap);
                let snap = Arc::new(snap);
                core.put_cached_filtered_view(reader, built_version, generation, snap.clone());
                (snap, built_version)
            }
        }
    }
    #[cfg(not(feature = "security"))]
    core.analysis_snapshot_versioned()
}

/// Acquire a filtered snapshot when the result cache is not compiled.
#[cfg(not(feature = "result-cache"))]
fn sparql_snapshot_uncached(
    core: &Arc<GraphCore>,
    #[cfg(feature = "security")] caller: &str,
    #[cfg(feature = "security")] rls: &Arc<medulla_isolation::isolation::IsolationLayer>,
    #[cfg(feature = "security")] authority: Option<
        &medulla_server_api_knob_config::carrier::GraphReadAuthority,
    >,
) -> Arc<GraphView> {
    #[cfg(feature = "security")]
    {
        let probe_version = core.version();
        let reader = read_view_key(rls, authority, caller);
        return match core.cached_filtered_view(&reader, probe_version) {
            Some(cached) => cached,
            None => {
                let generation = core.filtered_view_cache_generation();
                let mut snap = core.analysis_snapshot();
                rls_filter(rls, authority, caller, &mut snap);
                let snap = Arc::new(snap);
                core.put_cached_filtered_view(reader, probe_version, generation, snap.clone());
                snap
            }
        };
    }
    #[cfg(not(feature = "security"))]
    Arc::new(core.analysis_snapshot())
}

async fn evaluate_sparql(
    req_id: u64,
    parts: Vec<Arc<GraphView>>,
    joined: Arc<medulla_server_api::joined_views::JoinedViews>,
    (query, proj, mode, max_solutions, graph_media_type): (
        String,
        medulla_rdf::sparql::Projection,
        SparqlProofMode,
        usize,
        Option<&'static str>,
    ),
    (named_views, resolved, names_default): (Vec<(String, Arc<GraphView>)>, bool, bool),
    shapes: Option<SparqlShapeGate>,
    #[cfg(feature = "result-cache")] (core, hash, (version, until_ms)): (
        Arc<GraphCore>,
        u128,
        (u64, Option<u64>),
    ),
) -> Response {
    #[cfg(feature = "result-cache")]
    let not_kept = shapes.is_some() || resolved || asks_clock_or_chance(&query);
    match compute_off_lock(req_id, move || {
        let whole = joined.of(parts);
        let view = &*whole;
        let named: Vec<(String, &GraphView)> = named_views
            .iter()
            .map(|(name, view)| (name.clone(), &**view))
            .collect();
        let dataset = if resolved {
            let dataset = medulla_rdf::sparql::Dataset::resolved(view, named);
            if names_default {
                dataset
            } else {
                dataset.with_core_tree()
            }
        } else {
            medulla_rdf::sparql::Dataset::new(view, named)
        }
        .within(medulla_server_api_knob_config::knob_config::knobs().sparql_read_max_bytes);
        let mut wire = run_sparql(
            &dataset,
            &query,
            &proj,
            mode,
            (max_solutions, graph_media_type),
        )
        .map_err(|msg| unparsed_query_refusal(&query).unwrap_or(msg))?;
        if let Some(gate) = &shapes {
            // MEDULLA-FEDERATED-QUERY-R746.3: the shape policies judge a row against the
            // merged view of the default graph and every named graph, so a row that came
            // from any graph of the dataset is held to them.
            if named_views.is_empty() {
                apply_sparql_shapes(&mut wire, gate, view)?;
            } else {
                let everything = medulla_rdf::sparql::merge_views(
                    std::iter::once(view).chain(named_views.iter().map(|(_, view)| &**view)),
                );
                apply_sparql_shapes(&mut wire, gate, &everything)?;
            }
        }
        Ok::<_, String>(wire)
    })
    .await
    {
        Ok(Ok(wire)) => {
            match ResultPayload::of_ref::<
                medulla_protocol_types_result_contract::result_contract::reasoning::Sparql,
            >(&wire)
            {
                Ok(payload) => {
                    #[cfg(feature = "result-cache")]
                    if !not_kept {
                        medulla_query_cache::result_cache::cache_result(
                            core.result_cache(),
                            hash,
                            version,
                            until_ms,
                            &payload,
                        );
                    }
                    Response::ok(req_id, payload)
                }
                Err(error) => Response::err(req_id, error),
            }
        }
        Ok(Err(msg)) => Response::err(req_id, sparql_refusal(msg)),
        Err(resp) => resp,
    }
}

/// The refusal of a query text that does not parse: the caller's argument, with the parser's
/// position (MEDULLA-IDENTITY-R779). `None` for a text that parses.
pub(super) fn unparsed_query_refusal(query: &str) -> Option<String> {
    medulla_rdf::sparql::parse_query(query)
        .err()
        .map(|error| format!("INVALID_ARGUMENT: SPARQL error: {error}"))
}

/// A coded refusal raised inside evaluation (`CODE: detail`, e.g. the GeoSPARQL
/// `GEO_LITERAL_INVALID`) keeps its registered code on the wire; any other evaluation
/// error is a SPARQL error (MEDULLA-FEDERATED-QUERY-R709.4).
fn sparql_refusal(msg: String) -> String {
    let coded = msg.split_once(": ").is_some_and(|(code, _)| {
        medulla_protocol_types_result_contract::error_registry::declared_error_code(code)
    });
    if coded {
        msg
    } else {
        format!("SPARQL error: {msg}")
    }
}

/// The graph of a `CONSTRUCT` or `DESCRIBE` outcome serialized in `media_type`; `None` for any
/// other outcome or when no media type was asked for.
fn graph_body_of(
    outcome: &medulla_rdf::sparql::QueryOutcome,
    media_type: Option<&'static str>,
) -> Result<Option<String>, String> {
    match (outcome, media_type) {
        (medulla_rdf::sparql::QueryOutcome::Graph(triples), Some(media_type)) => {
            medulla_rdf::graph_media::serialize_graph(media_type, triples).map(Some)
        }
        _ => Ok(None),
    }
}

/// Evaluate `query` and project it to the wire table, with a witness proof per row
/// when `mode` asks for one. A `CONSTRUCT` or `DESCRIBE` answer also carries its graph
/// serialized in `graph_media_type` when the request named one (MEDULLA-FEDERATED-QUERY-R740.2).
fn run_sparql(
    ds: &medulla_rdf::sparql::Dataset,
    query: &str,
    proj: &medulla_rdf::sparql::Projection,
    mode: SparqlProofMode,
    (max_solutions, graph_media_type): (usize, Option<&'static str>),
) -> Result<medulla_protocol_types_result_contract::support_01::SparqlResult, String> {
    let (table, proofs, graph_body) = match mode {
        SparqlProofMode::Rows => {
            let outcome = medulla_rdf::sparql::execute(ds, query, proj, None)?;
            let body = graph_body_of(&outcome, graph_media_type)?;
            (outcome.into_table(), Vec::new(), body)
        }
        SparqlProofMode::RowsWithProofs => {
            let (table, proofs) = medulla_rdf::sparql::execute_explained(ds, query, proj)?;
            let body = match graph_media_type {
                Some(_) => graph_body_of(
                    &medulla_rdf::sparql::execute(ds, query, proj, None)?,
                    graph_media_type,
                )?,
                None => None,
            };
            (table, proofs, body)
        }
    };
    let (vars, rows) = table.to_rows();
    // MEDULLA-FEDERATED-QUERY-R731: the interactive meter is the solution count before
    // projection; past the bound the query refuses and names the remedy.
    medulla_exec_incremental::budget::Budget {
        max_interactive_nodes: Some(max_solutions),
        ..medulla_exec_incremental::budget::Budget::default()
    }
    .check_interactive(rows.len())?;
    // EXPLAIN names each spatial function the query calls and whether a spatial index
    // served it (MEDULLA-FEDERATED-QUERY-R709.5).
    let spatial = match mode {
        SparqlProofMode::Rows => Vec::new(),
        SparqlProofMode::RowsWithProofs => medulla_rdf::sparql::spatial_functions(query),
    };
    Ok(
        medulla_protocol_types_result_contract::support_01::SparqlResult {
            vars,
            rows: wire_rows(rows),
            proofs,
            spatial,
            graph_body,
        },
    )
}

/// The caller's row filter at the one chokepoint: the verified read authority's projection
/// (row rules plus tenant scope) when one exists, the isolation layer alone otherwise.
#[cfg(feature = "security")]
pub(super) fn rls_filter(
    rls: &Arc<medulla_isolation::isolation::IsolationLayer>,
    authority: Option<&medulla_server_api_knob_config::carrier::GraphReadAuthority>,
    caller: &str,
    view: &mut GraphView,
) {
    medulla_server_api_knob_config::row_sight::narrow_view(authority, rls, caller, view);
}

/// The filtered-view cache key: actor with its rights plus tenant scope, so two tenants never
/// share a view and no view outlives the rights it was built with.
#[cfg(feature = "security")]
pub(super) fn read_view_key(
    rls: &medulla_isolation::isolation::IsolationLayer,
    authority: Option<&medulla_server_api_knob_config::carrier::GraphReadAuthority>,
    caller: &str,
) -> String {
    authority.map_or_else(|| rls.read_key(caller), |a| a.view_cache_key())
}
