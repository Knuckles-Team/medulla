# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: quantum.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from typing import Annotated, Any, Literal

from pydantic import BaseModel, ConfigDict, Field


class MethodQuantum(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["Quantum"]
    params: MethodQuantumParams


class MethodQuantumParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: QuantumOp


class QuantumOpRank(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    backend_id: str | None = None
    candidates: list[QuantumRankCandidate]
    operation: Literal["rank"]
    seed: Annotated[int, Field(ge=0)] | None = None
    shots: Annotated[int, Field(ge=0)] | None = None


class QuantumOpOptimizeQaoa(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    backend_id: str | None = None
    edges: list[QuantumQaoaEdge]
    nodes: list[str]
    operation: Literal["optimize_qaoa"]
    p_layers: Annotated[int, Field(ge=0)] | None = None
    seed: Annotated[int, Field(ge=0)] | None = None
    shots: Annotated[int, Field(ge=0)] | None = None


class QuantumOpExpectation(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    backend_id: str | None = None
    observable_qubits: list[Annotated[int, Field(ge=0)]]
    operation: Literal["expectation"]
    program: Any
    seed: Annotated[int, Field(ge=0)] | None = None
    shots: Annotated[int, Field(ge=0)] | None = None


QuantumOp = Annotated[
    QuantumOpRank | QuantumOpOptimizeQaoa | QuantumOpExpectation,
    Field(discriminator="operation"),
]


class QuantumQaoaEdge(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    source: str
    target: str
    weight: float | None = None


class QuantumRankCandidate(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    id: str
    weight: float
