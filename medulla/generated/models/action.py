# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: action.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated, Literal

from pydantic import BaseModel, ConfigDict, Field

from .shared_base_1 import ParamValue


class MethodActionRegister(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ActionRegister"]
    params: MethodActionRegisterParams


class ActionEffectSpec(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: EffectKind
    template: str


class ActionParameter(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    name: str
    required: bool
    ty: ParamType


class ActionRefusalCriterionFailed(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    code: Literal["criterion_failed"]
    detail: str


class ActionRefusalInvalidSpec(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    code: Literal["invalid_spec"]
    detail: str


class ActionRefusalMissingParameter(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    code: Literal["missing_parameter"]
    detail: str


class ActionRefusalParameterTypeMismatch(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    code: Literal["parameter_type_mismatch"]
    detail: str


class ActionRefusalUnattachedWriteBack(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    code: Literal["unattached_write_back"]
    detail: str


class ActionRefusalUnknownParameter(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    code: Literal["unknown_parameter"]
    detail: str


class ActionRun(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    action: str
    effects: list[ResolvedEffect]
    params: dict[str, ParamValue]
    refusal: ActionRefusal | None = None
    status: ActionStatus
    verdicts: list[CriterionVerdict]


class ActionSpec(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    criteria: list[SubmissionCriterion]
    effects: list[ActionEffectSpec]
    name: str
    params: list[ActionParameter]


class ActionStatus(str, Enum):
    APPLIED = "applied"
    REFUSED = "refused"


class CriterionOp(str, Enum):
    EQ = "eq"
    NE = "ne"
    LT = "lt"
    LE = "le"
    GT = "gt"
    GE = "ge"


class CriterionVerdict(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    criterion: str
    passed: bool


class EffectDisposition(str, Enum):
    APPLIED = "applied"
    PROPOSED = "proposed"


class EffectKindAddEdge(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["add_edge"]


class EffectKindCreateNode(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["create_node"]


class EffectKindSetProperty(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["set_property"]


class EffectKindWriteBack(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["write_back"]
    source: str


class MethodActionRegisterParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    spec: ActionSpec


class ParamType(str, Enum):
    STRING = "string"
    INTEGER = "integer"
    FLOAT = "float"
    BOOLEAN = "boolean"


class ResolvedEffect(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    disposition: EffectDisposition
    kind: EffectKind
    text: str


class SubmissionCriterion(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    name: str
    op: CriterionOp
    param: str
    value: ParamValue


ActionRefusal = Annotated[
    ActionRefusalCriterionFailed
    | ActionRefusalUnknownParameter
    | ActionRefusalMissingParameter
    | ActionRefusalParameterTypeMismatch
    | ActionRefusalUnattachedWriteBack
    | ActionRefusalInvalidSpec,
    Field(discriminator="code"),
]


EffectKind = Annotated[
    EffectKindSetProperty
    | EffectKindCreateNode
    | EffectKindAddEdge
    | EffectKindWriteBack,
    Field(discriminator="kind"),
]
