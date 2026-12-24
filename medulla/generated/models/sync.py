# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: sync.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from typing import Annotated, Literal

from pydantic import BaseModel, ConfigDict, Field

from .._shared import Digest256, _EgOctets
from .shared_base_1 import DocId, MemoryDocKind, RequestId


class MethodSyncMemorySnapshot(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["SyncMemorySnapshot"]
    params: MethodSyncMemorySnapshotParams


class MethodSyncMemorySnapshotStore(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["SyncMemorySnapshotStore"]
    params: MethodSyncMemorySnapshotStoreParams


class MethodSyncMemorySnapshotParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: SyncRequest
    stamp: SyncStamp | None = None


class MethodSyncMemorySnapshotStoreParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    plan: SnapshotPlan
    request: SyncRequest


class ResolutionKeepHead(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    resolution: Literal["keep_head"]


class ResolutionMerged(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    content: str
    content_digest: Digest256
    resolution: Literal["merged"]


class ResolutionTakeCandidate(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    resolution: Literal["take_candidate"]


class SyncActionAcknowledge(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    action: Literal["acknowledge"]
    content_digest: Digest256
    observation_generation: Annotated[int, Field(ge=0)]
    revision: Annotated[int, Field(ge=0)]


class SyncActionObserveFile(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    action: Literal["observe_file"]
    observed_digest: Digest256


class SyncActionResolve(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    action: Literal["resolve"]
    candidate_revision: Annotated[int, Field(ge=0)]
    expected_head_revision: Annotated[int, Field(ge=0)]
    resolution: Resolution


class SyncActionSubmit(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    action: Literal["submit"]
    content: str
    content_digest: Digest256
    expected_revision: Annotated[int, Field(ge=0)] | None = None


class SnapshotRowWrite(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    node_id: str
    properties_msgpack: _EgOctets


class SnapshotPlan(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    base_candidates: int
    base_revision: int | None = None
    writes: list[SnapshotRowWrite]


class SyncRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    action: SyncAction
    admit_receipt_digests: list[str] | None = None
    doc_id: DocId
    doc_kind: MemoryDocKind | None = None
    request_id: RequestId


class SyncStamp(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    actor: str
    committed_at_ms: Annotated[int, Field(ge=0)]
    graph_incarnation: str
    policy_digest: Digest256


Resolution = Annotated[
    ResolutionKeepHead | ResolutionTakeCandidate | ResolutionMerged,
    Field(discriminator="resolution"),
]


SyncAction = Annotated[
    SyncActionObserveFile
    | SyncActionSubmit
    | SyncActionResolve
    | SyncActionAcknowledge,
    Field(discriminator="action"),
]
