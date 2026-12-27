use std::sync::Arc;

use tokio::sync::RwLock;

use medulla_graph_core::graph::GraphCore;
use medulla_persistence_catalog_ledgers::connector_pack::ConnectorPackCatalogExt;
use medulla_protocol_types::protocol::Method;
use medulla_protocol_types_result_contract::support_04::Response;
use medulla_server_api::api::reentry::TryHandleContext;
use medulla_server_api::state::ServerState;
use medulla_server_api_knob_config::carrier::GraphReadAuthority;

/// Route the native RDF family while keeping each protocol surface in its own
/// cohesive handler. An unmatched method is returned for the next dispatcher.
pub async fn try_handle(
    state: &Arc<RwLock<ServerState>>,
    ctx: TryHandleContext<'_>,
    core: Arc<GraphCore>,
    method: Method,
    #[cfg(feature = "security")] rls: &Arc<medulla_isolation::isolation::IsolationLayer>,
) -> Result<Response, Method> {
    let TryHandleContext {
        req_id,
        graph_name,
        read_authority,
        caller,
    } = ctx;

    // MEDULLA-CQ-XSRC-R008.4: plans over the graph's authority rows; writes nothing.
    if let Method::CrossSourceQuestion { question } = &method {
        return Ok(crate::cross_source_question::handle(
            req_id,
            &core,
            read_authority,
            question,
        ));
    }
    // MEDULLA-LEAN-JUSTIFICATION-R002/R003: machine-check one claim through
    // the engine's one justification source; a pure read, writes nothing.
    #[cfg(feature = "epistemic")]
    if let Method::JustifyClaim {
        claim_id,
        content,
        generation,
    } = &method
    {
        return Ok(crate::rdf::justification::handle_justify_claim(
            req_id,
            claim_id,
            content,
            generation.as_deref(),
            &core,
        ));
    }
    // MEDULLA-CQ-XSRC-R011: the caller's own foreign catalog and the graph's rows; writes nothing.
    #[cfg(feature = "federation")]
    if let Method::SupplyChainImpact { roots, contracts } = &method {
        return Ok(crate::supply_chain_impact::handle(
            req_id,
            state,
            &core,
            read_authority,
            roots,
            contracts,
        )
        .await);
    }
    if let Some(response) =
        try_handle_rdf(state, req_id, graph_name, read_authority, &core, &method).await
    {
        return Ok(response);
    }
    #[cfg(feature = "sparql")]
    if let Some(response) = try_handle_sparql(
        state,
        req_id,
        (graph_name, read_authority),
        core.clone(),
        &method,
        #[cfg(feature = "security")]
        caller,
        #[cfg(feature = "security")]
        rls,
    )
    .await
    {
        return Ok(response);
    }
    #[cfg(feature = "owl")]
    if let Some(response) =
        try_handle_owl(state, req_id, read_authority, core.clone(), &method).await
    {
        return Ok(response);
    }
    #[cfg(feature = "obda")]
    if let Some(response) = try_handle_obda(state, req_id, read_authority, &method).await {
        return Ok(response);
    }
    if let Some(response) = try_handle_rules(
        req_id,
        &core,
        &method,
        #[cfg(feature = "security")]
        caller,
        #[cfg(feature = "security")]
        rls,
        #[cfg(feature = "security")]
        read_authority,
    )
    .await
    {
        return Ok(response);
    }
    #[cfg(any(feature = "shacl", feature = "shex"))]
    if let Some(response) = try_handle_validation(
        #[cfg(feature = "shacl")]
        state,
        req_id,
        graph_name,
        read_authority,
        &core,
        &method,
    )
    .await
    {
        return Ok(response);
    }
    Err(method)
}

