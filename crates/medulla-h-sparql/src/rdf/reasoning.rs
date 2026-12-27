use std::sync::Arc;

#[cfg(feature = "owl")]
use tokio::sync::RwLock;

use medulla_graph_core::graph::GraphCore;
#[cfg(feature = "owl")]
use medulla_isolation::isolation::AccessLevel;
#[cfg(feature = "owl")]
use medulla_protocol_types::protocol::Method;
use medulla_protocol_types_result_contract::support_04::Response;
use medulla_protocol_types_result_contract::support_04::ResultPayload;
use medulla_server_api::compute::compute_off_lock;
#[cfg(feature = "owl")]
use medulla_server_api::state::ServerState;
use medulla_server_api_knob_config::carrier::GraphReadAuthority;
#[cfg(feature = "owl")]
use medulla_server_auth::access::check_graph_access;

/// Run a parameterised custom-rule reasoning request over the request's graph view
/// (CONCEPT:MEDULLA-KG.ontology.medulla-runtime-swrl-datalog / MEDULLA-023). Read-only: it reasons over an off-lock snapshot (its
/// folded TBox axioms + asserted facts) plus any inline `ontology_ttl` and the user
/// `rules`, then returns the inferred facts as a `Raw` [`medulla_reasoner_datalog::rules::RuleReasonResponse`].
/// The snapshot is RLS-filtered to the caller's visible rows BEFORE reasoning, so the
/// inference cannot surface a forbidden fact.
#[cfg(feature = "rdf")]
pub(super) struct RunRulesRequest<'a> {
    pub(super) req_id: u64,
    pub(super) core: &'a Arc<GraphCore>,
    pub(super) ontology_ttl: String,
    pub(super) rules: Vec<String>,
    pub(super) query_predicate: Option<String>,
    pub(super) min_confidence: f64,
    pub(super) derived_only: bool,
    pub(super) explain: bool,
    pub(super) max_steps: Option<u64>,
    #[cfg(feature = "security")]
    pub(super) caller: &'a str,
    #[cfg(feature = "security")]
    pub(super) rls: &'a Arc<medulla_isolation::isolation::IsolationLayer>,
    #[cfg(feature = "security")]
    pub(super) authority: Option<&'a medulla_server_api_knob_config::carrier::GraphReadAuthority>,
}

#[cfg(feature = "rdf")]
pub(super) async fn handle_run_rules(request: RunRulesRequest<'_>) -> Response {
    let RunRulesRequest {
        req_id,
        core,
        ontology_ttl,
        rules,
        query_predicate,
        min_confidence,
        derived_only,
        explain,
        max_steps,
        #[cfg(feature = "security")]
        caller,
        #[cfg(feature = "security")]
        rls,
        #[cfg(feature = "security")]
        authority,
    } = request;
    // perf/row-visibility-index (B-sweep): same per-(actor,version)
    // `FilteredViewCache` probe-then-build as the `Sparql` arm above — see that
    // site's comment for the full "version before the snapshot is a safe lower
    // bound" reasoning. Unlike `Sparql`, `RunRules` has no `result-cache`-gated
    // sibling: it never used `analysis_snapshot_versioned` even when
    // `result-cache` is on, so this wiring applies unconditionally here.
    #[cfg(feature = "security")]
    let snap: Arc<medulla_graph_core::graph::GraphView> = {
        let probe_version = core.version();
        let reader = super::sparql::read_view_key(rls, authority, caller);
        match core.cached_filtered_view(&reader, probe_version) {
            Some(cached) => cached,
            None => {
                let generation = core.filtered_view_cache_generation();
                let mut snap = core.analysis_snapshot();
                super::sparql::rls_filter(rls, authority, caller, &mut snap);
                let snap = Arc::new(snap);
                core.put_cached_filtered_view(reader, probe_version, generation, snap.clone());
                snap
            }
        }
    };
    #[cfg(not(feature = "security"))]
    let snap = Arc::new(core.analysis_snapshot());
    tracing::debug!(
        target: "medulla::rules",
        rules = rules.len(),
        ontology_bytes = ontology_ttl.len(),
        max_steps = ?max_steps,
        graph_version = core.version(),
        "run_rules took its view and starts the fixpoint"
    );
    let req = medulla_reasoner_datalog::rules::RuleReasonRequest {
        ontology_ttl,
        rules,
        query_predicate,
        min_confidence,
        derived_only,
        explain,
        max_steps,
    };
    // MEDULLA-FEDERATED-QUERY-R608.5: the evidence counters of the fixpoint ride the span.
    let span = tracing::info_span!(
        "medulla.reasoning.rules",
        steps = tracing::field::Empty,
        rules_fired = tracing::field::Empty,
        complete = tracing::field::Empty,
    );
    match compute_off_lock(req_id, move || {
        medulla_reasoner_datalog::rules::run_rule_reasoning_on_view(&snap, &req)
    })
    .await
    {
        Ok(Ok(response)) => {
            tracing::debug!(
                target: "medulla::rules",
                steps = response.steps,
                rules_fired = response.rules_fired,
                complete = response.complete,
                facts = response.facts.len(),
                "run_rules fixpoint finished"
            );
            span.record("steps", response.steps);
            span.record("rules_fired", response.rules_fired);
            span.record("complete", response.complete);
            Response::ok(
                req_id,
                ResultPayload::of_ref::<
                    medulla_protocol_types_result_contract::result_contract::reasoning::RunRules,
                >(&response),
            )
        }
        Ok(Err(msg)) => Response::err(req_id, format!("RunRules error: {msg}")),
        Err(resp) => resp,
    }
}

