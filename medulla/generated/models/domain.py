# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: domain.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated, Any, Literal

from pydantic import BaseModel, ConfigDict, Field


class MethodDomainPack(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["DomainPack"]
    params: MethodDomainPackParams


class SourceKind(str, Enum):
    COLUMN = "column"
    FRONT_MATTER = "front_matter"
    TABLE = "table"
    HEADING = "heading"
    LINK = "link"
    JSON_FIELD = "json_field"


class ManifestClass(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    name: str
    properties: list[str] = Field(default_factory=list)
    relations: list[str] = Field(default_factory=list)


class ManifestMapping(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    source_kind: SourceKind
    selector: str
    target_class: str
    target_property_or_relation: str


class SourceRow(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    row_id: str
    source_kind: SourceKind
    fields: dict[str, Any]


class ProposedFactEntity(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    fact: Literal["entity"]
    entity_id: str
    class_: str = Field(alias="class")


class ProposedFactProperty(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    fact: Literal["property"]
    entity_id: str
    property: str
    value: Any


class ProposedFactRelationship(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    fact: Literal["relationship"]
    from_: str = Field(alias="from")
    relation: str
    to: str


ProposedFact = Annotated[
    ProposedFactEntity | ProposedFactProperty | ProposedFactRelationship,
    Field(discriminator="fact"),
]


class ManifestCase(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    name: str
    rows: list[SourceRow]
    expected: list[ProposedFact]


class DomainPackManifest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    schema_version: int
    pack_id: str
    version: str
    integrity_sha256: str
    classes: list[ManifestClass]
    mappings: list[ManifestMapping]
    cases: list[ManifestCase] = Field(default_factory=list)


class MarkdownSource(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    artifact_id: str
    text: str


class DomainPackInput(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    manifest: DomainPackManifest
    rows: list[SourceRow] = Field(default_factory=list)
    markdown: list[MarkdownSource] = Field(default_factory=list)


class DomainPackOpPreview(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["preview"]
    input: DomainPackInput


class DomainPackOpRun(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["run"]
    input: DomainPackInput


DomainPackOp = Annotated[
    DomainPackOpPreview | DomainPackOpRun,
    Field(discriminator="op"),
]


class MethodDomainPackParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: DomainPackOp