async fn try_handle_rdf(
    state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    graph_name: &str,
    read_authority: Option<&GraphReadAuthority>,
    core: &Arc<GraphCore>,
    method: &Method,
) -> Option<Response> {
    match method {
        Method::AddTriples {
            turtle,
            ntriples,
            nquads,
            trig,
            replace_named,
        } => {
            #[cfg(feature = "shacl")]
            let entailments =
                match medulla_server_api::icv_guard::resolve_entailments(state, core, graph_name)
                    .await
                {
                    Ok(entailments) => entailments,
                    Err(error) => return Some(Response::err(req_id, error)),
                };
            Some(
                super::triples::handle_add_triples(
                    req_id,
                    graph_name,
                    core,
                    read_authority,
                    &super::triples::AddTriplesBodies {
                        turtle,
                        ntriples,
                        nquads,
                        trig,
                        replace_named: *replace_named,
                    },
                    #[cfg(feature = "shacl")]
                    entailments,
                )
                .await,
            )
        }
        Method::GetRdf => {
            let authority =
                read_authority.expect("GetRdf must carry the universal served-read authority");
            let projected = authority.project_core(core);
            Some(super::triples::handle_get_rdf(req_id, graph_name, &projected).await)
        }
        Method::RemoveTriples { turtle, ntriples } => {
            #[cfg(feature = "shacl")]
            let entailments =
                match medulla_server_api::icv_guard::resolve_entailments(state, core, graph_name)
                    .await
                {
                    Ok(entailments) => entailments,
                    Err(error) => return Some(Response::err(req_id, error)),
                };
            Some(
                super::triples::handle_remove_triples(
                    #[cfg(feature = "shacl")]
                    state,
                    req_id,
                    graph_name,
                    core,
                    turtle.clone(),
                    ntriples.clone(),
                    #[cfg(feature = "shacl")]
                    entailments,
                )
                .await,
            )
        }
        Method::DropNamedGraph => {
            #[cfg(feature = "shacl")]
            let entailments =
                match medulla_server_api::icv_guard::resolve_entailments(state, core, graph_name)
                    .await
                {
                    Ok(entailments) => entailments,
                    Err(error) => return Some(Response::err(req_id, error)),
                };
            Some(
                super::triples::handle_drop_named_graph(
                    req_id,
                    graph_name,
                    core,
                    #[cfg(feature = "shacl")]
                    entailments,
                )
                .await,
            )
        }
        _ => None,
    }
}

