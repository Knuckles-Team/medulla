# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: evidence.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from typing import Annotated, Literal

from pydantic import BaseModel, ConfigDict, Field


class EvidenceAddressWireCharacterRange(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    end: Annotated[int, Field(ge=0)]
    kind: Literal["character_range"]
    start: Annotated[int, Field(ge=0)]


class EvidenceAddressWireTableCellRange(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    col_end: Annotated[int, Field(ge=0)]
    col_start: Annotated[int, Field(ge=0)]
    kind: Literal["table_cell_range"]
    row_end: Annotated[int, Field(ge=0)]
    row_start: Annotated[int, Field(ge=0)]


class EvidenceAddressWireImageRegion(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    height: float
    kind: Literal["image_region"]
    width: float
    x: float
    y: float


class EvidenceAddressWirePageRegion(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    height: float
    kind: Literal["page_region"]
    page: Annotated[int, Field(ge=0)]
    width: float
    x: float
    y: float


class EvidenceAddressWireAudioRange(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    end_ms: Annotated[int, Field(ge=0)]
    kind: Literal["audio_range"]
    start_ms: Annotated[int, Field(ge=0)]


class EvidenceAddressWireVideoTimeRange(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    end_ms: Annotated[int, Field(ge=0)]
    kind: Literal["video_time_range"]
    start_ms: Annotated[int, Field(ge=0)]


class EvidenceAddressWireFrameRange(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    end_frame: Annotated[int, Field(ge=0)]
    kind: Literal["frame_range"]
    start_frame: Annotated[int, Field(ge=0)]


class EvidenceAddressWireMetricWindow(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    end_ms: Annotated[int, Field(ge=0)]
    kind: Literal["metric_window"]
    start_ms: Annotated[int, Field(ge=0)]


class EvidenceAddressWirePoint(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["point"]
    x: float
    y: float


class EvidenceAddressWireRowVersion(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["row_version"]
    row_ref: str
    version: Annotated[int, Field(ge=0)]


class EvidenceAddressWireCodeSymbol(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    end_line: Annotated[int, Field(ge=0)]
    kind: Literal["code_symbol"]
    revision_ref: str
    start_line: Annotated[int, Field(ge=0)]
    symbol_ref: str


class EvidenceAddressWireTraceSpan(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["trace_span"]
    span_ref: str
    trace_ref: str


EvidenceAddressWire = Annotated[
    EvidenceAddressWireCharacterRange
    | EvidenceAddressWireTableCellRange
    | EvidenceAddressWireImageRegion
    | EvidenceAddressWirePageRegion
    | EvidenceAddressWireAudioRange
    | EvidenceAddressWireVideoTimeRange
    | EvidenceAddressWireFrameRange
    | EvidenceAddressWireMetricWindow
    | EvidenceAddressWirePoint
    | EvidenceAddressWireRowVersion
    | EvidenceAddressWireCodeSymbol
    | EvidenceAddressWireTraceSpan,
    Field(discriminator="kind"),
]


class EvidenceCitationWire(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    evidence_id: str
    kind: str
    locus: EvidenceLocusWire
    resolved: ResolvedArtifactWire | None = None


class EvidenceLocusWire(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    address: EvidenceAddressWire
    derivation_ref: str
    id: str
    policy_ref: str
    subject: EvidenceResourceWire


class EvidenceResourceWireArtifact(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    id: str
    kind: Literal["artifact"]


class EvidenceResourceWireOccurrence(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    id: str
    kind: Literal["occurrence"]


class EvidenceResourceWireRendition(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    id: str
    kind: Literal["rendition"]


class EvidenceResourceWireSegment(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    id: str
    kind: Literal["segment"]


class EvidenceResourceWireFeature(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    id: str
    kind: Literal["feature"]


class EvidenceResourceWireEvidenceLocus(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    id: str
    kind: Literal["evidence_locus"]


EvidenceResourceWire = Annotated[
    EvidenceResourceWireArtifact
    | EvidenceResourceWireOccurrence
    | EvidenceResourceWireRendition
    | EvidenceResourceWireSegment
    | EvidenceResourceWireFeature
    | EvidenceResourceWireEvidenceLocus,
    Field(discriminator="kind"),
]


class ExplainEvidenceResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    citations: list[EvidenceCitationWire]


class ResolvedArtifactWire(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    blob_ref: str | None = None
    excerpt: str | None = None
    kind: str
    note: str | None = None
    reason: str | None = None
    subject_ref: str