/// Top-level routing for the cross-shard `OwlReasonDistributed` method (CONCEPT:MEDULLA-KG.ontology.concept-13).
/// It is NOT graph-scoped (it unions several graphs), so dispatch routes it here directly
/// with `state` rather than through `dispatch_graph_op`. `Err(method)` ⇒ not mine.
#[cfg(feature = "owl")]
pub async fn try_handle_distributed(
    state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    read_authority: &GraphReadAuthority,
    method: Method,
) -> Result<Response, Method> {
    match method {
        Method::OwlReasonDistributed {
            graphs,
            ontology,
            target_class,
            class_base,
            min_confidence,
        } => Ok(handle_owl_reason_distributed(
            state,
            req_id,
            read_authority,
            OwlReasonDistributedRequest {
                graphs,
                ontology,
                target_class,
                class_base,
                min_confidence,
            },
        )
        .await),
        other => Err(other),
    }
}

/// The decay half-life (seconds) the reasoner uses to age type facts — the SAME source
/// of truth as the maintenance decay loop (`GRAPH_SERVICE_DECAY_HALF_LIFE`, default 7d).
#[cfg(feature = "owl")]
fn decay_half_life_secs() -> f64 {
    std::env::var("GRAPH_SERVICE_DECAY_HALF_LIFE")
        .ok()
        .and_then(|v| v.parse::<f64>().ok())
        .filter(|h| *h > 0.0)
        .unwrap_or(604_800.0)
}

/// Wall-clock unix seconds — the `now` the Ebbinghaus fact-decay is measured against.
#[cfg(feature = "owl")]
fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Run the native OWL 2 reasoner over an off-lock snapshot and materialize entailments
/// (CONCEPT:MEDULLA-KG.ontology.incremental-materialization / KG-2.236). Read-only — confidence-weighted classification /
/// consistency over the graph's axioms (+ any extra `ontology` Turtle); returns the
/// derived subsumptions + per-entailment confidence, the inferred instance memberships
/// (optionally restricted to `target_class`, thresholded by `min_confidence`), and
/// consistency.
#[cfg(feature = "owl")]
pub(super) async fn handle_owl_reason(
    req_id: u64,
    reasoner: Arc<medulla_reasoner::owl::OwlReasoner>,
    core: &Arc<GraphCore>,
    ontology: String,
    target_class: String,
    class_base: String,
    min_confidence: f64,
) -> Response {
    let snap = core.analysis_snapshot();
    let now = now_secs();
    let hl = decay_half_life_secs();
    // The entry and exit lines bracket the off-lock compute, so a request that spends its
    // client budget is attributable: no entry line means it never reached the handler, an
    // entry line without an exit line means the compute is still running. Only counts and
    // the elapsed time are logged, never the ontology text or the class names.
    let started = std::time::Instant::now();
    tracing::info!(nodes = snap.node_map.len(), "owl_reason started");
    let ran = compute_off_lock(req_id, move || {
        owl_reason(
            &reasoner,
            &[&snap],
            OwlReasonInput {
                ontology: &ontology,
                target_class: &target_class,
                class_base: &class_base,
                now,
                half_life: hl,
                min_confidence,
            },
        )
    })
    .await;
    tracing::info!(
        elapsed_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
        completed = matches!(ran, Ok(Ok(_))),
        "owl_reason finished"
    );
    let resp = match ran {
        Ok(Ok(result)) => Response::ok(
            req_id,
            ResultPayload::of_ref::<
                medulla_protocol_types_result_contract::result_contract::reasoning::OwlReason,
            >(&result),
        ),
        Ok(Err(msg)) => Response::err(req_id, format!("OwlReason error: {msg}")),
        Err(resp) => resp,
    };
    resp
}