#[cfg(feature = "sparql")]
async fn try_handle_sparql(
    state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    (graph_name, read_authority): (&str, Option<&GraphReadAuthority>),
    core: Arc<GraphCore>,
    method: &Method,
    #[cfg(feature = "security")] caller: &str,
    #[cfg(feature = "security")] rls: &Arc<medulla_isolation::isolation::IsolationLayer>,
) -> Option<Response> {
    match method {
        Method::Sparql {
            query,
            base_iri,
            type_convention,
            explain,
            requires_packs,
            latency_class,
            graph_media_type,
            default_graph_uris,
            named_graph_uris,
            graph,
        } => {
            // MEDULLA-FEDERATED-QUERY-R731: an analytical query is submitted as a durable job
            // before it reaches this handler; one that arrives here is never run unbounded.
            if !latency_class.is_interactive() {
                return Some(Response::err(
                    req_id,
                    "INVALID_ARGUMENT: an analytical query is submitted as a job, not run as a read",
                ));
            }
            // MEDULLA-FEDERATED-QUERY-R740.5: a read that names a graph addresses that one
            // named graph; an empty, over-long or control-carrying name refuses
            // INVALID_ARGUMENT before anything is planned.
            let graph_target: Option<&str> = match graph.as_deref() {
                None => None,
                Some(name) => {
                    if name.is_empty() {
                        return Some(Response::err(
                            req_id,
                            "INVALID_ARGUMENT: the graph name is empty",
                        ));
                    }
                    if name.len() > 2048 {
                        return Some(Response::err(
                            req_id,
                            "INVALID_ARGUMENT: the graph name is longer than 2048 bytes",
                        ));
                    }
                    if name.chars().any(char::is_control) {
                        return Some(Response::err(
                            req_id,
                            "INVALID_ARGUMENT: the graph name holds a control character",
                        ));
                    }
                    Some(name)
                }
            };
            // MEDULLA-FEDERATED-QUERY-R740.2: a graph media type outside the six refuses before
            // the query runs.
            let graph_media_type = match graph_media_type.as_deref() {
                None => None,
                Some(requested) => match medulla_rdf::graph_media::graph_media_type(requested) {
                    Some(media_type) => Some(media_type),
                    None => {
                        return Some(Response::err(
                            req_id,
                            format!(
                                "{}: `{requested}` is not one of the six RDF media types",
                                medulla_types_contract::contract::ServerErrorCode::RdfMediaTypeUnsupported
                                    .as_str()
                            ),
                        ))
                    }
                },
            };
            // MEDULLA-CQ-CONN-R084.7: a question that names the packs it reads abstains by
            // name when the caller's tenant has not imported one, before any query runs.
            match missing_required_pack(state, read_authority, requires_packs).await {
                Err(error) => return Some(Response::err(req_id, error)),
                Ok(Some(missing)) => {
                    return Some(Response::err(
                        req_id,
                        format!(
                            "{}: connector pack `{missing}` is not imported for this tenant",
                            medulla_types_contract::contract::ServerErrorCode::PackNotImported
                                .as_str()
                        ),
                    ))
                }
                Ok(None) => {}
            }
            // MEDULLA-FEDERATED-QUERY-R746.2: the graphs the request names are checked against
            // the caller's access and read at one registry state, or the query is refused.
            // MEDULLA-FEDERATED-QUERY-R740.5: a named `graph` leads the default set — it is
            // read as the default graph of the query in place of the request graph, with the
            // caller's read check and the row-level filters of that row.
            #[cfg(feature = "security")]
            let dataset_caller: &str = caller;
            #[cfg(not(feature = "security"))]
            let dataset_caller: &str = "";
            let dataset_graphs: Vec<String> = match graph_target {
                Some(name) => std::iter::once(name.to_string())
                    .chain(default_graph_uris.iter().cloned())
                    .collect(),
                None => default_graph_uris.clone(),
            };
            let reader = super::stored_source::Reader {
                #[cfg(feature = "security")]
                caller: caller.to_string(),
                #[cfg(feature = "security")]
                rls: Arc::clone(rls),
                #[cfg(feature = "security")]
                authority: read_authority.cloned(),
            };
            let persistence = state.read().await.persistence.clone();
            let graphs = |graphs| {
                let (store, reader) = (persistence.clone(), &reader);
                async move {
                    let budget =
                        medulla_server_api_knob_config::knob_config::sparql_read_max_bytes();
                    super::stored_source::Choice::new(budget, store, *explain)
                        .of(req_id, graphs, reader)
                        .await
                        .map_err(|refused| {
                            refused.refusal_text().unwrap_or_else(|| {
                                "the graphs of the dataset were not read".to_string()
                            })
                        })
                }
            };
            let dataset = match super::dataset::resolve_dataset(
                state,
                dataset_caller,
                &super::dataset::DatasetUris {
                    tenant: read_authority
                        .and_then(GraphReadAuthority::carrier)
                        .map_or("", |carrier| carrier.log_owner().0),
                    default: &dataset_graphs,
                    named: named_graph_uris,
                },
                query,
                graphs,
            )
            .await
            {
                Ok(dataset) => dataset,
                Err(error) => return Some(Response::err(req_id, error)),
            };
            Some(
                match visible_pack_graphs(state, graph_name, read_authority).await {
                    Err(error) => Response::err(req_id, error),
                    Ok(packs) => {
                        // The caller's tenant policy set is loaded by the R706.7
                        // loader from the tenant graph's unfiltered snapshot; a
                        // malformed record refuses the read. The tenant is the
                        // verified carrier's scope (MEDULLA-FEDERATED-QUERY-R078.3),
                        // the spelling the stored records carry, with the graph name
                        // as the carrier-less fallback.
                        let policy_tenant = read_authority
                            .and_then(GraphReadAuthority::carrier)
                            .map_or_else(
                                || graph_name.to_owned(),
                                |carrier| carrier.tenant_scope().to_owned(),
                            );
                        let policies = match medulla_exec_incremental::policy_doors::stored_policies(
                            &core,
                            &policy_tenant,
                        ) {
                            Ok(set) => set.unwrap_or_default(),
                            Err(error) => return Some(Response::err(req_id, error.to_string())),
                        };
                        #[cfg(feature = "security")]
                        let principal =
                            medulla_exec_incremental::policy_mask::PrincipalRef::from(caller);
                        #[cfg(not(feature = "security"))]
                        let principal =
                            medulla_exec_incremental::policy_mask::PrincipalRef::from("");
                        // MEDULLA-FEDERATED-QUERY-R706.13: a variable can hold a masked value or a
                        // row outside of a row filter under any name, so neither goes on.
                        if let Err(refusal) = policies.check_sparql(principal.0, *explain) {
                            return Some(Response::err(req_id, refusal));
                        }
                        // MEDULLA-TYPED-PACKS-R108.16: a query that ranks assets reads the
                        // one usage store, so the prior reflects the caller's own counts.
                        let mut projection =
                            medulla_rdf::sparql::Projection::from_wire(base_iri, type_convention);
                        if medulla_catalog_source_types::catalog_relevance::ranks_assets(query) {
                            projection.usage = medulla_server_api::catalog_usage::load_reads_index(
                                state,
                                graph_name,
                                read_authority.and_then(|authority| authority.carrier()),
                            )
                            .await;
                        }
                        // MEDULLA-FEDERATED-QUERY-R706.12: a tenant that holds shape
                        // policies has the result of its SPARQL read held to them like a UQL
                        // result.
                        #[cfg(feature = "security")]
                        let shape_principal = caller.to_string();
                        #[cfg(not(feature = "security"))]
                        let shape_principal = String::new();
                        let gate = policies
                            .has_shapes()
                            .then(|| super::sparql::SparqlShapeGate {
                                policies: policies.clone(),
                                principal: shape_principal,
                                log: Arc::new(
                                    medulla_exec_incremental::policy_mask::PolicyEvaluationLog::default(),
                                ),
                            });
                        let evaluations = gate.as_ref().map(|gate| Arc::clone(&gate.log));
                        let joined = Arc::clone(&state.read().await.joined_views);
                        let response = super::sparql::handle_sparql(
                            req_id,
                            (graph_name, core, packs, joined),
                            persistence,
                            super::sparql::SparqlQuery {
                                query: query.clone(),
                                proj: projection,
                                mode: super::sparql::SparqlProofMode::of(*explain),
                                // MEDULLA-FEDERATED-QUERY-R731: the interactive node budget.
                                max_solutions: usize::try_from(
                                    medulla_server_api_knob_config::knob_config::knobs()
                                        .query_interactive_node_budget,
                                )
                                .unwrap_or(usize::MAX),
                                graph_media_type,
                                dataset,
                            },
                            gate,
                            &reader,
                        )
                        .await;
                        // A right that was taken away during the read counts: the answer was
                        // judged by the rights the request began with.
                        #[cfg(feature = "security")]
                        let response = {
                            let now = state.read().await.isolation.read_key(caller);
                            if now == rls.read_key(caller) {
                                response
                            } else {
                                Response::err(req_id, super::stored_source::unavailable())
                            }
                        };
                        // MEDULLA-FEDERATED-QUERY-R706.11: one record per evaluation,
                        // answered or refused.
                        #[cfg(all(feature = "security", feature = "redb"))]
                        if let Some(evaluations) = evaluations {
                            let persistence = state.read().await.persistence.clone();
                            let reader = medulla_server_api_knob_config::read_scope::ReadCaller::from_authority(
                                read_authority,
                                graph_name,
                            );
                            for evaluation in evaluations.take() {
                                if let Err(code) = crate::policy_audit::append_policy_evaluation(
                                    persistence.clone(),
                                    &reader,
                                    graph_name,
                                    req_id,
                                    &evaluation,
                                ) {
                                    return Some(Response::err(req_id, code.as_str()));
                                }
                            }
                        }
                        #[cfg(not(all(feature = "security", feature = "redb")))]
                        let _ = evaluations;
                        response
                    }
                },
            )
        }
        _ => None,
    }
}

