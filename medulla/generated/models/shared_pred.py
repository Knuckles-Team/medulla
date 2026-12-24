# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: shared pred.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Any, Literal

from pydantic import BaseModel, ConfigDict


class CmpOp(str, Enum):
    EQ = "Eq"
    NE = "Ne"
    GT = "Gt"
    GE = "Ge"
    LT = "Lt"
    LE = "Le"


class JsonPathOpContains(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Contains: JsonPathOpContainsBody


class JsonPathOpContainsBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    value: Any


class JsonPathOpEq(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Eq: JsonPathOpEqBody


class JsonPathOpEqBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    value: Any


class PredAnd(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    And: PredAndBody


class PredAndBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    preds: list[Pred]


class PredBetween(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Between: PredBetweenBody


class PredBetweenBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    hi: PredLiteral
    lo: PredLiteral
    prop: str


class PredCmp(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Cmp: PredCmpBody


class PredCmpBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: CmpOp
    prop: str
    value: PredLiteral


class PredEq(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Eq: PredEqBody


class PredEqBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    prop: str
    value: str


class PredGtNum(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    GtNum: PredGtNumBody


class PredGtNumBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    n: float
    prop: str


class PredIn(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    In: PredInBody


class PredInBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    prop: str
    values: list[PredLiteral]


class PredIsNull(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    IsNull: PredIsNullBody


class PredIsNullBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    prop: str


class PredJsonPath(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    JsonPath: PredJsonPathBody


class PredJsonPathBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: JsonPathOp
    path: str


class PredLiteralBool(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Bool: bool


class PredLiteralNum(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Num: float


class PredLiteralStr(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Str: str


class PredLtNum(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    LtNum: PredLtNumBody


class PredLtNumBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    n: float
    prop: str


class PredNot(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Not: PredNotBody


class PredNotBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    pred: Pred


class PredOr(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Or: PredOrBody


class PredOrBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    preds: list[Pred]


class PredSpatialContains(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    SpatialContains: PredSpatialContainsBody


class PredSpatialContainsBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    column: str
    wkt: str


class PredSpatialCovers(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    SpatialCovers: PredSpatialCoversBody


class PredSpatialCoversBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    column: str
    wkt: str


class PredSpatialCrosses(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    SpatialCrosses: PredSpatialCrossesBody


class PredSpatialCrossesBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    column: str
    wkt: str


class PredSpatialDWithin(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    SpatialDWithin: PredSpatialDWithinBody


class PredSpatialDWithinBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    column: str
    distance: float
    wkt: str


class PredSpatialDisjoint(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    SpatialDisjoint: PredSpatialDisjointBody


class PredSpatialDisjointBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    column: str
    wkt: str


class PredSpatialEquals(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    SpatialEquals: PredSpatialEqualsBody


class PredSpatialEqualsBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    column: str
    wkt: str


class PredSpatialOverlaps(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    SpatialOverlaps: PredSpatialOverlapsBody


class PredSpatialOverlapsBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    column: str
    wkt: str


class PredSpatialTouches(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    SpatialTouches: PredSpatialTouchesBody


class PredSpatialTouchesBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    column: str
    wkt: str


class PredSpatialWithin(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    SpatialWithin: PredSpatialWithinBody


class PredSpatialWithinBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    column: str
    wkt: str


JsonPathOp = Literal["Exists"] | JsonPathOpEq | JsonPathOpContains


Pred = (
    PredEq
    | PredGtNum
    | PredLtNum
    | PredCmp
    | PredIn
    | PredBetween
    | PredIsNull
    | PredAnd
    | PredOr
    | PredNot
    | PredJsonPath
    | PredSpatialWithin
    | PredSpatialDWithin
    | PredSpatialContains
    | PredSpatialCovers
    | PredSpatialTouches
    | PredSpatialCrosses
    | PredSpatialOverlaps
    | PredSpatialEquals
    | PredSpatialDisjoint
)


PredLiteral = PredLiteralStr | PredLiteralNum | PredLiteralBool