#[cfg(feature = "owl")]
pub(super) struct OwlReasonDistributedRequest {
    pub(super) graphs: Vec<String>,
    pub(super) ontology: String,
    pub(super) target_class: String,
    pub(super) class_base: String,
    pub(super) min_confidence: f64,
}

/// DISTRIBUTED reasoning over the UNION of `graphs` (CONCEPT:MEDULLA-KG.ontology.concept-13). Gathers each
/// graph's off-lock snapshot (the cross-shard union-read seam), then runs the SAME
/// weighted closure as the single-graph path over the unioned axioms + facts.
#[cfg(feature = "owl")]
pub(super) async fn handle_owl_reason_distributed(
    state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    read_authority: &GraphReadAuthority,
    request: OwlReasonDistributedRequest,
) -> Response {
    let OwlReasonDistributedRequest {
        graphs,
        ontology,
        target_class,
        class_base,
        min_confidence,
    } = request;
    // Resolve and ACL-check every shard under the registry lock, then project each
    // core after releasing it. No graph in the union can become an RLS bypass.
    let tenant = read_authority
        .carrier()
        .map_or("", |carrier| carrier.log_owner().0);
    let _open =
        match medulla_server_api::api::reentry::open_graphs_to_read(state, tenant, graphs.clone())
            .await
        {
            Ok(open) => open,
            Err(refusal) => return Response::err(req_id, refusal),
        };
    let cores = {
        let s = state.read().await;
        let mut cores = Vec::with_capacity(graphs.len());
        for name in &graphs {
            let Some(entry) = s.registry.get(name) else {
                continue;
            };
            if let Err(denied) = check_graph_access(
                &s.isolation,
                read_authority.actor(),
                name,
                entry.graph_type,
                entry.owner.as_deref(),
                entry.importing.as_deref(),
                AccessLevel::Read,
            ) {
                return Response::err(req_id, denied);
            }
            cores.push(entry.core.clone());
        }
        cores
    };
    let reasoner = state.read().await.reasoner.clone();
    let snaps: Vec<medulla_graph_core::graph::GraphView> = cores
        .iter()
        .map(|core| read_authority.project_core(core).analysis_snapshot())
        .collect();
    let now = now_secs();
    let hl = decay_half_life_secs();
    let resp = match compute_off_lock(req_id, move || {
        let views: Vec<&medulla_graph_core::graph::GraphView> = snaps.iter().collect();
        owl_reason(
            &reasoner,
            &views,
            OwlReasonInput {
                ontology: &ontology,
                target_class: &target_class,
                class_base: &class_base,
                now,
                half_life: hl,
                min_confidence,
            },
        )
    })
    .await
    {
        Ok(Ok(result)) => Response::ok(
            req_id,
            ResultPayload::of_ref::<
                medulla_protocol_types_result_contract::result_contract::reasoning::OwlReasonDistributed,
            >(&result),
        ),
        Ok(Err(msg)) => Response::err(req_id, format!("OwlReasonDistributed error: {msg}")),
        Err(resp) => resp,
    };
    resp
}

/// Classify the UNION of `views` (+ optional extra axioms) with confidence propagation
/// and project the wire result. One view = the single-graph fast path; many views = the
/// distributed cross-shard path. Both go through `medulla_reasoner::owl::reason_distributed_weighted`.
#[cfg(feature = "owl")]
struct OwlReasonInput<'a> {
    ontology: &'a str,
    target_class: &'a str,
    class_base: &'a str,
    now: u64,
    half_life: f64,
    min_confidence: f64,
}