/// The first connector id of `required` whose pack the caller's verified tenant has
/// not imported (MEDULLA-CQ-CONN-R084.7). A caller without verified tenant authority,
/// or a deployment without a persistence directory, has imported none, so the first
/// required id is the one missing; an empty `required` is never missing.
#[cfg(feature = "sparql")]
async fn missing_required_pack(
    state: &Arc<RwLock<ServerState>>,
    read_authority: Option<&GraphReadAuthority>,
    required: &[String],
) -> Result<Option<String>, String> {
    if required.is_empty() {
        return Ok(None);
    }
    #[cfg(feature = "redb")]
    {
        let Some(carrier) = read_authority.and_then(GraphReadAuthority::carrier) else {
            return Ok(required.first().cloned());
        };
        let tenant = carrier.log_owner().0;
        let state = state.read().await;
        let Some(persist_dir) = state.persist_dir.as_deref() else {
            return Ok(required.first().cloned());
        };
        medulla_persistence_records::agent_library::open_shared_agent_library(
            &state.agent_library_open,
            persist_dir,
        )
        .and_then(|store| {
            let sight = state.isolation.pack_sight(carrier.agent_id());
            store.first_missing_visible_pack(tenant, required, &|graph| sight.reads(graph))
        })
    }
    #[cfg(not(feature = "redb"))]
    {
        let _ = (state, read_authority);
        Ok(required.first().cloned())
    }
}

