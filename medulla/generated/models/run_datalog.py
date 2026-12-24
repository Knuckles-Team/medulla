# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: run datalog.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from typing import Annotated, Literal

from pydantic import BaseModel, ConfigDict, Field


class MethodRunDatalogReasoning(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["RunDatalogReasoning"]
    params: MethodRunDatalogReasoningParams


class MethodRunDatalogReasoningParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    domain_rules: MethodRunDatalogReasoningParamsDomainRules = Field(
        default_factory=list
    )
    inverse_properties: MethodRunDatalogReasoningParamsInverseProperties = Field(
        default_factory=list
    )
    property_chains: MethodRunDatalogReasoningParamsPropertyChains = Field(
        default_factory=list
    )
    range_rules: MethodRunDatalogReasoningParamsRangeRules = Field(default_factory=list)
    subclass_relations: MethodRunDatalogReasoningParamsSubclassRelations = Field(
        default_factory=list
    )
    subproperty_relations: MethodRunDatalogReasoningParamsSubpropertyRelations = Field(
        default_factory=list
    )
    symmetric_properties: list[str] = Field(default_factory=list)
    transitive_properties: list[str] = Field(default_factory=list)


MethodRunDatalogReasoningParamsDomainRulesItem = Annotated[
    tuple[str, str],
    Field(
        min_length=2,
        max_length=2,
    ),
]


MethodRunDatalogReasoningParamsDomainRulesItemInline = (
    MethodRunDatalogReasoningParamsDomainRulesItem
)


MethodRunDatalogReasoningParamsDomainRules = list[
    MethodRunDatalogReasoningParamsDomainRulesItemInline
]


MethodRunDatalogReasoningParamsInversePropertiesItem = Annotated[
    tuple[str, str],
    Field(
        min_length=2,
        max_length=2,
    ),
]


MethodRunDatalogReasoningParamsInversePropertiesItemInline = (
    MethodRunDatalogReasoningParamsInversePropertiesItem
)


MethodRunDatalogReasoningParamsInverseProperties = list[
    MethodRunDatalogReasoningParamsInversePropertiesItemInline
]


MethodRunDatalogReasoningParamsPropertyChainsItem = Annotated[
    tuple[str, str, str],
    Field(
        min_length=3,
        max_length=3,
    ),
]


MethodRunDatalogReasoningParamsPropertyChainsItemInline = (
    MethodRunDatalogReasoningParamsPropertyChainsItem
)


MethodRunDatalogReasoningParamsPropertyChains = list[
    MethodRunDatalogReasoningParamsPropertyChainsItemInline
]


MethodRunDatalogReasoningParamsRangeRulesItem = Annotated[
    tuple[str, str],
    Field(
        min_length=2,
        max_length=2,
    ),
]


MethodRunDatalogReasoningParamsRangeRulesItemInline = (
    MethodRunDatalogReasoningParamsRangeRulesItem
)


MethodRunDatalogReasoningParamsRangeRules = list[
    MethodRunDatalogReasoningParamsRangeRulesItemInline
]


MethodRunDatalogReasoningParamsSubclassRelationsItem = Annotated[
    tuple[str, str],
    Field(
        min_length=2,
        max_length=2,
    ),
]


MethodRunDatalogReasoningParamsSubclassRelationsItemInline = (
    MethodRunDatalogReasoningParamsSubclassRelationsItem
)


MethodRunDatalogReasoningParamsSubclassRelations = list[
    MethodRunDatalogReasoningParamsSubclassRelationsItemInline
]


MethodRunDatalogReasoningParamsSubpropertyRelationsItem = Annotated[
    tuple[str, str],
    Field(
        min_length=2,
        max_length=2,
    ),
]


MethodRunDatalogReasoningParamsSubpropertyRelationsItemInline = (
    MethodRunDatalogReasoningParamsSubpropertyRelationsItem
)


MethodRunDatalogReasoningParamsSubpropertyRelations = list[
    MethodRunDatalogReasoningParamsSubpropertyRelationsItemInline
]
