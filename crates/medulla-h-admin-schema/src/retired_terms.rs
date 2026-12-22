//! The class and property IRIs a release renamed or merged, and what replaced each one.
//!
//! Two readers share the table: the namespace migration rewrites stored data with it, and a
//! connector pack that names a retired term is read as if it named the current one
//! (`admin::connector_pack::admitted`).
//!
//! medulla-rename-codemod: keep-old-names (this module must name the retired terms; the rename
//! codemod skips files carrying this marker).

/// Every retired class IRI under the one ontology base and the IRI that replaces
/// it (MEDULLA-TYPED-PACKS-R105.10.3: one local name per class across the core
/// namespaces). A class whose name repeated a core class's name is renamed in its
/// own namespace, or merged into the core class when it is the same concept. Each
/// entry is a whole IRI: it matches only when no name character follows it.
pub const RETIRED_TERMS: &[(&str, &str)] = &[
    (
        medulla_types::ontology_iri!("catalog#GlossaryTerm"),
        medulla_types::ontology_iri!("catalog#CatalogGlossaryTerm"),
    ),
    (
        medulla_types::ontology_iri!("catalog#Person"),
        medulla_types::ontology_iri!("catalog#PersonAsset"),
    ),
    (
        medulla_types::ontology_iri!("catalog#Role"),
        medulla_types::ontology_iri!("catalog#RoleAsset"),
    ),
    (
        medulla_types::ontology_iri!("catalog#Service"),
        medulla_types::ontology_iri!("catalog#ServiceAsset"),
    ),
    (
        medulla_types::ontology_iri!("catalog#Team"),
        medulla_types::ontology_iri!("catalog#TeamAsset"),
    ),
    (
        medulla_types::ontology_iri!("catalog#WorkflowDefinition"),
        medulla_types::ontology_iri!("catalog#WorkflowDefinitionAsset"),
    ),
    (
        medulla_types::ontology_iri!("catalog#WorkflowStep"),
        medulla_types::ontology_iri!("catalog#WorkflowStepAsset"),
    ),
    (
        medulla_types::ontology_iri!("catalog#Product"),
        medulla_types::ontology_iri!("catalog#ProductAsset"),
    ),
    (
        medulla_types::ontology_iri!("catalog#Metric"),
        medulla_types::ontology_iri!("catalog#MetricAsset"),
    ),
    (
        medulla_types::ontology_iri!("catalog#Article"),
        medulla_types::ontology_iri!("catalog#ArticleAsset"),
    ),
    (
        medulla_types::ontology_iri!("catalog#ChangeRequest"),
        medulla_types::ontology_iri!("catalog#CatalogChangeRequest"),
    ),
    (
        medulla_types::ontology_iri!("connector-pack#AccessPolicy"),
        medulla_types::ontology_iri!("connector-pack#IngestAccessPolicy"),
    ),
    (
        medulla_types::ontology_iri!("connector-pack#Feature"),
        medulla_types::ontology_iri!("connector-pack#SurfaceFeature"),
    ),
    (
        medulla_types::ontology_iri!("connector-pack#Prompt"),
        medulla_types::ontology_iri!("connector-pack#SurfacePrompt"),
    ),
    (
        medulla_types::ontology_iri!("connector-pack#Skill"),
        medulla_types::ontology_iri!("connector-pack#SurfaceSkill"),
    ),
    (
        medulla_types::ontology_iri!("connector-pack#SourceObject"),
        medulla_types::ontology_iri!("connector-pack#SourceObjectMapping"),
    ),
    (
        medulla_types::ontology_iri!("connector-pack#Tool"),
        medulla_types::ontology_iri!("connector-pack#SurfaceTool"),
    ),
    (
        medulla_types::ontology_iri!("data-platform#AccessPolicy"),
        medulla_types::ontology_iri!("data-platform#NamedAccessPolicy"),
    ),
    (
        medulla_types::ontology_iri!("data-platform#Model"),
        medulla_types::ontology_iri!("data-platform#TrainedModel"),
    ),
    (
        medulla_types::ontology_iri!("data-platform#Partition"),
        medulla_types::ontology_iri!("data-platform#TopicPartition"),
    ),
    (
        medulla_types::ontology_iri!("data-platform#Topic"),
        medulla_types::ontology_iri!("data-platform#StreamTopic"),
    ),
    (
        medulla_types::ontology_iri!("downtime-work#Budget"),
        medulla_types::ontology_iri!("downtime-work#ResourceBudget"),
    ),
    (
        medulla_types::ontology_iri!("identity-metadata#Preference"),
        medulla_types::ontology_iri!("identity-metadata#ScopedPreference"),
    ),
    (
        medulla_types::ontology_iri!("infrastructure#Deployment"),
        medulla_types::ontology_iri!("infrastructure#DeploymentWorkload"),
    ),
    (
        medulla_types::ontology_iri!("sdd-spec#Goal"),
        medulla_types::ontology_iri!("sdd-spec#DeliveryGoal"),
    ),
    (
        medulla_types::ontology_iri!("sdd-spec#Phase"),
        medulla_types::ontology_iri!("sdd-spec#DeliveryPhase"),
    ),
    (
        medulla_types::ontology_iri!("sdd-spec#Requirement"),
        medulla_types::ontology_iri!("sdd-spec#RequirementRow"),
    ),
    (
        medulla_types::ontology_iri!("sdd-spec#Spec"),
        medulla_types::ontology_iri!("sdd-spec#SpecFolder"),
    ),
    (
        medulla_types::ontology_iri!("sdd-spec#Task"),
        medulla_types::ontology_iri!("sdd-spec#TaskLine"),
    ),
    (
        medulla_types::ontology_iri!("data-platform#Collection"),
        medulla_types::ontology_iri!("core#DocumentCollection"),
    ),
    (
        medulla_types::ontology_iri!("data-platform#Column"),
        medulla_types::ontology_iri!("core#Column"),
    ),
    (
        medulla_types::ontology_iri!("data-platform#Database"),
        medulla_types::ontology_iri!("core#Database"),
    ),
    (
        medulla_types::ontology_iri!("data-platform#Dataset"),
        medulla_types::ontology_iri!("core#Dataset"),
    ),
    (
        medulla_types::ontology_iri!("data-platform#Schema"),
        medulla_types::ontology_iri!("core#Schema"),
    ),
    (
        medulla_types::ontology_iri!("data-platform#Table"),
        medulla_types::ontology_iri!("core#Table"),
    ),
    (
        medulla_types::ontology_iri!("infrastructure#Incident"),
        medulla_types::ontology_iri!("core#Incident"),
    ),
    // MEDULLA-MACHINE-R001.2, R003.3: one machine class and one set of hardware part terms in
    // the core namespace. The three host classes merge into `core#Machine`; the duplicate
    // interface, accelerator and interface-link terms move to their core counterparts.
    (
        medulla_types::ontology_iri!("infrastructure#Host"),
        medulla_types::ontology_iri!("core#Machine"),
    ),
    (
        medulla_types::ontology_iri!("core#InfrastructureHost"),
        medulla_types::ontology_iri!("core#Machine"),
    ),
    (
        medulla_types::ontology_iri!("core#HardwareNode"),
        medulla_types::ontology_iri!("core#Machine"),
    ),
    (
        medulla_types::ontology_iri!("infrastructure#NetworkInterface"),
        medulla_types::ontology_iri!("core#NetworkInterface"),
    ),
    (
        medulla_types::ontology_iri!("infrastructure#GPUAccelerator"),
        medulla_types::ontology_iri!("core#Accelerator"),
    ),
    (
        medulla_types::ontology_iri!("infrastructure#hasInterface"),
        medulla_types::ontology_iri!("core#hasNetworkInterface"),
    ),
];

/// The current IRI of a retired term, or `None` when `iri` is not retired.
pub fn current_term(iri: &str) -> Option<&'static str> {
    static CURRENT: std::sync::OnceLock<std::collections::HashMap<&'static str, &'static str>> =
        std::sync::OnceLock::new();
    CURRENT
        .get_or_init(|| RETIRED_TERMS.iter().copied().collect())
        .get(iri)
        .copied()
}
