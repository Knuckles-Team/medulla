# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: usage.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated, Literal

from pydantic import BaseModel, ConfigDict, Field


class MethodUsage(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["Usage"]
    params: MethodUsageParams


class MethodUsageParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: UsageOp


class UsageOutcome(str, Enum):
    OK = "ok"
    ERROR = "error"


class UsageRecord(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    agent_id: str = ""
    child_id: str
    content_digest: str
    latency_ms: Annotated[int, Field(ge=0)]
    model_key: str
    operation: str
    outcome: UsageOutcome
    principal: str
    project_id: str = ""
    recorded_at_ms: Annotated[int, Field(ge=0)]
    run_id: str
    schema_version: Annotated[int, Field(ge=0, le=65535)]
    tenant: str
    tokens_cached: Annotated[int, Field(ge=0)]
    tokens_in: Annotated[int, Field(ge=0)]
    tokens_out: Annotated[int, Field(ge=0)]


class PriceEntry(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    cached_per_mtok_micro: Annotated[int, Field(ge=0)]
    currency: str = ""
    in_per_mtok_micro: Annotated[int, Field(ge=0)]
    model_key: str
    out_per_mtok_micro: Annotated[int, Field(ge=0)]
    schema_version: Annotated[int, Field(ge=0, le=65535)]
    valid_from_ms: Annotated[int, Field(ge=0)]


class PriceCatalog(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    aliases: dict[str, str]
    entries: list[PriceEntry]


class UsageOpAppend(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["append"]
    records: list[UsageRecord]


class UsageOpPutPrice(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    catalog: PriceCatalog
    op: Literal["put_price"]


class UsageReadView(str, Enum):
    RECORDS = "records"
    ROLLUP = "rollup"


class UsageGroupBy(str, Enum):
    MODEL = "model"
    PROJECT = "project"
    AGENT = "agent"


class UsageOpRead(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    cursor: str | None = None
    from_ms: Annotated[int, Field(ge=0)]
    group_by: UsageGroupBy | None = None
    model_key: str | None = None
    op: Literal["read"]
    to_ms: Annotated[int, Field(ge=0)]
    view: UsageReadView


UsageOp = Annotated[
    UsageOpAppend | UsageOpPutPrice | UsageOpRead,
    Field(discriminator="op"),
]


class DayRollup(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    calls: Annotated[int, Field(ge=0)]
    cost_micro: Annotated[int, Field(ge=0)] | None = None
    currency: str | None = None
    day: Annotated[int, Field(ge=0)]
    errors: Annotated[int, Field(ge=0)]
    model_key: str
    tokens_cached: Annotated[int, Field(ge=0)]
    tokens_in: Annotated[int, Field(ge=0)]
    tokens_out: Annotated[int, Field(ge=0)]


class UsageGroupRollup(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    calls: Annotated[int, Field(ge=0)]
    cost_micro: Annotated[int, Field(ge=0)] | None = None
    currency: str | None = None
    errors: Annotated[int, Field(ge=0)]
    key: str
    latency_p95_ms: Annotated[int, Field(ge=0)]
    tokens_cached: Annotated[int, Field(ge=0)]
    tokens_in: Annotated[int, Field(ge=0)]
    tokens_out: Annotated[int, Field(ge=0)]


class UsageReadResultRecords(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    next_cursor: str | None = None
    records: list[UsageRecord]
    view: Literal["records"]


class UsageReadResultRollup(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    days: list[DayRollup]
    groups: list[UsageGroupRollup] = Field(default_factory=list)
    index_watermark_ms: Annotated[int, Field(ge=0)] | None = None
    view: Literal["rollup"]


UsageReadResult = Annotated[
    UsageReadResultRecords | UsageReadResultRollup,
    Field(discriminator="view"),
]