/// The resident pack graphs of the caller's verified tenant, which the served
/// SPARQL default graph unions (MEDULLA-MEDIA-VOCAB-R655): a connector pack's
/// ontology individuals live in its own `pack__<digest>` graph, so a query on any
/// other graph sees them only through this union. A caller without verified
/// tenant authority, or a deployment without a persistence directory, sees none;
/// an Agent Library that cannot be read refuses the query.
#[cfg(feature = "sparql")]
async fn visible_pack_graphs(
    state: &Arc<RwLock<ServerState>>,
    graph_name: &str,
    read_authority: Option<&GraphReadAuthority>,
) -> Result<Vec<(String, Arc<GraphCore>)>, String> {
    #[cfg(feature = "redb")]
    {
        let Some(carrier) = read_authority.and_then(GraphReadAuthority::carrier) else {
            return Ok(Vec::new());
        };
        let tenant = carrier.log_owner().0;
        let packs = {
            let state = state.read().await;
            let Some(persist_dir) = state.persist_dir.as_deref() else {
                return Ok(Vec::new());
            };
            medulla_persistence_records::agent_library::open_shared_agent_library(
                &state.agent_library_open,
                persist_dir,
            )
            .and_then(|store| store.visible_connector_pack_graphs(tenant))?
        };
        // The head table names the pack graphs; a graph that is cold (after a restart none
        // is resident) opens on this first query rather than being skipped.
        let open = medulla_server_api::api::reentry::open_pack_graphs(
            state,
            (carrier.agent_id(), tenant),
            packs.without(graph_name),
        )
        .await?;
        Ok(open
            .into_iter()
            .map(|pack| (pack.graph, pack.core))
            .collect())
    }
    #[cfg(not(feature = "redb"))]
    {
        let _ = (state, graph_name, read_authority);
        Ok(Vec::new())
    }
}

#[cfg(feature = "owl")]
async fn try_handle_owl(
    state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    read_authority: Option<&GraphReadAuthority>,
    core: Arc<GraphCore>,
    method: &Method,
) -> Option<Response> {
    match method {
        Method::OwlReason {
            ontology,
            target_class,
            class_base,
            min_confidence,
        } => {
            let authority =
                read_authority.expect("OwlReason must carry the universal served-read authority");
            let projected = authority.project_core(&core);
            let reasoner = state.read().await.reasoner.clone();
            Some(
                super::reasoning::handle_owl_reason(
                    req_id,
                    reasoner,
                    &projected,
                    ontology.clone(),
                    target_class.clone(),
                    class_base.clone(),
                    *min_confidence,
                )
                .await,
            )
        }
        Method::OwlExplain { ontology, sub, sup } => {
            let authority =
                read_authority.expect("OwlExplain must carry the universal served-read authority");
            let projected = authority.project_core(&core);
            Some(
                super::reasoning::handle_owl_explain(
                    req_id,
                    &projected,
                    ontology.clone(),
                    sub.clone(),
                    sup.clone(),
                )
                .await,
            )
        }
        _ => None,
    }
}

