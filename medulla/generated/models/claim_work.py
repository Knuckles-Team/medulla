# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: claim work.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated, Literal

from pydantic import AfterValidator, BaseModel, ConfigDict, Field

from .shared_base_1 import _eg_unique_items


def _eg_nonblank(value):
    whitespace = "\t\n\v\f\r \x85\xa0\u1680\u2000\u2001\u2002\u2003\u2004"
    whitespace += "\u2005\u2006\u2007\u2008\u2009\u200a\u2028\u2029\u202f\u205f\u3000"
    if value is not None and not value.strip(whitespace):
        raise ValueError("engine identifier must not be blank")
    return value


class ClaimWorkItemRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    expected_submitter: str | None = None
    fairness_group: str | None
    lease_ms: Annotated[int, Field(strict=True, ge=1)]
    max_tenant_in_flight: Annotated[int, Field(strict=True, ge=1, le=4096)]
    now_ms: Annotated[int, Field(strict=True, ge=0)]
    queue_ref: str | None
    resource_class: str | None
    schema_version: ClaimWorkItemRequestSchemaVersion
    tenant_ref: Annotated[str, AfterValidator(_eg_nonblank)]
    work_item_id: str | None
    worker_ref: Annotated[str, AfterValidator(_eg_nonblank)]


class ClaimWorkItemRequestSchemaVersion(str, Enum):
    V_1 = "1"


class EvidenceBundle(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    answer_ref: str | None = None
    bundle_id: Annotated[str, AfterValidator(_eg_nonblank)]
    claims: list[EvidenceClaim]
    next_action_refs: list[str]
    policy_exclusions: Annotated[list[str], AfterValidator(_eg_unique_items)]
    resolved: Annotated[bool, Field(strict=True)]
    schema_version: EvidenceBundleSchemaVersion


class EvidenceBundleSchemaVersion(str, Enum):
    V_1 = "1"


class EvidenceClaim(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    claim_ref: str
    confidence: float
    contradiction_refs: list[str]
    evidence_locus_refs: list[str]
    kind: str
    policy_labels: list[str]
    proof_refs: list[str]
    score: float | None = None
    source_refs: list[str]
    transaction_time: EvidenceTimeRange
    valid_time: EvidenceTimeRange


class EvidenceTimeRange(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    end_ms: Annotated[int, Field(ge=0)] | None = None
    start_ms: Annotated[int, Field(ge=0)] | None = None


class MethodClaimWorkItem(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ClaimWorkItem"]
    params: MethodClaimWorkItemParams


class MethodClaimWorkItemParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: ClaimWorkItemRequest
