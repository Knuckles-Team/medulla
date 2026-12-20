//! The explanation and design vocabulary (MEDULLA-MEDIA-VOCAB-R001.103, R001.104): four classes
//! that reach the core entity, with the keys and properties the served reads depend on.

use crate::sdd_pack_support;
use medulla_graph_schema_sources::GraphSchemaSources;
use sdd_pack_support::{declared_and_parents, hierarchy, registered, KG};

const SOURCE: &str = "core:software@1";

const CLASSES: [&str; 4] = [
    "CodeExplanation",
    "CodeExplanationNote",
    "SkillSequence",
    "DesignArtifact",
];

const PROPERTIES: [&str; 27] = [
    "explains",
    "noteOf",
    "explanationText",
    "explanationAuthor",
    "explanationModel",
    "explanationCreatedAt",
    "noteSequence",
    "noteText",
    "noteCorrectionOf",
    "noteProvenanceRef",
    "explanationQueryDigest",
    "explanationRepositoryRevision",
    "explanationSteps",
    "explanationArtifactRef",
    "explanationArtifactDigest",
    "explanationArtifactManifest",
    "noteQueryDigest",
    "sequenceExecutorId",
    "sequenceRevision",
    "sequenceSkillIds",
    "sequenceAdmissionRef",
    "artifactRef",
    "artifactManifest",
    "artifactDigest",
    "artifactExecutionRef",
    "artifactSkillRevision",
    "artifactSourceRevision",
];

// spec: MEDULLA-MEDIA-VOCAB-R001.103
#[test]
fn explanation_classes_are_declared_and_reach_core() {
    let sources = GraphSchemaSources::default();
    let document = registered(&sources, SOURCE);
    let (declared, _) = declared_and_parents(&document);
    let hierarchy = hierarchy(&sources);
    for class in &CLASSES[..2] {
        let iri = format!("{KG}{class}");
        assert!(declared.contains(&iri), "class {class} is declared");
        assert!(hierarchy.reaches_core(&iri), "class {class} reaches core");
    }
    for property in PROPERTIES[..17].iter() {
        assert!(
            document.contains(&format!(":{property} a owl:")),
            "property {property} is declared"
        );
    }
}

// spec: MEDULLA-MEDIA-VOCAB-R001.104
#[test]
fn design_classes_are_declared_and_reach_core() {
    let sources = GraphSchemaSources::default();
    let document = registered(&sources, SOURCE);
    let (declared, _) = declared_and_parents(&document);
    let hierarchy = hierarchy(&sources);
    for class in &CLASSES[2..] {
        let iri = format!("{KG}{class}");
        assert!(declared.contains(&iri), "class {class} is declared");
        assert!(hierarchy.reaches_core(&iri), "class {class} reaches core");
    }
    for property in PROPERTIES[17..27].iter() {
        assert!(
            document.contains(&format!(":{property} a owl:")),
            "property {property} is declared"
        );
    }
}
