# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: enrich.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated, Literal

from pydantic import BaseModel, ConfigDict, Field


class EnrichDocumentReceipt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    chunk_count: Annotated[int, Field(ge=0)]
    chunk_ids: list[str]
    chunker: str
    content_digest: str
    dimensions: Annotated[int, Field(ge=0)]
    document_id: str
    embedder: str
    embedding_model: str | None = None
    enrichment_id: str
    fetch_backend: FetchBackend | None = None
    replayed: bool
    superseded_chunks: Annotated[int, Field(ge=0)]
    vector_count: Annotated[int, Field(ge=0)]
    warnings: list[str] = []
    admissions: list[UnitAdmission] = Field(default_factory=list)
    embedded_units: Annotated[int, Field(ge=0, le=4294967295)] = 0
    demoted_classes: list[str] = Field(default_factory=list)
    alignment_claims: list[str] = Field(default_factory=list)


class EnrichDocumentRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    alignment: AlignmentMappingRef | None = None
    document_id: str
    fetch_backend: FetchBackend | None = None
    max_chunk_bytes: Annotated[int, Field(ge=0)] | None = None
    overlap_bytes: Annotated[int, Field(ge=0)] | None = None
    text_property: str | None = None


class FetchBackend(str, Enum):
    WEBARCHIVER = "webarchiver"
    ARCHIVEBOX = "archivebox"


class MethodEnrichDocument(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["EnrichDocument"]
    params: MethodEnrichDocumentParams


class MethodEnrichDocumentParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: EnrichDocumentRequest


class AlignmentMappingRef(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    connector: Annotated[str, Field(min_length=1)]
    mapping_reference: str


class UnitAdmission(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    ordinal: Annotated[int, Field(ge=0, le=4294967295)]
    class_: str = Field(..., alias="class")
    outcome: AdmissionOutcome


class AdmissionOutcome(str, Enum):
    ADMITTED = "admitted"
    EXCLUDED = "excluded"
    SKIPPED_EXACT = "skipped_exact"
    DUPLICATE = "duplicate"
    LOW_ENTROPY = "low_entropy"
    SIZE_OUT_OF_BOUNDS = "size_out_of_bounds"
    DEMOTED = "demoted"
