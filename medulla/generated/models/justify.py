# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: justify.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from typing import Annotated, Literal

from pydantic import BaseModel, ConfigDict, Field


class CheckTarget(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    declaration: str
    file: str
    project_dir: str


class JustifyClaimContentTheorem(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["theorem"]
    check_target: CheckTarget
    theorem_statement: str


class JustifyClaimContentTestimony(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["testimony"]


class JustifyClaimContentMeasurement(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["measurement"]


class JustifyClaimContentNaturalLanguage(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["natural_language"]


JustifyClaimContent = Annotated[
    JustifyClaimContentTheorem
    | JustifyClaimContentTestimony
    | JustifyClaimContentMeasurement
    | JustifyClaimContentNaturalLanguage,
    Field(discriminator="kind"),
]


class MethodJustifyClaimParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    claim_id: str
    content: JustifyClaimContent
    generation: str | None = None


class MethodJustifyClaim(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["JustifyClaim"]
    params: MethodJustifyClaimParams
