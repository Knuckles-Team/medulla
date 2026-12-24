# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: sql.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from typing import Annotated, Literal

from pydantic import BaseModel, ConfigDict, Field

from .._shared import BoundedVec_string_256, Digest256, _EgOctets
from .shared_base_1 import CursorPosition


class MethodSqlSourceBatch(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["SqlSourceBatch"]
    params: MethodSqlSourceBatchParams


class MethodSqlSourceBatchParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    batch: SqlSourceBatchRequest


class SqlSourceBatch(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    columns: BoundedVec_string_256
    expected_previous: CursorPosition | None = None
    expected_schema_digest: Digest256
    expected_schema_version: Annotated[int, Field(ge=0)]
    mapping_descriptor: SqlSourceMappingDescriptor
    partition: SqlSourceText
    position: CursorPosition
    rows: BoundedVec_BoundedVec_SqlSourceCell_256_1024
    source: str
    source_descriptor: SqlSourceDescriptor
    table: str


class SqlSourceCellNull(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["null"]


class SqlSourceCellInt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["int"]
    value: int


class SqlSourceCellFiniteFloat(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["finite_float"]
    value: SqlSourceFloat


class SqlSourceCellText(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["text"]
    value: SqlSourceText


class SqlSourceCellBool(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["bool"]
    value: bool


class SqlSourceCellTimestamp(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["timestamp"]
    value: int


class SqlSourceCellBytes(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["bytes"]
    value: _EgOctets


class SqlSourceCellJson(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["json"]
    value: SqlSourceJson


class SqlSourceCellFiniteVector(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["finite_vector"]
    value: SqlSourceVector


SqlSourceCell = Annotated[
    SqlSourceCellNull
    | SqlSourceCellInt
    | SqlSourceCellFiniteFloat
    | SqlSourceCellText
    | SqlSourceCellBool
    | SqlSourceCellTimestamp
    | SqlSourceCellBytes
    | SqlSourceCellJson
    | SqlSourceCellFiniteVector,
    Field(discriminator="kind"),
]


class SqlSourceDescriptor(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    dataset: str
    metadata: SqlSourceJson
    provider: str


class SqlSourceMappingDescriptor(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    content: _EgOctets
    format: str


BoundedVec_SqlSourceCell_256 = Annotated[list[SqlSourceCell], Field(max_length=256)]


BoundedVec_BoundedVec_SqlSourceCell_256_1024 = Annotated[
    list[BoundedVec_SqlSourceCell_256],
    Field(
        max_length=1024,
    ),
]


BoundedVec_float_4096 = Annotated[list[float], Field(max_length=4096)]


SqlSourceBatchRequest = SqlSourceBatch


SqlSourceFloat = float


SqlSourceJson = _EgOctets


SqlSourceText = str


SqlSourceVector = BoundedVec_float_4096
