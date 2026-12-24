# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: inputs state.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated

from pydantic import BaseModel, ConfigDict, Field

from .._shared import PremiseClass, QuestionKind, ResolutionKind
from .shared_bounded import StatisticalOutcome


class InputsState(str, Enum):
    inline = "inline"
    compacted = "compacted"
    retired = "retired"


class RecordKind(str, Enum):
    statistical = "statistical"
    assembly = "assembly"


class AssemblyOutcomeState(str, Enum):
    solved = "solved"
    abstained = "abstained"


class DecisionListItem(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    assembly_outcome: AssemblyOutcomeState | None = None
    decided_at_ms: Annotated[int, Field(ge=0)]
    inputs: InputsState
    outcome: StatisticalOutcome | None = None
    question_kind: QuestionKind | None = None
    record_digest: str
    record_id: str
    record_kind: RecordKind
    resolution_kind: ResolutionKind


class DecisionLogList(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    next_cursor: str | None = None
    records: list[DecisionListItem]


class ProvenancePremise(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    class_: PremiseClass = Field(..., alias="class")
    kind: str
    reference: str


class ProvenanceFact(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    digest: str
    node_id: str
    revision: Annotated[int, Field(ge=0)]


class ProvenanceRule(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    digest: str
    rule_id: str
    version: Annotated[int, Field(ge=0)]


class DecisionProvenance(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    approver: str | None = None
    facts: list[ProvenanceFact]
    inputs: InputsState
    premises: list[ProvenancePremise]
    record_digest: str
    record_id: str
    record_kind: RecordKind
    rules: list[ProvenanceRule]
