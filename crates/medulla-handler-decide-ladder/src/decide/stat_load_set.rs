//! The `LoadSet` question (MEDULLA-DECISION-ENGINE-R176.3): the request's one
//! typed parameter, and the server-side read of the local agents of the
//! question's graph the family merges with the capability designations.

use std::collections::{BTreeMap, BTreeSet};

use medulla_decision_outcome_types::decision::load_set::AgentCandidate;
use medulla_decision_policy_types::decision::capability_designation::SchemaProjection;
use medulla_decision_types::decision::statistical::{
    CandidateSource, DecideRequest, QuestionSafety, TypedValue,
};
use medulla_server_request_identity::authority_context::VerifiedRequestContext;
use {
    medulla_decision_policy_types::decision::load_set::LoadSetQuestion,
    medulla_decision_policy_types::decision::load_set::LOAD_SET_PARAM,
};

use super::stat_designation::{schema_closure, shared_capability_index, DesignationRuntime};
use super::stat_support::invalid_parameter;
use super::SharedState;

/// `:hasPrompt`: the prompt an agent starts with.
const HAS_PROMPT: &str = medulla_types::ontology_iri!("core#hasPrompt");
/// `:usesModel`: the model profile an agent runs on.
const USES_MODEL: &str = medulla_types::ontology_iri!("core#usesModel");
/// `:hasSkill`: a skill an agent holds.
const HAS_SKILL: &str = medulla_types::ontology_iri!("core#hasSkill");
/// `:orchestrationUsesTool`: a tool an agent uses.
const USES_TOOL: &str = medulla_types::ontology_iri!("core#orchestrationUsesTool");

/// What a load-set question reads beside the capability index.
#[derive(Clone)]
pub struct LoadSetRead {
    /// Agents of the question's graph that name a prompt and a model.
    pub agents: Vec<AgentCandidate>,
    /// The graph revision the agents were read at.
    pub graph_revision: u64,
    /// The personas of the graph and the skill revisions each includes (R714.4).
    pub personas: BTreeMap<String, Vec<String>>,
}

/// The typed question of a load-set request, or why the request is not one.
pub fn question_of(request: &DecideRequest) -> Result<&LoadSetQuestion, String> {
    if request.question.safety != QuestionSafety::Ordinary
        || request.head.is_some()
        || !request.belief_as_of.is_empty()
        || request.params.len() != 1
    {
        return Err(invalid_parameter(
            "load_set needs ordinary safety, no head or belief slices, and one parameter",
        ));
    }
    let param = &request.params.as_slice()[0];
    let TypedValue::LoadSet(question) = &param.value else {
        return Err(invalid_parameter(
            "load_set requires a typed load-set question",
        ));
    };
    if param.name != LOAD_SET_PARAM {
        return Err(invalid_parameter(format!(
            "the load-set parameter must be named {LOAD_SET_PARAM}"
        )));
    }
    let CandidateSource::Declared { options } = &request.candidates else {
        return Err(invalid_parameter(
            "load_set declares exactly one candidate: the question id",
        ));
    };
    let [option] = options.as_slice() else {
        return Err(invalid_parameter(
            "load_set declares exactly one candidate: the question id",
        ));
    };
    if option.option_id != request.question.question_id
        || !option.classification.is_empty()
        || !option.numbers.is_empty()
        || !option.texts.is_empty()
    {
        return Err(invalid_parameter(
            "the declared candidate must be the question id without facts",
        ));
    }
    Ok(question)
}

fn unkey(node: &str) -> String {
    node.trim_start_matches('<')
        .trim_end_matches('>')
        .to_string()
}

/// The agents of one graph: every subject that names a prompt and a model,
/// with the tools and skills it holds, and the graph revision they were read
/// at. The graph is read behind the ordinary read ACL: the RLS-filtered view,
/// projected leniently, so a node without RDF identity contributes no agent
/// instead of refusing the read.
async fn read_agents(
    state: &SharedState,
    verified: &VerifiedRequestContext,
    graph: &str,
) -> Result<LoadSetRead, String> {
    let core = super::topology_read::graph_core(state, graph, verified).await?;
    let (view, _) = super::stat_support::filtered_view_versioned(state, verified, graph).await?;
    let personas = super::stat_skill_tier::personas_of(&view);
    medulla_kernel::kernel::dispatch_support::spawn_blocking(move || {
        // The revision is read before the triples: a write between the two
        // makes the answer older than its stamp, never newer.
        let graph_revision = core.version();
        // The lenient projection (EH-196): an endpoint whose id is not an RDF
        // term is a plain property-graph element with no RDF identity — a
        // tier journey's `principal:` or `platform` node (MEDULLA-DECISION-
        // ENGINE-R714.6) — so it contributes no agent instead of refusing the
        // whole read. A term-id graph projects identically either way.
        let triples = medulla_rdf::mapping::export_view_triples(&view)?;
        let mut held: BTreeMap<String, [BTreeSet<String>; 4]> = BTreeMap::new();
        for triple in &triples {
            let slot = match triple.predicate.as_str() {
                HAS_PROMPT => 0,
                USES_MODEL => 1,
                HAS_SKILL => 2,
                USES_TOOL => 3,
                _ => continue,
            };
            let medulla_rdf::oxrdf::NamedOrBlankNode::NamedNode(subject) = &triple.subject else {
                continue;
            };
            let medulla_rdf::oxrdf::Term::NamedNode(object) = &triple.object else {
                continue;
            };
            held.entry(unkey(subject.as_str())).or_default()[slot].insert(unkey(object.as_str()));
        }
        let agents = held
            .into_iter()
            .filter_map(|(agent_iri, [prompts, models, skills, tools])| {
                // An agent that names no prompt or no model cannot be started.
                Some(AgentCandidate {
                    agent_iri,
                    prompt_iri: prompts.into_iter().next()?,
                    model_profile: models.into_iter().next()?,
                    tools,
                    skills,
                })
            })
            .collect();
        Ok::<_, String>(LoadSetRead {
            agents,
            graph_revision,
            personas,
        })
    })
    .await
    .map_err(|error| format!("load set agent read task failed: {error}"))?
}

/// Load the index handle, the schema closure and the agents of the question.
/// A schema that cannot be read is recorded in the runtime: the family then
/// refuses a question with required capabilities.
pub async fn with_load_set_runtime(
    state: &SharedState,
    verified: &VerifiedRequestContext,
    request: &DecideRequest,
) -> Result<DesignationRuntime, String> {
    let question = question_of(request)?;
    let index = shared_capability_index(&*state.read().await);
    let load_set = read_agents(state, verified, &question.graph).await?;
    let (projection, schema_digest, schema_error) =
        match schema_closure(state, verified, &question.graph).await {
            Ok((projection, digest)) => (projection, digest, None),
            Err(detail) => (
                SchemaProjection::default(),
                String::new(),
                Some(format!(
                    "the schema closure of graph {} is unavailable: {detail}",
                    question.graph
                )),
            ),
        };
    Ok(DesignationRuntime {
        adapter: None,
        descriptors: Default::default(),
        index,
        projection,
        schema_digest,
        schema_error,
        load_set: Some(load_set),
        usage_guidance: None,
    })
}