#[cfg(feature = "owl")]
fn owl_reason(
    reasoner: &medulla_reasoner::owl::OwlReasoner,
    views: &[&medulla_graph_core::graph::GraphView],
    input: OwlReasonInput<'_>,
) -> Result<medulla_protocol_types_result_contract::support_01::OwlReasonResult, String> {
    let OwlReasonInput {
        ontology,
        target_class,
        class_base,
        now,
        half_life,
        min_confidence,
    } = input;
    let schema_digests = validated_schema_digests(views)?;
    let caller_extra = if ontology.trim().is_empty() {
        Vec::new()
    } else {
        medulla_rdf::mapping::parse_request_turtle("ontology", ontology)?
    };
    medulla_reasoner::owl::validate_supported_profile(&caller_extra)?;
    let extra = caller_extra;
    let stated: Vec<medulla_rdf::oxrdf::Triple> = views
        .iter()
        .flat_map(|view| medulla_reasoner::owl::tbox_triples_from_view(view))
        .chain(extra.iter().cloned())
        .collect();
    // The graphs may complete an expression the caller's part begins.
    medulla_reasoner::owl::refuse_deep_expressions(&stated)?;
    let mut direct_subclasses: Vec<(String, String)> = stated
        .into_iter()
        .filter_map(direct_subclass_fact)
        .collect();
    direct_subclasses.sort_unstable();
    direct_subclasses.dedup();
    // BUG-281: `class_base` (the namespace a bare string node `type` bridges into) is
    // independent of `target_class` (which ONLY filters `instances`, and is legitimately
    // empty per its own documented "all classes" contract). Prefer an explicit
    // `class_base`; fall back to deriving one from an absolute `target_class` for a
    // caller that only ever set that field (the pre-existing convenience).
    let base_source = if !class_base.trim().is_empty() {
        class_base
    } else {
        target_class
    };
    // Both empty: no restriction AND no namespace requested at all -- a legitimate
    // "reason over everything, using my graph's own local vocabulary" call, not an
    // error. `bridge_type_identity_or_class` (medulla-rdf) then keeps a bare `type` bare
    // instead of fabricating or rejecting a namespace for it. A NON-empty but
    // unparseable `base_source` (a caller who DID try to supply one) still errors --
    // that stays a caller mistake, not silently degraded to identity mode.
    let class_base = if base_source.trim().is_empty() {
        String::new()
    } else {
        medulla_reasoner::owl::class_namespace(base_source).ok_or_else(|| {
            "OwlReason requires an absolute class_base (or target_class) with a current class namespace".to_string()
        })?
    };
    let res = medulla_reasoner::owl::reason_distributed_weighted(
        reasoner,
        &medulla_reasoner::owl::WeightedReasonRequest {
            views,
            extra_ontology_triples: &extra,
            now,
            half_life,
            class_base: &class_base,
            target_class,
            min_confidence,
        },
    )?;

    let mut subclasses = Vec::with_capacity(res.subclasses.len());
    let mut subclass_conf = Vec::with_capacity(res.subclasses.len());
    for (sub, sup, c) in res.subclasses {
        subclasses.push((sub, sup));
        subclass_conf.push(c);
    }
    let mut instances = Vec::with_capacity(res.instances.len());
    let mut instance_conf = Vec::with_capacity(res.instances.len());
    for (inst, class, c) in res.instances {
        instances.push((inst, class));
        instance_conf.push(c);
    }
    let property_facts = res
        .property_facts
        .into_iter()
        .map(
            |fact| medulla_protocol_types_result_contract::support_01::OwlPropertyFact {
                subject: fact.subject,
                predicate: fact.predicate,
                object: fact.object,
                asserted: fact.asserted,
                rule: fact.rule,
                axiom: fact.axiom,
                premises: fact.premises,
            },
        )
        .collect();

    Ok(
        medulla_protocol_types_result_contract::support_01::OwlReasonResult {
            schema_digests,
            direct_subclasses,
            subclasses,
            subclass_conf,
            instances,
            instance_conf,
            property_facts,
            consistent: res.consistent,
            unsatisfiable: res.unsatisfiable,
        },
    )
}

fn validated_schema_digests(
    views: &[&medulla_graph_core::graph::GraphView],
) -> Result<Vec<String>, String> {
    let mut schema_digests: Vec<String> = views
        .iter()
        .map(|view| view.schema_sources.composed_digest().to_hex())
        .collect();
    schema_digests.sort_unstable();
    schema_digests.dedup();
    // Validate the exact committed catalogs before reasoning. The graph-view
    // extractor includes their deterministically scoped ontology triples, so
    // caller Turtle remains an explicit extension, never a replacement.
    #[cfg(feature = "shacl")]
    for view in views {
        medulla_server_api::schema_compose::validate_and_compose(&view.schema_sources)?;
    }
    Ok(schema_digests)
}

fn direct_subclass_fact(triple: medulla_rdf::oxrdf::Triple) -> Option<(String, String)> {
    if triple.predicate.as_str() != "http://www.w3.org/2000/01/rdf-schema#subClassOf" {
        return None;
    }
    let medulla_rdf::oxrdf::NamedOrBlankNode::NamedNode(child) = triple.subject else {
        return None;
    };
    let medulla_rdf::oxrdf::Term::NamedNode(parent) = triple.object else {
        return None;
    };
    Some((
        format!("<{}>", child.as_str()),
        format!("<{}>", parent.as_str()),
    ))
}

