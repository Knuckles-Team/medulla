# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: knowledge.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated, Literal

from pydantic import BaseModel, ConfigDict, Field

from .._shared import _EgOctets


class KnowledgeResultFamily(str, Enum):
    GRAPH = "graph"
    SQL = "sql"
    RDF = "rdf"
    VECTOR = "vector"
    TIME_SERIES = "time_series"
    JOB = "job"
    CROSS_MODAL = "cross_modal"


class KnowledgeStreamBatch(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    cursor: KnowledgeStreamCursor
    family: KnowledgeResultFamily
    payload: _EgOctets
    projection: KnowledgeStreamProjection
    schema_version: Annotated[int, Field(ge=0, le=65535)]


class KnowledgeStreamCursor(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    access_policy_ref: str
    batch_index: Annotated[int, Field(ge=0)]
    batch_size: Annotated[int, Field(ge=0)]
    derivation_ref: str
    evidence_set_ref: str
    exhausted: bool
    family: KnowledgeResultFamily
    integrity_ref: str
    placement_ref: str
    query_ref: str
    row_offset: Annotated[int, Field(ge=0)]
    schema_version: Annotated[int, Field(ge=0, le=65535)]
    snapshot_ref: str
    tenant_ref: str


class KnowledgeStreamProjection(str, Enum):
    ARROW_IPC = "arrow_ipc"


class KnowledgeStreamQueryGraph(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["graph"]
    label: str | None = None
    limit: Annotated[int, Field(ge=0)] | None = None


class KnowledgeStreamQuerySql(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["sql"]
    params_msgpack: _EgOctets = Field(default_factory=bytes)
    query: str


class KnowledgeStreamQueryRdf(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    base_iri: str | None = None
    family: Literal["rdf"]
    query: str
    type_convention: str | None = None


class KnowledgeStreamQueryVector(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["vector"]
    k: Annotated[int, Field(ge=0)]
    keywords: list[str] = Field(default_factory=list)
    query_embedding: list[float] = Field(default_factory=list)


class KnowledgeStreamQueryTimeSeries(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["time_series"]
    from_: int = Field(..., alias="from")
    series_id: str
    to: int


class KnowledgeStreamQueryJob(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["job"]
    job_id: str


class KnowledgeStreamQueryCrossModal(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["cross_modal"]
    text: str


KnowledgeStreamQuery = Annotated[
    KnowledgeStreamQueryGraph
    | KnowledgeStreamQuerySql
    | KnowledgeStreamQueryRdf
    | KnowledgeStreamQueryVector
    | KnowledgeStreamQueryTimeSeries
    | KnowledgeStreamQueryJob
    | KnowledgeStreamQueryCrossModal,
    Field(discriminator="family"),
]


class KnowledgeStreamRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    batch_size: Annotated[int, Field(ge=0)]
    cursor: KnowledgeStreamCursor | None = None
    projection: KnowledgeStreamProjection | None = None
    query: KnowledgeStreamQuery
    schema_version: Annotated[int, Field(ge=0, le=65535)]


class MethodKnowledgeStream(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["KnowledgeStream"]
    params: MethodKnowledgeStreamParams


class MethodKnowledgeStreamParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: KnowledgeStreamRequest
