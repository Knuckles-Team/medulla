# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: lineage quarantine.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from typing import Annotated, Literal

from pydantic import BaseModel, ConfigDict, Field


class LineageIngestReceipt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    edges: Annotated[int, Field(ge=0)]
    envelope_id: str
    quarantined: Annotated[int, Field(ge=0)]
    received: Annotated[int, Field(ge=0)]
    replayed: Annotated[int, Field(ge=0)]
    column_edges: Annotated[int, Field(ge=0, le=4294967295)] = 0
    column_gaps: list[LineageGap] = Field(default_factory=list)
    quarantine: list[QuarantinedLineageEvent] = Field(default_factory=list)


class LineageGap(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    output: str
    reason: str


class QuarantinedLineageEvent(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    event_id: str
    payload_digest: str
    reason: LineageQuarantineReason


class LineageQuarantineReasonMalformedDatasetRef(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["malformed_dataset_ref"]
    detail: str


class LineageQuarantineReasonNoInputsOrOutputs(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["no_inputs_or_outputs"]


class LineageQuarantineReasonSqlUnparseable(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["sql_unparseable"]
    detail: str


class LineageQuarantineReasonSqlTooLarge(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["sql_too_large"]


LineageQuarantineReason = Annotated[
    LineageQuarantineReasonMalformedDatasetRef
    | LineageQuarantineReasonNoInputsOrOutputs
    | LineageQuarantineReasonSqlUnparseable
    | LineageQuarantineReasonSqlTooLarge,
    Field(discriminator="kind"),
]
