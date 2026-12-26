//! Agent Library entries as membership triples (MEDULLA-ORCH-VOCAB-R003.6).
//!
//! [`project_entry`] is the one mapping the projection worker
//! (MEDULLA-ORCH-VOCAB-R003.6.1) commits. Every triple it returns has the
//! entry's own agent as its subject, so replacing or removing one entry's
//! triples never touches a triple another entry projected. A retired or
//! withdrawn revision projects nothing.

use medulla_agent_types::agent_component::{
    AgentComponentEntry, AgentComponentFacts, AgentComponentKind, ObservationRef,
    A2A_AGENT_KIND_ATTRIBUTE,
};
use medulla_agent_types::agent_guardrail::GuardrailRule;
use medulla_agent_types::agent_library::{AgentLibraryEntry, AgentLibraryLifecycle};
use medulla_rdf::oxrdf::vocab::xsd;
use medulla_rdf::oxrdf::{Literal, NamedNode, Triple};

/// The core ontology namespace the projected terms belong to.
pub const CORE: &str = "https://knuckles-team.github.io/ontology/core#";
const RDF_TYPE: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#type";

/// One IRI path segment: unreserved bytes kept, every other byte
/// percent-encoded, so any valid tenant or agent id is a valid IRI segment.
pub fn segment(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn term(local: &str) -> NamedNode {
    NamedNode::new_unchecked(format!("{CORE}{local}"))
}

/// The IRI of one tenant's agent.
pub fn agent_iri(tenant: &str, agent_id: &str) -> String {
    format!("{CORE}agent/{}/{}", segment(tenant), segment(agent_id))
}

/// The IRI of one tenant's agent template.
pub fn template_iri(tenant: &str, template_id: &str) -> String {
    format!(
        "{CORE}agentTemplate/{}/{}",
        segment(tenant),
        segment(template_id)
    )
}

/// The IRI of one tenant's Agent Library.
pub fn library_iri(tenant: &str) -> String {
    format!("{CORE}agentLibrary/{}", segment(tenant))
}

/// The membership triples of one entry revision: `a :Agent`,
/// `:memberOfLibrary` its tenant's library and, for an instance,
/// `:instanceOfTemplate` its template. A revision that is not published
/// projects nothing.
pub fn project_entry(entry: &AgentLibraryEntry) -> Vec<Triple> {
    if !matches!(entry.lifecycle, AgentLibraryLifecycle::Published) {
        return Vec::new();
    }
    let agent = NamedNode::new_unchecked(agent_iri(&entry.tenant_id, &entry.agent_id));
    let mut triples = vec![
        Triple::new(
            agent.clone(),
            NamedNode::new_unchecked(RDF_TYPE),
            term("Agent"),
        ),
        Triple::new(
            agent.clone(),
            term("memberOfLibrary"),
            NamedNode::new_unchecked(library_iri(&entry.tenant_id)),
        ),
    ];
    if let Some(template) = &entry.instantiated_from {
        triples.push(Triple::new(
            agent,
            term("instanceOfTemplate"),
            NamedNode::new_unchecked(template_iri(&entry.tenant_id, &template.template_id)),
        ));
    }
    triples
}

/// The IRI of one tenant's agent component.
pub fn component_iri(tenant: &str, component_id: &str) -> String {
    format!(
        "{CORE}component/{}/{}",
        segment(tenant),
        segment(component_id)
    )
}

/// Whether [`project_component`] ever projects a component of `kind`.
pub fn projects(kind: AgentComponentKind) -> bool {
    matches!(
        kind,
        AgentComponentKind::A2aAgentCard
            | AgentComponentKind::GuardrailRule
            | AgentComponentKind::ModelProfile
    )
}

/// The triples of one published component revision (MEDULLA-ORCH-VOCAB-R003.6). Only a
/// published component of a projected kind projects; every other kind and every revision that is
/// retired or withdrawn projects nothing. For an A2A agent card, in this order: `a :A2AAgentCard`,
/// `:memberOfLibrary` its tenant's library, one `:providesCapability` per declared capability in
/// stored order and `:hasAgentKind` when the card carries one. A value that is not an IRI cannot
/// be stored (publish refuses it) and writes no triple.
pub fn project_component(entry: &AgentComponentEntry) -> Vec<Triple> {
    if entry.lifecycle != AgentLibraryLifecycle::Published {
        return Vec::new();
    }
    let subject = NamedNode::new_unchecked(component_iri(&entry.tenant_id, &entry.component_id));
    match entry.kind {
        AgentComponentKind::A2aAgentCard => project_a2a_card(&subject, entry),
        AgentComponentKind::GuardrailRule => project_guardrail_rule(&subject, entry),
        AgentComponentKind::ModelProfile => project_model_profile(&subject, entry),
        _ => Vec::new(),
    }
}

fn project_a2a_card(subject: &NamedNode, entry: &AgentComponentEntry) -> Vec<Triple> {
    let mut triples = vec![
        Triple::new(
            subject.clone(),
            NamedNode::new_unchecked(RDF_TYPE),
            term("A2AAgentCard"),
        ),
        Triple::new(
            subject.clone(),
            term("memberOfLibrary"),
            NamedNode::new_unchecked(library_iri(&entry.tenant_id)),
        ),
    ];
    for capability in &entry.declared_capabilities {
        if let Ok(capability) = NamedNode::new(capability.as_str()) {
            triples.push(Triple::new(
                subject.clone(),
                term("providesCapability"),
                capability,
            ));
        }
    }
    if let Some(kind) = entry.attributes.get(A2A_AGENT_KIND_ATTRIBUTE) {
        if let Ok(kind) = NamedNode::new(kind.as_str()) {
            triples.push(Triple::new(subject.clone(), term("hasAgentKind"), kind));
        }
    }
    triples
}

/// A published guardrail rule as a best practice (MEDULLA-ORCH-VOCAB-R004.4), in this order:
/// `a :BestPractice`, `:memberOfLibrary` its tenant's library, `:appliesToTaskClass` the rule's
/// class. Publish refuses a rule whose class is missing or not an IRI, so a rule that does not
/// decode (or whose class is not a valid IRI) is unreachable and writes no triple.
fn project_guardrail_rule(subject: &NamedNode, entry: &AgentComponentEntry) -> Vec<Triple> {
    if medulla_agent_types::agent_guardrail::is_revision_retired(&entry.attributes) {
        return Vec::new();
    }
    let Ok(rule) = GuardrailRule::from_attributes(&entry.component_id, &entry.attributes) else {
        return Vec::new();
    };
    let Ok(class) = NamedNode::new(rule.applies_to_class.as_str()) else {
        return Vec::new();
    };
    vec![
        Triple::new(
            subject.clone(),
            NamedNode::new_unchecked(RDF_TYPE),
            term("BestPractice"),
        ),
        Triple::new(
            subject.clone(),
            term("memberOfLibrary"),
            NamedNode::new_unchecked(library_iri(&entry.tenant_id)),
        ),
        Triple::new(subject.clone(), term("appliesToTaskClass"), class),
    ]
}

/// The IRI of the evaluation run a measured fact cites: the id itself when it is an IRI.
fn evaluation_iri(tenant: &str, evaluation_id: &str) -> NamedNode {
    NamedNode::new(evaluation_id).unwrap_or_else(|_| {
        NamedNode::new_unchecked(format!(
            "{CORE}evaluation/{}/{}",
            segment(tenant),
            segment(evaluation_id)
        ))
    })
}

/// One measured model fact: `:<property>` names a node of the profile that holds the value and
/// the evaluation run that produced it (MEDULLA-TYPED-PACKS-R066.1).
fn measured_fact(subject: &NamedNode, property: &str, value: &str, run: NamedNode) -> [Triple; 3] {
    let fact = NamedNode::new_unchecked(format!("{}/{property}", subject.as_str()));
    [
        Triple::new(subject.clone(), term(property), fact.clone()),
        Triple::new(
            fact.clone(),
            term("value"),
            Literal::new_simple_literal(value),
        ),
        Triple::new(fact, term("evaluationRun"), run),
    ]
}

/// A published model profile with its typed facts (MEDULLA-ORCH-VOCAB-R005.5), in this order:
/// `a :ModelProfile`, `:memberOfLibrary` its tenant's library, `:contextWindowTokens` as an
/// `xsd:integer`, then `:shellProficiency` and `:stoppingBehaviour` when an evaluation measured
/// them. An unmeasured fact writes no triple; facts of another variant (unreachable, publish
/// binds facts to kind) write none either.
fn project_model_profile(subject: &NamedNode, entry: &AgentComponentEntry) -> Vec<Triple> {
    let AgentComponentFacts::ModelProfile {
        context_window_tokens,
        shell_proficiency,
        stopping_behaviour,
        ..
    } = &entry.facts
    else {
        return Vec::new();
    };
    let mut triples = vec![
        Triple::new(
            subject.clone(),
            NamedNode::new_unchecked(RDF_TYPE),
            term("ModelProfile"),
        ),
        Triple::new(
            subject.clone(),
            term("memberOfLibrary"),
            NamedNode::new_unchecked(library_iri(&entry.tenant_id)),
        ),
        Triple::new(
            subject.clone(),
            term("contextWindowTokens"),
            Literal::new_typed_literal(context_window_tokens.to_string(), xsd::INTEGER),
        ),
    ];
    let run =
        |reference: &ObservationRef| evaluation_iri(&entry.tenant_id, &reference.evaluation_id);
    if let Some(fact) = shell_proficiency {
        triples.extend(measured_fact(
            subject,
            "shellProficiency",
            fact.value.as_str(),
            run(&fact.evaluation_run_ref),
        ));
    }
    if let Some(fact) = stopping_behaviour {
        triples.extend(measured_fact(
            subject,
            "stoppingBehaviour",
            fact.value.as_str(),
            run(&fact.evaluation_run_ref),
        ));
    }
    triples
}

/// `triples` as one N-Triples document, one statement per line.
pub fn ntriples(triples: &[Triple]) -> String {
    triples
        .iter()
        .map(|triple| format!("{triple} .\n"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use medulla_agent_types::agent_component::{MeasuredFact, ShellProficiency, StoppingBehaviour};

    #[test]
    fn segments_percent_encode_reserved_bytes() {
        assert_eq!(segment("agent-a_1.~"), "agent-a_1.~");
        assert_eq!(segment("a/b c"), "a%2Fb%20c");
        assert_eq!(
            agent_iri("tenant-a", "x/y"),
            format!("{CORE}agent/tenant-a/x%2Fy")
        );
    }

    fn card(
        kind: AgentComponentKind,
        capabilities: &[&str],
        attributes: &[(&str, &str)],
    ) -> AgentComponentEntry {
        use medulla_agent_types::agent_component::{
            AgentComponentDraft, DraftPublication, DraftSubject,
        };
        let digest = format!("sha256:{}", "1".repeat(64));
        let mut draft = AgentComponentDraft::bare(
            DraftSubject {
                component_id: "card-a",
                kind,
                version: "1.0.0",
                content_digest: &digest,
                summary: "card",
            },
            DraftPublication {
                tenant_id: "tenant-a",
                actor_scope: "agent-builder",
                purpose_id: "agent-construction",
                policy_digest: &digest,
                source_revision: "rev-1",
                source_revision_digest: &digest,
            },
        );
        draft.declared_capabilities = capabilities.iter().map(|c| c.to_string()).collect();
        draft.attributes = attributes
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        AgentComponentEntry::publish(draft, 1, 1).expect("the component publishes")
    }

    // spec: MEDULLA-ORCH-VOCAB-R003.6
    #[test]
    fn a2a_card_maps_to_member_with_capabilities_and_kind() {
        let kind = format!("{CORE}agentKindVerifier");
        let published = card(
            AgentComponentKind::A2aAgentCard,
            &["urn:vendor:summarize", "urn:vendor:translate"],
            &[("agent_kind", &kind)],
        );
        let subject = component_iri("tenant-a", "card-a");
        let triples = project_component(&published);
        let rendered: Vec<String> = triples.iter().map(|t| t.to_string()).collect();
        assert_eq!(
            rendered,
            vec![
                format!("<{subject}> <{RDF_TYPE}> <{CORE}A2AAgentCard>"),
                format!(
                    "<{subject}> <{CORE}memberOfLibrary> <{}>",
                    library_iri("tenant-a")
                ),
                format!("<{subject}> <{CORE}providesCapability> <urn:vendor:summarize>"),
                format!("<{subject}> <{CORE}providesCapability> <urn:vendor:translate>"),
                format!("<{subject}> <{CORE}hasAgentKind> <{kind}>"),
            ]
        );
        // No agent kind attribute, no :hasAgentKind.
        let plain = card(AgentComponentKind::A2aAgentCard, &[], &[]);
        assert_eq!(project_component(&plain).len(), 2);
        // A retired card and another kind project nothing.
        let mut retired = published.clone();
        retired.lifecycle = AgentLibraryLifecycle::Retired;
        assert!(project_component(&retired).is_empty());
        assert!(project_component(&card(AgentComponentKind::Tool, &[], &[])).is_empty());
    }

    // spec: MEDULLA-ORCH-VOCAB-R004.4
    #[test]
    fn guardrail_rule_maps_to_best_practice_with_scope() {
        let class = format!("{CORE}TaskClassRefactor");
        let rule = card(
            AgentComponentKind::GuardrailRule,
            &[],
            &[("applies_to_class", &class), ("source_generation", "gen-1")],
        );
        let subject = component_iri("tenant-a", "card-a");
        let rendered: Vec<String> = project_component(&rule)
            .iter()
            .map(|t| t.to_string())
            .collect();
        assert_eq!(
            rendered,
            vec![
                format!("<{subject}> <{RDF_TYPE}> <{CORE}BestPractice>"),
                format!(
                    "<{subject}> <{CORE}memberOfLibrary> <{}>",
                    library_iri("tenant-a")
                ),
                format!("<{subject}> <{CORE}appliesToTaskClass> <{class}>"),
            ]
        );
        let mut retired = rule.clone();
        retired.lifecycle = AgentLibraryLifecycle::Retired;
        assert!(project_component(&retired).is_empty());
        assert!(project_component(&card(AgentComponentKind::Tool, &[], &[])).is_empty());
    }

    fn profile(
        shell_proficiency: Option<MeasuredFact<ShellProficiency>>,
        stopping_behaviour: Option<MeasuredFact<StoppingBehaviour>>,
    ) -> AgentComponentEntry {
        // Published as an opaque card, then re-kinded: the mapping reads only the stored fields.
        let mut published = card(AgentComponentKind::A2aAgentCard, &[], &[]);
        published.kind = AgentComponentKind::ModelProfile;
        published.facts = AgentComponentFacts::ModelProfile {
            provider: "vendor".into(),
            model_identity: "model-a".into(),
            context_window_tokens: 200_000,
            max_output_tokens: 8_192,
            supports_tools: true,
            supports_structured_output: true,
            supports_vision: false,
            input_capabilities: None,
            reasoning_controls: None,
            modalities: Default::default(),
            cost: None,
            latency_declared: None,
            latency_observed_ref: None,
            shell_proficiency,
            stopping_behaviour,
        };
        published
    }

    fn measured<T>(value: T, evaluation_id: &str) -> MeasuredFact<T> {
        MeasuredFact {
            value,
            evaluation_run_ref: ObservationRef {
                evaluation_id: evaluation_id.into(),
                digest: format!("sha256:{}", "3".repeat(64)),
            },
        }
    }

    // spec: MEDULLA-ORCH-VOCAB-R005.5
    #[test]
    fn model_profile_maps_with_context_window() {
        let published = profile(None, None);
        let subject = component_iri("tenant-a", "card-a");
        let rendered: Vec<String> = project_component(&published)
            .iter()
            .map(|t| t.to_string())
            .collect();
        assert_eq!(
            rendered,
            vec![
                format!("<{subject}> <{RDF_TYPE}> <{CORE}ModelProfile>"),
                format!("<{subject}> <{CORE}memberOfLibrary> <{}>", library_iri("tenant-a")),
                format!(
                    "<{subject}> <{CORE}contextWindowTokens> \"200000\"^^<http://www.w3.org/2001/XMLSchema#integer>"
                ),
            ]
        );
        let mut retired = published.clone();
        retired.lifecycle = AgentLibraryLifecycle::Retired;
        assert!(project_component(&retired).is_empty());
    }

    // spec: MEDULLA-ORCH-VOCAB-R005.5
    // spec: MEDULLA-TYPED-PACKS-R066.1
    #[test]
    fn a_measured_fact_names_its_value_and_its_evaluation() {
        let published = profile(
            Some(measured(ShellProficiency::High, "run 7")),
            Some(measured(StoppingBehaviour::Balanced, "urn:evaluation:8")),
        );
        let subject = component_iri("tenant-a", "card-a");
        let rendered: Vec<String> = project_component(&published)[3..]
            .iter()
            .map(|t| t.to_string())
            .collect();
        let (shell, stopping) = (
            format!("{subject}/shellProficiency"),
            format!("{subject}/stoppingBehaviour"),
        );
        assert_eq!(
            rendered,
            vec![
                format!("<{subject}> <{CORE}shellProficiency> <{shell}>"),
                format!("<{shell}> <{CORE}value> \"high\""),
                format!("<{shell}> <{CORE}evaluationRun> <{CORE}evaluation/tenant-a/run%207>"),
                format!("<{subject}> <{CORE}stoppingBehaviour> <{stopping}>"),
                format!("<{stopping}> <{CORE}value> \"balanced\""),
                format!("<{stopping}> <{CORE}evaluationRun> <urn:evaluation:8>"),
            ]
        );
    }

    /// The kind after `kind`: a new kind does not compile until it is placed here.
    #[cfg(feature = "shacl")]
    fn next_kind(kind: AgentComponentKind) -> Option<AgentComponentKind> {
        use AgentComponentKind as Kind;
        Some(match kind {
            Kind::ModelProfile => Kind::SystemPrompt,
            Kind::SystemPrompt => Kind::Tool,
            Kind::Tool => Kind::Toolset,
            Kind::Toolset => Kind::McpServer,
            Kind::McpServer => Kind::McpPrompt,
            Kind::McpPrompt => Kind::McpResource,
            Kind::McpResource => Kind::Skill,
            Kind::Skill => Kind::Ontology,
            Kind::Ontology => Kind::Schema,
            Kind::Schema => Kind::OutputValidator,
            Kind::OutputValidator => Kind::Predicate,
            Kind::Predicate => Kind::Shapes,
            Kind::Shapes => Kind::A2aAgentCard,
            Kind::A2aAgentCard => Kind::DecisionRecord,
            Kind::DecisionRecord => Kind::DecisionPolicy,
            Kind::DecisionPolicy => Kind::DecisionHead,
            Kind::DecisionHead => Kind::FeatureSchema,
            Kind::FeatureSchema => Kind::Rubric,
            Kind::Rubric => Kind::NlTemplate,
            Kind::NlTemplate => Kind::GuardrailRule,
            Kind::GuardrailRule => Kind::RuleInvariant,
            Kind::RuleInvariant => Kind::RedTeamAttack,
            Kind::RedTeamAttack => Kind::RedTeamTransform,
            Kind::RedTeamTransform => Kind::RedTeamScorer,
            Kind::RedTeamScorer => Kind::Playbook,
            Kind::Playbook => Kind::PlannerCostHead,
            Kind::PlannerCostHead => return None,
        })
    }

    // spec: MEDULLA-ORCH-VOCAB-R003.6
    // spec: MEDULLA-ORCH-VOCAB-R003.5
    /// Everything the projection writes passes the integrity guard of a graph with the core
    /// shapes, and the guard reports what only warns.
    #[cfg(feature = "shacl")]
    #[test]
    fn the_guard_accepts_every_projected_kind() {
        use medulla_agent_types::agent_template::TemplateInstanceRef;
        use medulla_server_batch_compile::icv_guard::{
            check_before_write_logged, EntailmentFreshness,
        };

        let agent = super::super::tests::entry(1, AgentLibraryLifecycle::Published);
        let mut instance = agent.clone();
        instance.instantiated_from = Some(TemplateInstanceRef {
            template_id: "template-a".into(),
            entry_revision: 1,
            definition_digest: "f".repeat(64),
            bindings: Default::default(),
            resolved: Default::default(),
        });
        let kind_iri = format!("{CORE}agentKindVerifier");
        let class = format!("{CORE}TaskClassRefactor");
        let mut cases = vec![
            ("agent".to_string(), project_entry(&agent), 1),
            (
                "agent of a template".to_string(),
                project_entry(&instance),
                1,
            ),
            (
                "card with a capability".to_string(),
                project_component(&card(
                    AgentComponentKind::A2aAgentCard,
                    &["urn:vendor:summarize"],
                    &[("agent_kind", &kind_iri)],
                )),
                0,
            ),
            (
                "measured profile".to_string(),
                project_component(&profile(
                    Some(measured(ShellProficiency::Low, "run-1")),
                    Some(measured(StoppingBehaviour::StopsEarly, "run-1")),
                )),
                1,
            ),
        ];
        let mut kind = Some(AgentComponentKind::ModelProfile);
        while let Some(current) = kind {
            let (entry, warnings) = match current {
                AgentComponentKind::ModelProfile => (profile(None, None), 3),
                AgentComponentKind::GuardrailRule => (
                    card(
                        current,
                        &[],
                        &[("applies_to_class", &class), ("source_generation", "gen-1")],
                    ),
                    1,
                ),
                _ => {
                    let mut entry = card(AgentComponentKind::A2aAgentCard, &[], &[]);
                    entry.kind = current;
                    let warnings = u8::from(current == AgentComponentKind::A2aAgentCard);
                    (entry, warnings)
                }
            };
            cases.push((
                current.as_str().to_string(),
                project_component(&entry),
                usize::from(warnings),
            ));
            kind = next_kind(current);
        }

        let core = std::sync::Arc::new(medulla_graph_core::graph::GraphCore::new());
        for (name, triples, warnings) in cases {
            let reported = check_before_write_logged(
                &core,
                &[core.as_ref()],
                "tenant__tenant-a",
                &triples,
                &[],
                EntailmentFreshness::Fresh,
            )
            .unwrap_or_else(|refusal| panic!("{name}: {refusal} {}", refusal.details));
            assert_eq!(reported.added.len(), warnings, "{name}");
        }
    }
}
