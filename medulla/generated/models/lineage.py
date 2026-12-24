# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: lineage.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated, Literal

from pydantic import BaseModel, ConfigDict, Field


class MethodLineageIngest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["LineageIngest"]
    params: MethodLineageIngestParams


class MethodColumnLineage(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ColumnLineage"]
    params: MethodColumnLineageParams


class DatasetRef(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    name: str
    namespace: str


class EtlRun(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    ended_at_ms: int | None = None
    job: str
    run_id: str
    started_at_ms: int


class LineageEvent(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    catalog_source: str | None = None
    dialect: LineageDialect | None = None
    event_id: str
    inputs: list[DatasetRef]
    outputs: list[DatasetRef]
    run: EtlRun
    sql_text: str | None = None


class MethodLineageIngestParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    events: list[LineageEvent]


class ColumnLineageOpDeriveFromCatalog(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["derive_from_catalog"]
    source: str


class ColumnLineageOpDeriveFromSql(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    catalog: list[LineageCatalogTable]
    dialect: LineageDialect
    op: Literal["derive_from_sql"]
    sql: str
    target: str


class ColumnLineageOpImpact(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    column: str
    direction: ImpactDirection
    max_depth: Annotated[int, Field(ge=0)] | None = Field(default=None)
    op: Literal["impact"]


class ImpactDirection(str, Enum):
    DOWNSTREAM = "downstream"
    UPSTREAM = "upstream"


class LineageCatalogColumn(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    name: str


class LineageCatalogTable(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    columns: list[LineageCatalogColumn]
    name: str
    schema_: str = Field(default="", alias="schema")


class LineageDialect(str, Enum):
    POSTGRES = "postgres"
    MY_SQL = "my_sql"


class MethodColumnLineageParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: ColumnLineageOp


ColumnLineageOp = Annotated[
    ColumnLineageOpDeriveFromSql
    | ColumnLineageOpDeriveFromCatalog
    | ColumnLineageOpImpact,
    Field(discriminator="op"),
]
