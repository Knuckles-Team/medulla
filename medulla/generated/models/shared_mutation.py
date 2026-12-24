# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: shared mutation.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated, Literal

from pydantic import BaseModel, ConfigDict, Field

from .._shared import _EgOctets


class CommittedVersionGraph(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graph: CommittedVersionGraphBody


class CommittedVersionGraphBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    source: Annotated[int, Field(ge=0)]
    target: Annotated[int, Field(ge=0)]


class CommittedVersionNative(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    native: CommittedVersionNativeBody


class CommittedVersionNativeBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    source: Annotated[int, Field(ge=0)]
    target: Annotated[int, Field(ge=0)]


class DurabilityDomain(str, Enum):
    GRAPH_ROWS = "graph_rows"
    GRAPH_SNAPSHOT = "graph_snapshot"
    RDF_DATASET = "rdf_dataset"
    SQL_CATALOG = "sql_catalog"
    BLOB_STORE = "blob_store"
    KV_STORE = "kv_store"
    TIME_SERIES = "time_series"
    ANALYTICS_JOB = "analytics_job"
    SEMANTIC_INDEX = "semantic_index"
    BROKER = "broker"
    CROSS_MODAL = "cross_modal"
    MULTI_GRAPH = "multi_graph"
    LIFECYCLE = "lifecycle"
    CONTROL_PLANE = "control_plane"


class MutationOutboxIntent(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    headers: dict[str, str]
    key: str
    payload: _EgOctets
    topic: str


class MutationOutboxLease(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    attempt: Annotated[int, Field(ge=0)]
    consumer: str
    lease_epoch: Annotated[int, Field(ge=0)]
    lease_until_ms: Annotated[int, Field(ge=0)]
    record: MutationOutboxRecord


class MutationOutboxRecord(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    batch_id: str
    commit_sequence: Annotated[int, Field(ge=0)] | None = None
    committed_version: CommittedVersion
    created_at_ms: Annotated[int, Field(ge=0)]
    identity: MutationScopeIdentity
    intent: MutationOutboxIntent
    ordinal: Annotated[int, Field(ge=0)]
    schema_version: Annotated[int, Field(ge=0, le=65535)]


class MutationScopeGraph(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graph: LogicalName
    kind: Literal["graph"]


class MutationScopeNative(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    domain: DurabilityDomain
    kind: Literal["native"]
    resource: LogicalName


MutationScope = Annotated[
    MutationScopeGraph | MutationScopeNative,
    Field(discriminator="kind"),
]


class MutationScopeIdentity(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    identity_digest: MutationScopeDigest
    incarnation_id: IncarnationId
    scope: MutationScope
    tenant: ScopeTenantId


CommittedVersion = (
    str | CommittedVersionGraph | CommittedVersionNative | Literal["none"]
)


IncarnationId = str


LogicalName = str


MutationScopeDigest = Annotated[_EgOctets, Field(min_length=32, max_length=32)]


ScopeTenantId = str
