# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: viewport.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated, Literal

from pydantic import BaseModel, ConfigDict, Field


class MethodViewportQuery(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ViewportQuery"]
    params: MethodViewportQueryParams


class MethodResolveViewportSelection(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ResolveViewportSelection"]
    params: MethodResolveViewportSelectionParams


class MethodResolveViewportSelectionParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: ViewportRequest
    token: SelectionToken


class MethodViewportQueryParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: ViewportRequest


class SelectionTokenAggregateBin(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    bin_id: Annotated[int, Field(ge=0)]
    index_revision: Annotated[int, Field(ge=0)]
    kind: Literal["aggregate_bin"]
    source_revision: Annotated[int, Field(ge=0)]
    viewport_digest: str


class SelectionTokenExactPoint(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["exact_point"]
    point_id: int
    point_revision: Annotated[int, Field(ge=0)]


class ViewportDomain(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    x_max: float
    x_min: float
    y_max: float
    y_min: float


class ViewportKind(str, Enum):
    SCATTER = "scatter"
    LINE = "line"


class ViewportRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    binning_revision: Annotated[int, Field(ge=0)]
    byte_ceiling: Annotated[int, Field(ge=0)]
    domain: ViewportDomain
    filter_digest: str = Field(default="")
    kind: ViewportKind
    pixel_height: Annotated[int, Field(ge=0)]
    pixel_width: Annotated[int, Field(ge=0)]
    source_id: str
    source_revision: Annotated[int, Field(ge=0)] | None = Field(default=None)
    units: str = Field(default="")
    x_axis: str
    y_axis: str


SelectionToken = Annotated[
    SelectionTokenExactPoint | SelectionTokenAggregateBin,
    Field(discriminator="kind"),
]
