# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: impact.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated

from pydantic import BaseModel, ConfigDict, Field


class ImpactOptions(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    as_of_ms: Annotated[int, Field(ge=0)] | None = None
    assess: list[str] = Field(default_factory=list)
    attribute_seeds: bool | None = None
    hops: Annotated[int, Field(ge=0)] | None = None
    rng_seed: Annotated[int, Field(ge=0)] | None = None
    samples: Annotated[int, Field(ge=0)] | None = None
    scope: str | None = None
    top_paths: Annotated[int, Field(ge=0)] | None = None
    ecosystem: EcosystemQuery | None = None


class ImpactPathRow(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    node: str
    path: list[str]
    probability: float


class ImpactReport(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    attribution: list[SeedAttributionRow]
    attribution_note: str | None = None
    digest: str
    expected_spread: float
    hops: Annotated[int, Field(ge=0)]
    paths: list[ImpactPathRow]
    semantics: ImpactSemantics
    spread_lower: float | None = None
    spread_upper: float | None = None
    packages: list[PackageImpactRow] = Field(default_factory=list)


class ImpactSemantics(str, Enum):
    EXACT = "exact"
    UPPER_BOUND = "upper_bound"
    CYCLIC_UNROLL = "cyclic_unroll"
    MONTE_CARLO = "monte_carlo"


class RiskPropagationMiningResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    converged: bool
    impact: ImpactReport | None = None
    iterations: Annotated[int, Field(ge=0)]
    scores: list[RiskScoreRow]
    written_back: Annotated[int, Field(ge=0)]


class RiskScoreRow(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    hops: Annotated[int, Field(ge=0)] | None = None
    lower: float | None = None
    node: str
    score: float
    upper: float | None = None


class SeedAttributionRow(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    node: str
    seed: str
    shapley: float


class EcosystemQuery(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    package: str
    finding_id: str
    severity: EcosystemSeverity
    max_depth: Annotated[int, Field(ge=0, le=4294967295)] | None = None


class PackageImpactRow(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    package: str
    severity: EcosystemSeverity
    path: list[str]


class EcosystemSeverity(str, Enum):
    LOW = "low"
    MEDIUM = "medium"
    HIGH = "high"
    CRITICAL = "critical"
