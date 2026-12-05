//! Declared results of the `reasoning` contract domain.

#[cfg(feature = "sparql")]
// MEDULLA-CONTRACT-R076.3 row 8: the support types moved into this crate.
use crate::support_01::SparqlResult;
#[cfg(feature = "owl")]
use crate::support_01::{OwlExplainResult, OwlReasonResult};
use medulla_catalog_types::{
    graph_schema::GraphSchemaClassesView, graph_schema::GraphSchemaCommitted,
    graph_schema::GraphSchemaSourceDocumentsView, graph_schema::GraphSchemaSourcesView,
};
use medulla_query_types::derived_fact::RunTemporalRulesResult;
use medulla_query_types::rdf_report::{
    IcvViolationsView, RuleReasonResponse, ShaclValidationReport, ShexValidationReport,
};
use medulla_types::types::DatalogReasoningResult;
use {
    medulla_catalog_source_types::ontology_inspection::OntologyCanonicalHashResult,
    medulla_catalog_source_types::ontology_inspection::OntologyInspection,
};

method_results! {
    visit_reasoning;
    IcvConfigure(IcvConfigure) => Bool<bool>;
    IcvViolations(IcvViolations) => Json<IcvViolationsView>;
    // One body for every op: `GraphSchema` declares no per-op markers, so the
    // attach, attach-pack and detach paths all answer the committed view.
    GraphSchema(GraphSchema) => Raw<GraphSchemaCommitted>;
    GraphSchemaList(GraphSchemaList) => Raw<GraphSchemaSourcesView>;
    GraphSchemaGet(GraphSchemaGet) => Raw<GraphSchemaSourceDocumentsView>;
    GraphSchemaClasses(GraphSchemaClasses) => Raw<GraphSchemaClassesView>;
    RunDatalogReasoning(RunDatalogReasoning) => Json<DatalogReasoningResult>;
    RunTemporalRules(RunTemporalRules) => Json<RunTemporalRulesResult>;
    // The graph serialized as an N-Triples document.
    GetRdf(GetRdf) => Raw<String>;
    #[cfg(feature = "sparql")]
    Sparql(Sparql) => Raw<SparqlResult>;
    #[cfg(feature = "sparql")]
    SparqlVirtual(SparqlVirtual) => Raw<SparqlResult>;
    #[cfg(feature = "owl")]
    OwlReason(OwlReason) => Raw<OwlReasonResult>;
    #[cfg(feature = "owl")]
    OwlReasonDistributed(OwlReasonDistributed) => Raw<OwlReasonResult>;
    #[cfg(feature = "owl")]
    OwlExplain(OwlExplain) => Raw<OwlExplainResult>;
    RunRules(RunRules) => Raw<RuleReasonResponse>;
    ShaclValidate(ShaclValidate) => Json<ShaclValidationReport>;
    OntologyInspect(OntologyInspect) => Json<OntologyInspection>;
    OntologyCanonicalHash(OntologyCanonicalHash) => Json<OntologyCanonicalHashResult>;
    ShexValidate(ShexValidate) => Json<ShexValidationReport>;
}
