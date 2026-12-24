# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: entity predicate.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated, Literal

from pydantic import BaseModel, ConfigDict, Field

from .shared_base_1 import (
    CodeRelation,
    EmbeddingSpaceRef,
    ForeignReadExecutionRef,
    IndexlessBudget,
    LatencyClass,
    Modality,
)
from .shared_op import EdgeDir, Plan
from .shared_pred import PredLiteral


class CodeMapQuery(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    repo: str
    source_revision: str
    behavior_text: str | None = None
    symbol: str | None = None
    relations: list[CodeRelation] = Field(default_factory=list)
    # The engine bounds the page at runtime (1..=MAX_CODE_MAP_PAGE_LIMIT), but
    # the wire type is an unbounded u32: the vector carries 0 and the model
    # mirrors the wire, not the runtime check.
    page_limit: int
    cursor: str | None = None


class SpecReportQuery(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    resolution_micros: Annotated[int, Field(ge=0)] = 1000000
    seed: Annotated[int, Field(ge=0)] = 0


class MethodUnifiedQuery(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["UnifiedQuery"]
    params: MethodUnifiedQueryParams


class MethodUql(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["Uql"]
    params: MethodUqlParams


class MethodTxnUql(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["TxnUql"]
    params: MethodTxnUqlParams


class MethodTxnUqlParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    params: dict[str, UqlParam] | None = None
    text: str
    txn_id: str


class MethodUnifiedQueryParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    code_map: CodeMapQuery | None = None
    spec_report: SpecReportQuery | None = None
    foreign_execution: ForeignReadExecutionRef | None = None
    foreign_executions: BoundedVec_ForeignReadExecutionRef_16 | None = None
    latency_class: LatencyClass | None = None
    plan: Plan
    retrieval: RetrievalRequest | None = None


class MethodUqlParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    budget: IndexlessBudget | None = None
    foreign_executions: BoundedVec_ForeignReadExecutionRef_16 | None = None
    params: dict[str, UqlParam] | None = None
    prepare: bool | None = None
    text: str


class UqlParamBool(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Bool: bool


class UqlParamList(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    List: list[PredLiteral]


class UqlParamNum(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Num: float


class UqlParamStr(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Str: str


class UqlParamVector(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Vector: list[float]


BoundedVec_ForeignReadExecutionRef_16 = Annotated[
    list[ForeignReadExecutionRef],
    Field(
        max_length=16,
    ),
]


UqlParam = UqlParamStr | UqlParamNum | UqlParamBool | UqlParamVector | UqlParamList


BoundedVec_PredLiteral_256 = Annotated[
    list[PredLiteral],
    Field(
        max_length=256,
    ),
]


class RelationshipQuantifier(str, Enum):
    EXISTS = "exists"
    NOT_EXISTS = "not_exists"


class EntityPredicateEq(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    operator: Literal["eq"]
    property: str
    value: PredLiteral


class EntityPredicateNe(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    operator: Literal["ne"]
    property: str
    value: PredLiteral


class EntityPredicateLt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    operator: Literal["lt"]
    property: str
    value: PredLiteral


class EntityPredicateLe(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    operator: Literal["le"]
    property: str
    value: PredLiteral


class EntityPredicateGt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    operator: Literal["gt"]
    property: str
    value: PredLiteral


class EntityPredicateGe(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    operator: Literal["ge"]
    property: str
    value: PredLiteral


class EntityPredicateIn(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    operator: Literal["in"]
    property: str
    values: BoundedVec_PredLiteral_256


EntityPredicate = Annotated[
    EntityPredicateEq
    | EntityPredicateNe
    | EntityPredicateLt
    | EntityPredicateLe
    | EntityPredicateGt
    | EntityPredicateGe
    | EntityPredicateIn,
    Field(discriminator="operator"),
]


BoundedVec_EntityPredicate_64 = Annotated[
    list[EntityPredicate],
    Field(
        max_length=64,
    ),
]


class RelationshipPredicate(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    edge_kind: str
    direction: EdgeDir
    target: EntityPredicate
    quantifier: RelationshipQuantifier


BoundedVec_RelationshipPredicate_64 = Annotated[
    list[RelationshipPredicate],
    Field(
        max_length=64,
    ),
]


class RetrievalConstraints(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graph_revision: Annotated[int, Field(ge=0)]
    entity_predicates: BoundedVec_EntityPredicate_64 = Field(default_factory=list)
    relationship_predicates: BoundedVec_RelationshipPredicate_64 = Field(
        default_factory=list
    )


class TopicRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    top_topics: Annotated[int, Field(ge=0, le=4294967295)]
    min_weight: float
    corpus_revision: Annotated[int, Field(ge=0)]
    space: EmbeddingSpaceRef


class ModalityPair(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    query: Modality
    target: Modality


class RetrievalRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    constraints: RetrievalConstraints | None = None
    topic: TopicRequest | None = None
    modality: ModalityPair | None = None
