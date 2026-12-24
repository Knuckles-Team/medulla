# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: served.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated, Literal

from pydantic import BaseModel, ConfigDict, Field

from .._shared import _EgOctets


class MethodServedModality(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ServedModality"]
    params: MethodServedModalityParams


class MethodServedModalityParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: ServedModalityOp


class ServedModalityIngestItem(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    bundle_msgpack: _EgOctets
    expected_version: Annotated[int, Field(ge=0)] | None = None
    idempotency_ref: str
    source_bytes: _EgOctets
    target_occurrence_id: str


class ServedModalityKind(str, Enum):
    DOCUMENT = "document"
    IMAGE = "image"
    AUDIO = "audio"
    VIDEO = "video"


class ServedModalityOpAuthority(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    operation: Literal["authority"]


class ServedModalityOpIngest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    bundle_msgpack: _EgOctets
    expected_version: Annotated[int, Field(ge=0)] | None = None
    idempotency_ref: str
    modality: ServedModalityKind
    operation: Literal["ingest"]
    source_bytes: _EgOctets
    target_occurrence_id: str


class ServedModalityOpIngestStream(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    items: list[ServedModalityIngestItem]
    modality: ServedModalityKind
    operation: Literal["ingest_stream"]


class ServedModalityOpQuery(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    after_occurrence_id: str | None = None
    include_cold: bool | None = None
    limit: Annotated[int, Field(ge=0)] | None = None
    modality: ServedModalityKind
    operation: Literal["query"]
    segment_kind: ServedSegmentKind | None = None


class ServedModalityOpNativeQuery(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    after_occurrence_id: str | None = None
    include_cold: bool | None = None
    limit: Annotated[int, Field(ge=0)] | None = None
    operation: Literal["native_query"]
    predicate: ServedNativePredicate


class ServedModalityOpDelete(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    expected_version: Annotated[int, Field(ge=0)]
    idempotency_ref: str
    modality: ServedModalityKind
    occurrence_id: str
    operation: Literal["delete"]


class ServedModalityOpMoveToCold(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    modality: ServedModalityKind
    occurrence_id: str
    operation: Literal["move_to_cold"]


class ServedModalityOpRestore(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    modality: ServedModalityKind
    occurrence_id: str
    operation: Literal["restore"]


class ServedModalityOpEvents(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    after_sequence: Annotated[int, Field(ge=0)] | None = None
    limit: Annotated[int, Field(ge=0)] | None = None
    modality: ServedModalityKind
    operation: Literal["events"]


class ServedModalityOpStats(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    modality: ServedModalityKind
    operation: Literal["stats"]


class ServedModalityOpCollectTombstones(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    modality: ServedModalityKind
    operation: Literal["collect_tombstones"]
    through_event_sequence: Annotated[int, Field(ge=0)]


class ServedModalityOpCapabilities(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    modality: ServedModalityKind
    operation: Literal["capabilities"]


ServedModalityOp = Annotated[
    ServedModalityOpAuthority
    | ServedModalityOpIngest
    | ServedModalityOpIngestStream
    | ServedModalityOpQuery
    | ServedModalityOpNativeQuery
    | ServedModalityOpDelete
    | ServedModalityOpMoveToCold
    | ServedModalityOpRestore
    | ServedModalityOpEvents
    | ServedModalityOpStats
    | ServedModalityOpCollectTombstones
    | ServedModalityOpCapabilities,
    Field(discriminator="operation"),
]


class ServedNativePredicateDocumentLexical(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    page: Annotated[int, Field(ge=0)] | None = None
    predicate: Literal["document_lexical"]
    term: str


class ServedNativePredicateImageRegion(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    height: float
    predicate: Literal["image_region"]
    width: float
    x: float
    y: float


class ServedNativePredicateImagePerceptualHash(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    hash: Annotated[int, Field(ge=0)]
    maximum_distance: Annotated[int, Field(ge=0, le=255)]
    predicate: Literal["image_perceptual_hash"]


class ServedNativePredicateAudioWindow(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    end_ms: Annotated[int, Field(ge=0)]
    minimum_rms: float
    predicate: Literal["audio_window"]
    start_ms: Annotated[int, Field(ge=0)]


class ServedNativePredicateVideoWindow(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    end_ms: Annotated[int, Field(ge=0)]
    keyframes_only: bool
    predicate: Literal["video_window"]
    start_ms: Annotated[int, Field(ge=0)]


ServedNativePredicate = Annotated[
    ServedNativePredicateDocumentLexical
    | ServedNativePredicateImageRegion
    | ServedNativePredicateImagePerceptualHash
    | ServedNativePredicateAudioWindow
    | ServedNativePredicateVideoWindow,
    Field(discriminator="predicate"),
]


class ServedSegmentKind(str, Enum):
    PAGE = "page"
    PARAGRAPH = "paragraph"
    TABLE = "table"
    ROW = "row"
    REGION = "region"
    AUDIO_RANGE = "audio_range"
    VIDEO_SHOT = "video_shot"
    FRAME_RANGE = "frame_range"
    TIME_WINDOW = "time_window"
    CODE_SYMBOL = "code_symbol"
    TRACE_SPAN = "trace_span"
