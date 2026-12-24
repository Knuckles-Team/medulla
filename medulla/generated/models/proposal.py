# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: proposal.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Literal

from pydantic import BaseModel, ConfigDict, Field


class LifecycleProposalKind(str, Enum):
    """The spec-lifecycle proposal kind; the writeback plane's same-named enum
    stays `ProposalKind`."""

    row_add = "row_add"
    row_update = "row_update"
    row_split = "row_split"
    row_prune = "row_prune"
    row_retire = "row_retire"
    edit_plan_section = "edit_plan_section"
    task_add = "task_add"
    task_reorder = "task_reorder"
    task_split = "task_split"
    add_contract = "add_contract"
    resolve_clarification = "resolve_clarification"
    tune_knob = "tune_knob"


class LifecycleProposalState(str, Enum):
    """The spec-lifecycle proposal state; the delivery plane's same-named enum
    stays `ProposalState`."""

    open = "open"
    approved = "approved"
    rejected = "rejected"
    landed = "landed"


class ProposalOrigin(str, Enum):
    requested = "requested"
    unprompted = "unprompted"


class EvidenceKind(str, Enum):
    code_graph_fact = "code_graph_fact"
    research_citation = "research_citation"
    gate_result = "gate_result"


class DeliveryOpenRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    dispatch_decision_id: str
    evidence_digests: list[str] = Field(default_factory=list)
    origin: ProposalOrigin
    policy_version: str
    repo: str
    run_trace_id: str
    scope_rows: list[str]
    slice_root: str


class ProposalListRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: LifecycleProposalKind | None = None
    repo: str
    state: LifecycleProposalState | None = None


class ProposalEvidence(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    digest: str
    kind: EvidenceKind
    record_id: str


class Proposal(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    evidence: list[ProposalEvidence] = Field(default_factory=list)
    kind: LifecycleProposalKind
    marker: str | None = None
    origin: ProposalOrigin = ProposalOrigin.requested
    project: str
    statement: str
    target: str


class MethodDeliveryOpenParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: DeliveryOpenRequest


class MethodProposalListParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: ProposalListRequest


class MethodProposalPutParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    proposal: Proposal


class MethodDeliveryOpen(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["DeliveryOpen"]
    params: MethodDeliveryOpenParams


class MethodProposalList(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ProposalList"]
    params: MethodProposalListParams


class MethodProposalPut(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ProposalPut"]
    params: MethodProposalPutParams
