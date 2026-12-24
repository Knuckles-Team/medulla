# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: batch.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from typing import Annotated, Literal

from pydantic import BaseModel, ConfigDict, Field

from .._shared import _EgOctets


class MethodBatch(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["Batch"]
    params: MethodBatchParams


class BatchOperationClaimNext(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    label: str
    op: Literal["ClaimNext"]
    updates_msgpack: _EgOctets


class BatchOperationCompareAndSetNodeFields(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    conditions_msgpack: _EgOctets
    node_id: str
    op: Literal["CompareAndSetNodeFields"]
    updates_msgpack: _EgOctets


class BatchOperationCreateNodeIfAbsent(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    node_id: str
    op: Literal["CreateNodeIfAbsent"]
    properties_msgpack: _EgOctets


class BatchOperationGetNodeProperties(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    node_id: str
    op: Literal["GetNodeProperties"]


class BatchOperationReinforce(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    node_id: str
    now_ms: Annotated[int, Field(ge=0)]
    op: Literal["Reinforce"]
    weight: float


class MethodBatchParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    operations: list[BatchOperation]


BatchOperation = Annotated[
    BatchOperationCreateNodeIfAbsent
    | BatchOperationCompareAndSetNodeFields
    | BatchOperationClaimNext
    | BatchOperationReinforce
    | BatchOperationGetNodeProperties,
    Field(discriminator="op"),
]