#[cfg(feature = "obda")]
async fn try_handle_obda(
    state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    read_authority: Option<&GraphReadAuthority>,
    method: &Method,
) -> Option<Response> {
    let Method::SparqlVirtual {
        query,
        mapping,
        tables,
        external_sources,
    } = method
    else {
        return None;
    };
    let authority = read_authority
        .and_then(GraphReadAuthority::carrier)
        .expect("SparqlVirtual must carry verified tenant authority");
    // MEDULLA-UNIFIED-DATA-PLANE-R942: an external source here is an address the caller wrote.
    #[cfg(feature = "federation")]
    if let Err(refused) = medulla_server_ops::api::query_txn::inline_source::require(
        Some(authority),
        !external_sources.is_empty(),
    ) {
        return Some(Response::err(req_id, refused));
    }
    let (persist_dir, federation_allow) = {
        let current = state.read().await;
        (
            current.persist_dir.clone(),
            current.federation_allow.clone(),
        )
    };
    let persist_dir = match persist_dir {
        Some(dir) => std::path::PathBuf::from(dir),
        None => {
            return Some(Response::err(
                req_id,
                "owner-scoped SQL catalog requires the configured persistence directory"
                    .to_string(),
            ));
        }
    };
    Some(
        super::obda::handle_sparql_virtual(
            req_id,
            super::obda::SparqlVirtualRequest {
                authority: authority.clone(),
                persist_dir,
                query: query.clone(),
                mapping: mapping.clone(),
                tables: tables.clone(),
                external_sources: external_sources.clone(),
                allow: federation_allow,
            },
        )
        .await,
    )
}

async fn try_handle_rules(
    req_id: u64,
    core: &Arc<GraphCore>,
    method: &Method,
    #[cfg(feature = "security")] caller: &str,
    #[cfg(feature = "security")] rls: &Arc<medulla_isolation::isolation::IsolationLayer>,
    #[cfg(feature = "security")] authority: Option<&GraphReadAuthority>,
) -> Option<Response> {
    let Method::RunRules {
        ontology_ttl,
        rules,
        query_predicate,
        min_confidence,
        derived_only,
        explain,
        max_steps,
    } = method
    else {
        return None;
    };
    Some(
        super::reasoning::handle_run_rules(super::reasoning::RunRulesRequest {
            req_id,
            core,
            ontology_ttl: ontology_ttl.clone(),
            rules: rules.clone(),
            query_predicate: query_predicate.clone(),
            min_confidence: *min_confidence,
            derived_only: *derived_only,
            explain: *explain,
            max_steps: *max_steps,
            #[cfg(feature = "security")]
            caller,
            #[cfg(feature = "security")]
            rls,
            #[cfg(feature = "security")]
            authority,
        })
        .await,
    )
}

