# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: feature ledger.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from typing import Annotated, Literal

from pydantic import BaseModel, ConfigDict, Field


class MethodFeatureLedger(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FeatureLedger"]
    params: MethodFeatureLedgerParams


class MethodFeatureLedgerParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: FeatureLedgerOp


class FeatureLedgerPlanProposal(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    feature_ids: list[str]
    plan_id: str
    rationale_digest: str


class FeatureLedgerOpOpen(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    feature_id: str
    match_ids: list[str]
    op: Literal["open"]


class FeatureLedgerOpPlan(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    expected_revision: Annotated[int, Field(ge=0)]
    op: Literal["plan"]
    plan: FeatureLedgerPlanProposal


class FeatureLedgerOpClose(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    closed_by: str
    expected_revision: Annotated[int, Field(ge=0)]
    feature_id: str
    op: Literal["close"]


class FeatureLedgerOpGet(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    feature_ids: list[str]
    op: Literal["get"]


FeatureLedgerOp = Annotated[
    FeatureLedgerOpOpen
    | FeatureLedgerOpPlan
    | FeatureLedgerOpClose
    | FeatureLedgerOpGet,
    Field(discriminator="op"),
]
