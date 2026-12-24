# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: reasoning calls.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from typing import Annotated, Literal

from pydantic import BaseModel, ConfigDict, Field

from ..graph_schema import GraphSchemaTermKind
from .shared_base_1 import LatencyClass


class MethodRunTemporalRulesParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    text: str


class MethodRunTemporalRules(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["RunTemporalRules"]
    params: MethodRunTemporalRulesParams


class MethodSparql(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["Sparql"]
    params: MethodSparqlParams


class MethodSparqlVirtual(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["SparqlVirtual"]
    params: MethodSparqlVirtualParams


class MethodOwlReasonDistributed(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["OwlReasonDistributed"]
    params: MethodOwlReasonDistributedParams


class MethodOwlExplain(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["OwlExplain"]
    params: MethodOwlExplainParams


class MethodRunRules(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["RunRules"]
    params: MethodRunRulesParams


class MethodShaclValidate(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ShaclValidate"]
    params: MethodShaclValidateParams


class MethodOntologyInspect(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["OntologyInspect"]
    params: MethodOntologyInspectParams


class MethodIcvConfigure(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["IcvConfigure"]
    params: MethodIcvConfigureParams


class MethodShexValidate(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ShexValidate"]
    params: MethodShexValidateParams


class MethodGraphSchemaGet(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["GraphSchemaGet"]
    params: MethodGraphSchemaGetParams


class MethodGraphSchemaClasses(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["GraphSchemaClasses"]
    params: MethodGraphSchemaClassesParams


class MethodOntologyCanonicalHash(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["OntologyCanonicalHash"]
    params: MethodOntologyCanonicalHashParams


class MethodGraphSchemaGetParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    source_id: str


class MethodGraphSchemaClassesParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    cursor: str | None = None
    kind: GraphSchemaTermKind | None = None
    limit: Annotated[int, Field(ge=0)]


class MethodIcvConfigureParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graph: str | None = None
    inferences: bool = False
    mode: str
    shapes: str


class MethodOntologyInspectParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    documents: list[str] = Field(default_factory=list)
    source_ids: list[str] = Field(default_factory=list)


class MethodOwlExplainParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    ontology: str | None = None
    sub: str
    sup: str


class MethodOwlReasonDistributedParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    class_base: str | None = None
    graphs: list[str]
    min_confidence: float
    ontology: str | None = None
    target_class: str | None = None


class MethodRunRulesParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    derived_only: bool | None = None
    explain: bool | None = None
    max_steps: Annotated[int, Field(ge=0)] | None = None
    min_confidence: float | None = None
    ontology_ttl: str | None = None
    query_predicate: str | None = None
    rules: list[str] = Field(default_factory=list)


class MethodShaclValidateParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    data_graph: str | None = None
    data_graph_name: str | None = None
    data_triples: list[RdfTriple] | None = None
    shapes: str | None = None
    shapes_graph_name: str | None = None


class MethodShexValidateParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    data_graph: str | None = None
    schema_: str = Field(..., alias="schema")
    shape_map: MethodShexValidateParamsShapeMap = Field(default_factory=list)


class MethodSparqlParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    base_iri: str | None = None
    default_graph_uris: list[str] = Field(default_factory=list)
    explain: bool | None = None
    graph: str | None = None
    graph_media_type: str | None = None
    latency_class: LatencyClass | None = None
    named_graph_uris: list[str] = Field(default_factory=list)
    query: str
    requires_packs: list[str] = Field(default_factory=list)
    type_convention: str | None = None


class MethodSparqlVirtualParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    external_sources: list[ObdaExternalSource] = Field(default_factory=list)
    mapping: str
    query: str
    tables: list[str]


class ObdaExternalSource(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    dsn: str
    name: str
    table: str


class RdfObjectIri(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    iri: str
    kind: Literal["iri"]


class RdfObjectLiteral(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    datatype: str | None = None
    kind: Literal["literal"]
    language: str | None = None
    lexical: str


RdfObject = Annotated[
    RdfObjectIri | RdfObjectLiteral,
    Field(discriminator="kind"),
]


class RdfTriple(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    object: RdfObject
    predicate: str
    subject: str


class ShexNodeResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    conforms: bool
    node: str
    reason: str | None = None
    shape: str


class ShexValidationReport(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    conforms: bool
    results: list[ShexNodeResult]


GetRdfResult = str


MethodShexValidateParamsShapeMapItem = Annotated[
    list[str],
    Field(
        min_length=2,
        max_length=2,
    ),
]


MethodShexValidateParamsShapeMap = list[MethodShexValidateParamsShapeMapItem]


class MethodOntologyCanonicalHashParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    turtle: str


class OntologyCanonicalHashResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    hash: str