#[cfg(any(feature = "shacl", feature = "shex"))]
async fn try_handle_validation(
    #[cfg(feature = "shacl")] state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    graph_name: &str,
    read_authority: Option<&GraphReadAuthority>,
    core: &Arc<GraphCore>,
    method: &Method,
) -> Option<Response> {
    match method {
        #[cfg(feature = "shacl")]
        Method::ShaclValidate {
            shapes,
            data_graph,
            data_triples,
            data_graph_name,
            shapes_graph_name,
        } => {
            let authority = read_authority
                .expect("ShaclValidate must carry the universal served-read authority");
            if let Err(error) = super::validation::check_sources(
                shapes.as_deref(),
                shapes_graph_name.as_deref(),
                &super::validation::ShaclSourceFlags {
                    turtle: !data_graph.trim().is_empty(),
                    triples: data_triples.is_some(),
                    stored: data_graph_name.is_some(),
                },
            ) {
                return Some(Response::err(req_id, error));
            }
            let data_stored = match data_graph_name {
                Some(name) => {
                    match super::validation::resolve_stored_graph(state, authority, name).await {
                        Ok(stored) => Some(stored),
                        Err(error) => return Some(Response::err(req_id, error)),
                    }
                }
                None => None,
            };
            let shapes_stored = match shapes_graph_name {
                Some(name) => {
                    match super::validation::resolve_stored_graph(state, authority, name).await {
                        Ok(stored) => Some(stored),
                        Err(error) => return Some(Response::err(req_id, error)),
                    }
                }
                None => None,
            };
            let projected = authority.project_core(core);
            let data = super::validation::ShaclData {
                turtle: data_graph,
                triples: data_triples.as_deref(),
                stored: data_stored.as_ref(),
            };
            Some(
                super::validation::handle_shacl_validate(
                    req_id,
                    graph_name,
                    &projected,
                    shapes.clone(),
                    shapes_stored.as_ref(),
                    data,
                )
                .await,
            )
        }
        #[cfg(feature = "rdf")]
        Method::OntologyCanonicalHash { turtle } => {
            Some(super::ontology_hash::handle_ontology_canonical_hash(req_id, turtle))
        }
        #[cfg(feature = "shacl")]
        Method::OntologyInspect {
            documents,
            source_ids,
        } => Some(super::inspect::handle_ontology_inspect(
            req_id,
            core,
            graph_name,
            documents,
            source_ids,
        )),
        #[cfg(feature = "shacl")]
        Method::GraphSchemaList => Some(
            medulla_server_ops::api::admin::schema_read::handle_list(
                req_id,
                graph_name,
                core,
                medulla_server_ops::api::admin::schema_read::provenance_view_of(read_authority),
            )
            .await,
        ),
        #[cfg(feature = "shacl")]
        Method::GraphSchemaGet { source_id } => Some(
            medulla_server_ops::api::admin::schema_read::handle_get(
                req_id,
                graph_name,
                core,
                source_id,
                medulla_server_ops::api::admin::schema_read::provenance_view_of(read_authority),
            )
            .await,
        ),
        #[cfg(feature = "shacl")]
        Method::IcvViolations { limit } => {
            let limit = usize::try_from(*limit).unwrap_or(usize::MAX);
            let (checked, name) = (Arc::clone(core), graph_name.to_string());
            let unevaluable = medulla_server_api::api::dispatch_support::blocking_task(
                "integrity policy status",
                move || medulla_server_api::icv_guard::unevaluable_shapes(&checked, &name),
            )
            .await;
            let unevaluable = match unevaluable {
                Ok(unevaluable) => unevaluable,
                Err(error) => return Some(Response::err(req_id, error)),
            };
            let view = medulla_query_types::rdf_report::IcvViolationsView {
                unevaluable,
                violations: {
                    // A record about a row the caller may not read is not its to read.
                    let hidden = read_authority
                        .filter(|authority| {
                            authority.row_level_security_active()
                                || authority.lacks_a_marking_of(core)
                        })
                        .map(|authority| authority.hidden_rows(core, graph_name))
                        .unwrap_or_default();
                    let mut records =
                        medulla_server_api::icv_guard::icv_violations(core, usize::MAX);
                    records.retain(|record| !hidden.contains(&record.focus_node));
                    records.truncate(limit);
                    records
                },
            };
            Some(Response::ok(
                req_id,
                medulla_protocol_types_result_contract::support_04::ResultPayload::of::<
                    medulla_protocol_types_result_contract::result_contract::reasoning::IcvViolations,
                >(view),
            ))
        }
        #[cfg(feature = "shacl")]
        Method::GraphSchemaClasses {
            kind,
            cursor,
            limit,
        } => Some(
            medulla_server_ops::api::admin::terms::handle_classes(
                req_id,
                graph_name,
                core,
                &read_authority
                    .map_or_else(|| Arc::clone(core), |authority| authority.project_core(core)),
                medulla_server_ops::api::admin::terms::TermPageRequest {
                    kind: *kind,
                    cursor: cursor.as_deref(),
                    limit: *limit,
                },
            )
            .await,
        ),
        #[cfg(feature = "shacl")]
        Method::IcvConfigure { .. } => unreachable!(
            "IcvConfigure is mutation::GATEWAY_ROUTED; dispatch_graph_op must route it through try_handle_gateway before it ever reaches this fallback handler"
        ),
        _ => try_handle_shex_validation(req_id, graph_name, read_authority, core, method).await,
    }
}

/// The ShEx half of the validation route. Its own handler because ShEx is a
/// separate schema language behind its own feature, and the two halves share
/// nothing but the projected core they read.
#[cfg(any(feature = "shacl", feature = "shex"))]
async fn try_handle_shex_validation(
    req_id: u64,
    graph_name: &str,
    read_authority: Option<&GraphReadAuthority>,
    core: &Arc<GraphCore>,
    method: &Method,
) -> Option<Response> {
    match method {
        #[cfg(feature = "shex")]
        Method::ShexValidate {
            schema,
            data_graph,
            shape_map,
        } => {
            let authority = read_authority
                .expect("ShexValidate must carry the universal served-read authority");
            let projected = authority.project_core(core);
            Some(
                super::validation::handle_shex_validate(
                    req_id,
                    graph_name,
                    &projected,
                    schema.clone(),
                    data_graph.clone(),
                    shape_map.clone(),
                )
                .await,
            )
        }
        _ => None,
    }
}
