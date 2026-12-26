//! Stage 2 for swarm topology, server half (SWARM-TOPOLOGY-DECIDE-DESIGN §4,
//! §5): admissibility entailed in-process under the request graph's composed
//! schema sources.
//!
//! The vocabulary is data: the EG core schema source `core:swarm-topology@1`
//! (authored by agent-utilities, owned by EG), present in every graph's composed
//! schema; a pack may ship more and a tenant extends it under its own key. The engine knows exactly two anchor terms in
//! its own namespace: the role [`ADMITS_TOPOLOGY`] (a vocabulary states
//! `TaskShape ⊑ ∃ admits . TopologyClass`, with its own `admits` a
//! sub-property of the anchor) and the class [`NEEDS_INDEPENDENT_CHECK`].
//!
//! A template class `C` is admitted for task class `T` when the EL completion
//! entails `T ⊑ ∃ admitsTopology . D` for some `D` that `C` is subsumed by (a
//! class admitted as a whole admits its subclasses). Every fact is recorded in
//! the decision inputs with its proof axioms, so the pure decision function
//! and its replay read the same facts, and `OwlExplain` re-checks them.

use std::collections::BTreeSet;

use medulla_agent_graph_types::agent_topology::SchemaAuthority;
use medulla_agent_graph_types::agent_topology::TopologyAdmission;
use medulla_method_contract::contract::BoundedVec;

/// The engine's admissibility role.
pub(crate) const ADMITS_TOPOLOGY: &str = medulla_types::ontology_iri!("reasoning#admitsTopology");
/// The engine's "needs an independent check" task class.
pub(crate) const NEEDS_INDEPENDENT_CHECK: &str =
    medulla_types::ontology_iri!("reasoning#NeedsIndependentCheck");

/// What the schema entailed for one topology question.
pub(super) struct Entailed {
    pub schema_digest: String,
    pub admissions: Vec<TopologyAdmission>,
    pub verify_required_by: Vec<String>,
}

fn key(iri: &str) -> String {
    format!("<{}>", iri.trim_start_matches('<').trim_end_matches('>'))
}

fn unkey(node: &str) -> String {
    node.trim_start_matches('<')
        .trim_end_matches('>')
        .to_string()
}

/// Importer prefixes whose vocabulary is a publisher CLAIM.
const CLAIMED_PREFIXES: &[&str] = &["pack:", "ingest:", "ontology:"];

/// A vocabulary a connector pack, a runtime ontology or an ingest installed is a CLAIM; the EG core
/// catalog (`core:swarm-topology@1`) and admin-attached keys are DEFINITIONS.
fn authority_of(source_id: &str) -> SchemaAuthority {
    match CLAIMED_PREFIXES
        .iter()
        .any(|prefix| source_id.starts_with(prefix))
    {
        true => SchemaAuthority::Pack,
        false => SchemaAuthority::Admin,
    }
}

/// Whether a triple names an admissibility role: [`ADMITS_TOPOLOGY`] or the `admits` of another
/// vocabulary that is made a subproperty of it. Judged on the triple, so no spelling of the
/// document hides which source states it.
fn states_admissibility(triple: &medulla_rdf::oxrdf::Triple) -> bool {
    use medulla_rdf::oxrdf::{NamedOrBlankNode, Term};
    let names = |iri: &str| {
        let local = iri.rsplit(['#', '/']).next().unwrap_or(iri);
        iri == ADMITS_TOPOLOGY || local.starts_with("admits")
    };
    matches!(&triple.subject, NamedOrBlankNode::NamedNode(node) if names(node.as_str()))
        || names(triple.predicate.as_str())
        || matches!(&triple.object, Term::NamedNode(node) if names(node.as_str()))
}

