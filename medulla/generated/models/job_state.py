# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: job state.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from typing import Annotated

from pydantic import BaseModel, ConfigDict, Field

from .._shared import _EgOctets
from .shared_base_1 import JobResult


class AnalyticsJobRecord(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    algo: JobAlgoVersion
    created_at_ms: int
    input_snapshot: JobInputSnapshot
    job_id: str
    last_worker_ref: str
    lease_epoch: Annotated[int, Field(ge=0)]
    output: JobResult | None = None
    policy: JobPolicy
    retry: JobRetryPolicy
    routing: list[JobRoutingDecision] = Field(default_factory=list)
    state: JobState
    updated_at_ms: int


class ClaimedAnalyticsJob(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    algo: JobAlgoVersion
    created_at_ms: int
    input_payload: _EgOctets | None = None
    input_snapshot: JobInputSnapshot
    job_id: str
    last_worker_ref: str
    lease_epoch: Annotated[int, Field(ge=0)]
    output: JobResult | None = None
    policy: JobPolicy
    retry: JobRetryPolicy
    routing: list[JobRoutingDecision] = Field(default_factory=list)
    state: JobState
    updated_at_ms: int


class JobAlgoVersion(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    algorithm: str
    code_version: str
    env_version: str
    family: str
    params_digest: str


class JobCheckpoint(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    label: str
    progress: float
    state_blob: _EgOctets | None = None
    updated_at_ms: int


class JobInputSnapshot(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    content_digest: str
    dataset_ref: str
    graph: str
    version: Annotated[int, Field(ge=0)]


class JobPlacement(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    pool: str
    region: str
    required_capabilities: list[str]


class JobPolicy(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    actor: str
    deadline_unix_ms: int | None = None
    placement: JobPlacement
    policy_fingerprint: str
    priority: int
    purpose: str
    quota_cpu_ms: Annotated[int, Field(ge=0)] | None = None
    resources: JobResourceBudget
    tenant: str


class JobResourceBudget(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    cpu_ms: Annotated[int, Field(ge=0)] | None = None
    io_bytes: Annotated[int, Field(ge=0)] | None = None
    memory_bytes: Annotated[int, Field(ge=0)] | None = None
    output_bytes: Annotated[int, Field(ge=0)] | None = None


class JobRetryPolicy(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    attempts_made: Annotated[int, Field(ge=0)]
    backoff_ms: Annotated[int, Field(ge=0)]
    max_attempts: Annotated[int, Field(ge=0)]


class JobStateBackoff(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Backoff: JobStateBackoffBody


class JobStateBackoffBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    checkpoint: JobCheckpoint | None = None
    not_before_ms: int


class JobStateCancelRequested(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    CancelRequested: JobStateCancelRequestedBody


class JobStateCancelRequestedBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    checkpoint: JobCheckpoint
    lease: JobWorkerLease


class JobStateCancelled(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Cancelled: JobStateCancelledBody


class JobStateCancelledBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    checkpoint: JobCheckpoint | None = None


class JobStateFailed(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Failed: JobStateFailedBody


class JobStateFailedBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    checkpoint: JobCheckpoint | None = None
    reason: str


class JobStatePublishing(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Publishing: JobStatePublishingBody


class JobStatePublishingBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    checkpoint: JobCheckpoint
    lease: JobWorkerLease
    result_ref: str


class JobStateRunning(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Running: JobStateRunningBody


class JobStateRunningBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    checkpoint: JobCheckpoint
    lease: JobWorkerLease


class JobStateSubmitted(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Submitted: JobStateSubmittedBody


class JobStateSubmittedBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    checkpoint: JobCheckpoint | None = None


class JobStateSucceeded(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Succeeded: JobStateSucceededBody


class JobStateSucceededBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    checkpoint: JobCheckpoint
    result_ref: str


class JobRoutingDecision(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    candidates: list[str]
    chosen: str
    job_id: str
    required_capability: str
    topology_generation: Annotated[int, Field(ge=0)]


class JobWorkerLease(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    acquired_at_ms: int
    epoch: Annotated[int, Field(ge=0)]
    expires_at_ms: int
    worker_ref: str


class WorkerJobClaim(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    job: ClaimedAnalyticsJob
    lease: JobWorkerLease


JobState = (
    JobStateSubmitted
    | JobStateRunning
    | JobStatePublishing
    | JobStateCancelRequested
    | JobStateBackoff
    | JobStateSucceeded
    | JobStateFailed
    | JobStateCancelled
)


# These name state types below their own definition, and the wire gate reads the
# resolved annotations (MEDULLA-DURABLE-KERNEL-R875.6, MEDULLA-CQ-ORCH-R821.1).
ClaimedAnalyticsJob.model_rebuild(force=True)
