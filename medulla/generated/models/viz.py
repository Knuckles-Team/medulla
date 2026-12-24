# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: viz.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated, Any, Literal

from pydantic import BaseModel, ConfigDict, Field

from .._shared import _EgOctets


class MethodViz(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["Viz"]
    params: MethodVizParams


class MethodVizParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: VizOp


class VizColumnValuesF64(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    F64: list[float]


class VizColumnValuesUtf8(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Utf8: list[str]


class VizDatasetSourceInlineColumns(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    InlineColumns: VizDatasetSourceInlineColumnsBody


class VizDatasetSourceInlineColumnsBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    columns: dict[str, VizColumnValues]


class VizDatasetSourceSyntheticGraph(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    SyntheticGraph: VizDatasetSourceSyntheticGraphBody


class VizDatasetSourceSyntheticGraphBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    edge_count: Annotated[int, Field(ge=0)]
    node_count: Annotated[int, Field(ge=0)]
    seed: Annotated[int, Field(ge=0)]


class VizDatasetSourceSyntheticScatterClusters(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    SyntheticScatterClusters: VizDatasetSourceSyntheticScatterClustersBody


class VizDatasetSourceSyntheticScatterClustersBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    clusters: Annotated[int, Field(ge=0)]
    row_count: Annotated[int, Field(ge=0)]
    seed: Annotated[int, Field(ge=0)]


class VizFormat(str, Enum):
    PNG = "png"
    SVG = "svg"
    PDF = "pdf"


class VizOpRender(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Render: VizRenderRequest


class VizOpRenderProvenance(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    RenderProvenance: VizOpRenderProvenanceBody


class VizOpRenderProvenanceBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    result_ref: str


class VizPayloadRef(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    byte_len: Annotated[int, Field(ge=0)]
    id: str
    kind: str


class VizRenderRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    dataset: VizDatasetSource | None = None
    dataset_ref: str
    format: VizFormat
    height_px: Annotated[int, Field(ge=0)]
    max_bytes: Annotated[int, Field(ge=0)]
    max_primitives: Annotated[int, Field(ge=0)]
    spec_json: Any
    width_px: Annotated[int, Field(ge=0)]


class VizRenderResponse(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    bytes: _EgOctets
    cached: bool
    content_type: str
    format: VizFormat
    result_ref: str
    view_result: VizViewResult


class VizViewResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    exact: bool
    lod_tier: str
    payloads: list[VizPayloadRef]
    produced_at_unix_ms: int
    query_hash: str
    reduction: str
    row_count: Annotated[int, Field(ge=0)]
    seed: Annotated[int, Field(ge=0)] | None = None
    wall_time_ms: Annotated[int, Field(ge=0)]


VizColumnValues = VizColumnValuesF64 | VizColumnValuesUtf8


VizDatasetSource = (
    VizDatasetSourceInlineColumns
    | VizDatasetSourceSyntheticScatterClusters
    | VizDatasetSourceSyntheticGraph
)


VizOp = VizOpRender | Literal["CapabilityMatrix"] | VizOpRenderProvenance