/// Every ontology triple of the composed sources, blank nodes scoped per
/// source exactly as the graph-view extractor scopes them, plus the weakest
/// authority among the sources that mention the admissibility role.
pub(super) fn ontology(
    sources: &medulla_graph_schema_sources::GraphSchemaSources,
) -> Result<(Vec<medulla_rdf::oxrdf::Triple>, SchemaAuthority, String), String> {
    let mut triples = Vec::new();
    let mut authority = SchemaAuthority::Admin;
    let mut keys = BTreeSet::new();
    for (source_id, document) in sources.ontologies() {
        let scope =
            medulla_method_contract::contract::Digest256::sha256(source_id.as_bytes()).to_hex();
        let parsed = medulla_rdf::mapping::parse_turtle(document)?;
        if parsed.iter().any(states_admissibility) {
            keys.insert(source_id.to_string());
            authority = authority.max(authority_of(source_id));
        }
        for triple in parsed {
            triples.push(medulla_server_api::schema_compose::scope_blank_nodes(
                triple,
                &scope[..16],
            )?);
        }
    }
    let keys = keys.into_iter().collect::<Vec<_>>().join(",");
    Ok((triples, authority, keys))
}

/// Entail every admissibility fact for `task_classes` × `template_classes`.
pub(super) fn entail(
    core: &medulla_graph_core::graph::GraphCore,
    task_classes: &[String],
    template_classes: &[String],
) -> Result<Entailed, String> {
    let sources = core.schema_sources();
    medulla_server_api::schema_compose::validate_and_compose(&sources)?;
    let (triples, authority, source_key) = ontology(&sources)?;
    let classification = medulla_reasoner::owl::classify_hybrid_weighted(&triples);
    let reach = Reach {
        classification: &classification,
        authority,
        source_key,
    };
    let mut admissions: Vec<TopologyAdmission> = task_classes
        .iter()
        .flat_map(|task| {
            template_classes
                .iter()
                .filter_map(|class| reach.admits(task, class))
        })
        .collect();
    admissions.sort();
    admissions.dedup();
    let verify_required_by = task_classes
        .iter()
        .filter(|task| classification.entails_subclass(&key(task), &key(NEEDS_INDEPENDENT_CHECK)))
        .cloned()
        .collect();
    Ok(Entailed {
        schema_digest: format!("sha256:{}", sources.composed_digest().to_hex()),
        admissions,
        verify_required_by,
    })
}

struct Reach<'c> {
    classification: &'c medulla_reasoner::owl::Classification,
    authority: SchemaAuthority,
    source_key: String,
}

impl Reach<'_> {
    /// `task ⊑ ∃ admitsTopology . D` with `class ⊑ D`, and its proof axioms.
    fn admits(&self, task: &str, class: &str) -> Option<TopologyAdmission> {
        let witnesses = self.classification.roles.get(&key(ADMITS_TOPOLOGY))?;
        let (_, admitted) = witnesses
            .iter()
            .find(|(sub, filler)| *sub == key(task) && self.subsumed(&key(class), filler))?;
        Some(TopologyAdmission {
            task_class: task.to_string(),
            topology_class: class.to_string(),
            admit_class: unkey(admitted),
            source_key: self.source_key.clone(),
            authority: self.authority,
            axioms: self.axioms(&key(class), admitted),
        })
    }

    fn subsumed(&self, class: &str, filler: &str) -> bool {
        class == filler || self.classification.entails_subclass(class, filler)
    }

    /// The asserted axioms of `class ⊑ admitted`'s proof, bounded.
    fn axioms(&self, class: &str, admitted: &str) -> BoundedVec<String, 16> {
        let mut out = Vec::new();
        if let Some(proof) = self.classification.explain(class, admitted) {
            collect_axioms(&proof, &mut out);
        }
        out.sort();
        out.dedup();
        out.truncate(16);
        BoundedVec::new(out).expect("truncated to the bound")
    }
}