/// Run the native OWL 2 reasoner over an off-lock snapshot and reconstruct the PROOF
/// TREE for one named-class subsumption `sub ⊑ sup` (CONCEPT:MEDULLA-KG.ontology.owl-proof-tree-explanation —
/// Stardog's flagship "explanation" feature, native here). Classifies the graph's own
/// TBox axioms (+ any extra `ontology` Turtle) WITH confidence propagation (the same
/// classifier `OwlReason` uses), then reconstructs
/// [`medulla_reasoner::owl::Classification::explain`]'s recursive justification tree and projects
/// it to the wire [`crate::protocol::OwlExplainResult`]. Read-only. Gated `owl`.
#[cfg(feature = "owl")]
pub(super) async fn handle_owl_explain(
    req_id: u64,
    core: &Arc<GraphCore>,
    ontology: String,
    sub: String,
    sup: String,
) -> Response {
    let snap = core.analysis_snapshot();
    let resp =
        match compute_off_lock(req_id, move || owl_explain(&snap, &ontology, &sub, &sup)).await {
            Ok(Ok(result)) => Response::ok(
                req_id,
                ResultPayload::of_ref::<
                    medulla_protocol_types_result_contract::result_contract::reasoning::OwlExplain,
                >(&result),
            ),
            Ok(Err(msg)) => Response::err(req_id, format!("OwlExplain error: {msg}")),
            Err(resp) => resp,
        };
    resp
}

/// Classify `view` (+ optional extra `ontology` Turtle axioms) with confidence
/// propagation, canonicalize `sub`/`sup` into the reasoner's `<iri>` node-id form, and
/// project [`medulla_reasoner::owl::Classification::explain`]'s proof tree to the wire shape.
#[cfg(feature = "owl")]
fn owl_explain(
    view: &medulla_graph_core::graph::GraphView,
    ontology: &str,
    sub: &str,
    sup: &str,
) -> Result<medulla_protocol_types_result_contract::support_01::OwlExplainResult, String> {
    let caller_extra = if ontology.trim().is_empty() {
        Vec::new()
    } else {
        medulla_rdf::mapping::parse_request_turtle("ontology", ontology)?
    };
    medulla_reasoner::owl::validate_supported_profile(&caller_extra)?;
    #[cfg(feature = "shacl")]
    medulla_server_api::schema_compose::validate_and_compose(&view.schema_sources)?;
    let mut triples = medulla_reasoner::owl::tbox_triples_from_view(view);
    triples.extend(caller_extra);
    // The graph may complete an expression the caller's part begins.
    medulla_reasoner::owl::refuse_deep_expressions(&triples)?;

    let cls = medulla_reasoner::owl::classify_hybrid_weighted(&triples);

    let canon = |s: &str| -> String {
        if s.starts_with('<') {
            s.to_string()
        } else {
            format!("<{}>", s.trim_start_matches('<').trim_end_matches('>'))
        }
    };
    let sub = canon(sub);
    let sup = canon(sup);

    let tree = cls
        .explain(&sub, &sup)
        .map(medulla_reasoner::owl_wire::proof_node_to_wire);
    Ok(
        medulla_protocol_types_result_contract::support_01::OwlExplainResult {
            schema_digests: vec![view.schema_sources.composed_digest().to_hex()],
            found: tree.is_some(),
            tree,
            consistent: cls.consistent,
            unsatisfiable: cls.unsatisfiable.into_iter().collect(),
        },
    )
}

#[cfg(all(test, feature = "owl", feature = "shacl"))]
mod graph_schema_authority_tests {
    use super::*;

    #[test]
    fn owl_reason_exposes_capability_closure_under_the_composed_schema_digest() {
        let core = GraphCore::new();
        let view = core.analysis_snapshot();
        let expected_digest = view.schema_sources.composed_digest().to_hex();
        let reasoner = medulla_reasoner::owl::OwlReasoner::default();
        let result = owl_reason(
            &reasoner,
            &[&view],
            OwlReasonInput {
                ontology: "",
                target_class: "",
                class_base: "https://knuckles-team.github.io/ontology/core#",
                now: 0,
                half_life: 1.0,
                min_confidence: 0.0,
            },
        )
        .unwrap();

        assert_eq!(result.schema_digests, vec![expected_digest]);
        assert!(result.direct_subclasses.iter().any(|(child, parent)| {
            child == "<https://knuckles-team.github.io/ontology/core#WarmForkFanoutCapability>"
                && parent
                    == "<https://knuckles-team.github.io/ontology/core#SandboxExecutionCapability>"
        }));
        assert!(result.subclasses.iter().any(|(child, parent)| {
            child == "<https://knuckles-team.github.io/ontology/core#CollaborationCapability>"
                && parent == "<https://knuckles-team.github.io/ontology/core#ServiceCapability>"
        }));
    }
}