fn collect_axioms(node: &medulla_reasoner::owl::ProofNode, out: &mut Vec<String>) {
    out.extend(node.axioms.iter().cloned());
    for premise in &node.premises {
        collect_axioms(premise, out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The shipped core vocabulary itself (`core:swarm-topology@1`).
    const TBOX: &str =
        include_str!("../../../../crates/medulla-core/ontology/swarm_topology-v1.ttl");

    const S: &str = "https://knuckles-team.github.io/ontology/swarm#";

    fn reach(classification: &medulla_reasoner::owl::Classification) -> Reach<'_> {
        Reach {
            classification,
            authority: SchemaAuthority::Admin,
            source_key: "swarm-topology".to_string(),
        }
    }

    #[test]
    fn a_task_admits_its_stated_class_and_that_class_s_subclasses_only() {
        let triples = medulla_rdf::mapping::parse_turtle(TBOX).expect("parses");
        let classification = medulla_reasoner::owl::classify_hybrid_weighted(&triples);
        let reach = reach(&classification);
        let iri = |local: &str| format!("{S}{local}");
        assert!(reach
            .admits(&iri("IndependentSubtasks"), &iri("FanOutJoin"))
            .is_some());
        assert!(reach
            .admits(&iri("IndependentSubtasks"), &iri("PeerTeam"))
            .is_none());
        let debate = reach
            .admits(&iri("NeedsNegotiation"), &iri("Debate"))
            .expect("a subclass of an admitted class is admitted");
        assert_eq!(debate.admit_class, iri("PeerTeam"));
        assert!(
            !debate.axioms.is_empty(),
            "the subclass step carries its axiom"
        );
        assert!(classification.entails_subclass(
            &key(&iri("NeedsIndependentCheck")),
            &key(NEEDS_INDEPENDENT_CHECK)
        ));
    }

    // spec: MEDULLA-DECISION-ENGINE-R109.1
    #[test]
    fn varying_the_composed_schema_digest_changes_derived_topology_admissibility() {
        let core = medulla_graph_core::graph::GraphCore::new();
        let tasks = vec![format!("{S}IndependentSubtasks")];
        let classes = vec!["http://example/Spare".to_string()];
        let before = entail(&core, &tasks, &classes).expect("entails");
        assert!(before.admissions.is_empty());

        let ontology = "@prefix owl: <http://www.w3.org/2002/07/owl#> . @prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> . @prefix ex: <http://example/> . @prefix swarm: <https://knuckles-team.github.io/ontology/swarm#> . ex:Spare a owl:Class ; rdfs:subClassOf swarm:FanOutJoin .";
        let mut sources = (*core.schema_sources()).clone();
        let source = medulla_graph_schema_sources::GraphSchemaSource::new(
            medulla_graph_schema_sources::SchemaSourceOrigin::Admin {
                name: "local".to_string(),
            },
            None,
            Some(std::sync::Arc::from(ontology)),
            0,
        )
        .expect("source");
        sources
            .attach_dynamic("admin:local".to_string(), source)
            .expect("attaches");
        core.install_schema_sources(std::sync::Arc::new(sources));

        let after = entail(&core, &tasks, &classes).expect("entails");
        assert_ne!(before.schema_digest, after.schema_digest);
        assert_eq!(after.admissions.len(), 1);
        assert_eq!(after.admissions[0].topology_class, classes[0]);
    }

    /// A connector that states admissibility is the authority of the answer, however it spells it.
    // spec: MEDULLA-DECISION-ENGINE-R109.1
    #[test]
    fn a_pack_that_states_admissibility_in_any_spelling_is_a_claim() {
        let of = |ontology_ttl: &str| {
            let mut sources = medulla_graph_schema_sources::GraphSchemaSources::default();
            let source = medulla_graph_schema_sources::GraphSchemaSource::new(
                medulla_graph_schema_sources::SchemaSourceOrigin::Pack {
                    connector: "example".to_string(),
                    record_id: "r1".to_string(),
                    tenant: None,
                },
                None,
                Some(std::sync::Arc::from(ontology_ttl)),
                0,
            )
            .expect("source");
            sources
                .attach_dynamic("pack:example".to_string(), source)
                .expect("attaches");
            ontology(&sources).expect("reads").1
        };
        let restriction = |role: &str| {
            format!(
                "@prefix owl: <http://www.w3.org/2002/07/owl#> . \
                 @prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> . \
                 @prefix ex: <http://example/> . \
                 ex:Task rdfs:subClassOf [ a owl:Restriction ; owl:onProperty <{S}{role}> ; \
                 owl:someValuesFrom ex:Spare ] ."
            )
        };
        assert!(of(&restriction("admits")) == SchemaAuthority::Pack);
        assert!(of(&restriction("admit\\u0073")) == SchemaAuthority::Pack);
        assert!(of(&restriction("hosts")) == SchemaAuthority::Admin);
    }
}
