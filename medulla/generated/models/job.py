# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: job.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from typing import Annotated, Any, Literal

from pydantic import BaseModel, ConfigDict, Field

from .._shared import _EgOctets
from .shared_base_1 import JobResult


class JobKindMineAssociate(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    MineAssociate: JobKindMineAssociateBody


class JobKindMineAssociateBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    algorithm: str | None = None
    min_confidence: float | None = None
    min_support: float | None = None
    transactions: list[list[str]]


class JobKindDatasetProfile(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    DatasetProfile: JobKindDatasetProfileBody


class JobKindDatasetProfileBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    agent: str = ""
    columns: list[str] = []
    dataset: str
    owner_scope: str = ""
    tenant: str = ""
    tenant_scope: str = ""


class JobKindQualityEvaluate(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    QualityEvaluate: JobKindQualityEvaluateBody


class JobKindQualityEvaluateBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    agent: str = ""
    owner_scope: str = ""
    target: str
    tenant: str = ""
    tenant_scope: str = ""


class JobKindDispatch(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Dispatch: JobKindDispatchBody


class JobKindDispatchBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graph: str
    method_msgpack: _EgOctets


class JobKindProgramOptimize(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    ProgramOptimize: JobKindProgramOptimizeBody


class JobKindProgramOptimizeBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request_msgpack: _EgOctets


class JobOpCancel(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Cancel: JobOpCancelBody


class JobOpCancelBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    job_id: str


class JobOpResume(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Resume: JobOpResumeBody


class JobOpResumeBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    job_id: str


class JobOpScheduleCreate(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    ScheduleCreate: JobOpScheduleCreateBody


class JobOpScheduleCreateBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    exclusion_group: str | None = None
    max_run_s: Annotated[int | None, Field(ge=0)] = None
    max_tokens: Annotated[int | None, Field(ge=0)] = None
    min_spacing_s: Annotated[int | None, Field(ge=0)] = None
    period_s: Annotated[int | None, Field(ge=0)] = None
    graph: str
    name: str
    spec: Any
    task_kind: str


class JobOpScheduleDelete(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    ScheduleDelete: JobOpScheduleDeleteBody


class JobOpScheduleDeleteBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graph: str
    name: str


class JobOpScheduleGet(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    ScheduleGet: JobOpScheduleGetBody


class JobOpScheduleGetBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graph: str
    name: str


class JobOpScheduleList(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    ScheduleList: JobOpScheduleListBody


class JobOpScheduleListBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graph: str


class JobOpScheduleTicks(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    ScheduleTicks: JobOpScheduleTicksBody


class JobOpScheduleTicksBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graph: str
    limit: Annotated[int, Field(ge=0, le=4294967295)] | None = None
    name: str


class JobOpScheduleCalendar(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    ScheduleCalendar: JobOpScheduleCalendarBody


class JobOpScheduleCalendarBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    from_ms: Annotated[int, Field(ge=0)]
    graph: str
    to_ms: Annotated[int, Field(ge=0)]


class JobOpSchedulePause(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    SchedulePause: JobOpSchedulePauseBody


class JobOpSchedulePauseBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graph: str
    name: str


class JobOpScheduleResume(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    ScheduleResume: JobOpScheduleResumeBody


class JobOpScheduleResumeBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graph: str
    name: str
    seen: Any | None = None


class JobOpScheduleUpdate(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    ScheduleUpdate: JobOpScheduleUpdateBody


class JobOpScheduleUpdateBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    exclusion_group: str | None = None
    max_run_s: Annotated[int | None, Field(ge=0)] = None
    max_tokens: Annotated[int | None, Field(ge=0)] = None
    min_spacing_s: Annotated[int | None, Field(ge=0)] = None
    period_s: Annotated[int | None, Field(ge=0)] = None
    graph: str
    name: str
    spec: Any
    task_kind: str


class JobOpStatus(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Status: JobOpStatusBody


class JobOpStatusBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    job_id: str


class JobOpSubmit(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Submit: SubmitJobSpec


class JobOpWorkerCancel(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    WorkerCancel: JobOpWorkerCancelBody


class JobOpWorkerCancelBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    job_id: str
    lease_epoch: Annotated[int, Field(ge=0)]
    worker_instance: str


class JobOpWorkerCheckpoint(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    WorkerCheckpoint: JobOpWorkerCheckpointBody


class JobOpWorkerCheckpointBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    job_id: str
    label: str
    lease_epoch: Annotated[int, Field(ge=0)]
    progress: float
    state_ref: str | None = None
    worker_instance: str


class JobOpWorkerClaim(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    WorkerClaim: JobOpWorkerClaimBody


class JobOpWorkerClaimBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    capabilities: list[str] = Field(default_factory=list)
    lease_ms: Annotated[int, Field(ge=0)] | None = None
    worker_instance: str | None = None


class JobOpWorkerFail(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    WorkerFail: JobOpWorkerFailBody


class JobOpWorkerFailBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    job_id: str
    lease_epoch: Annotated[int, Field(ge=0)]
    reason_code: str
    worker_instance: str


class JobOpWorkerPublish(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    WorkerPublish: JobOpWorkerPublishBody


class JobOpWorkerPublishBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    job_id: str
    lease_epoch: Annotated[int, Field(ge=0)]
    worker_instance: str


class JobOpWorkerRenew(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    WorkerRenew: JobOpWorkerRenewBody


class JobOpWorkerRenewBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    job_id: str
    lease_epoch: Annotated[int, Field(ge=0)]
    lease_ms: Annotated[int, Field(ge=0)] | None = None
    worker_instance: str


class JobOpWorkerStage(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    WorkerStage: JobOpWorkerStageBody


class JobOpWorkerStageBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    job_id: str
    lease_epoch: Annotated[int, Field(ge=0)]
    result: JobResult
    worker_instance: str


class MethodAnalyticsJob(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["AnalyticsJob"]
    params: MethodAnalyticsJobParams


class MethodAnalyticsJobParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: JobOp


class SubmitJobSpec(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    actor: str | None = None
    backoff_ms: Annotated[int, Field(ge=0)] | None = None
    deadline_unix_ms: int | None = None
    graph: str
    io_bytes: Annotated[int, Field(ge=0)] | None = None
    kind: JobKind
    max_attempts: Annotated[int, Field(ge=0)] | None = None
    memory_bytes: Annotated[int, Field(ge=0)] | None = None
    output_bytes: Annotated[int, Field(ge=0)] | None = None
    priority: int | None = None
    purpose: str | None = None
    quota_cpu_ms: Annotated[int, Field(ge=0)] | None = None
    required_capabilities: list[str] = Field(default_factory=list)
    tenant: str | None = None
    worker_pool: str | None = None
    worker_region: str | None = None


class JobKindSourceQueryLogIngest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    SourceQueryLogIngest: JobKindSourceQueryLogIngestBody


class JobKindSourceQueryLogIngestBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    owner_scope: str = Field(default="")
    source: str
    tenant_scope: str = Field(default="")


class JobKindUsageCluster(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    UsageCluster: JobKindUsageClusterBody


class AnalyticalQuery0(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Unified: AnalyticalQueryUnifiedBody


class AnalyticalQueryUnifiedBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    plan_msgpack: _EgOctets


class AnalyticalQuery1(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Sparql: AnalyticalQuerySparqlBody


class AnalyticalQuerySparqlBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    base_iri: str = Field(default="")
    query: str
    type_convention: str = Field(default="")


AnalyticalQuery = AnalyticalQuery0 | AnalyticalQuery1


class JobKindAnalyticalQuery(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    AnalyticalQuery: JobKindAnalyticalQueryBody


class JobKindAnalyticalQueryBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    agent: str = Field(default="")
    query: AnalyticalQuery
    tenant_scope: str = Field(default="")


class JobKindUsageClusterBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    owner_scope: str = Field(default="")
    tenant_scope: str = Field(default="")
    term_bindings: list[UsageTermBinding] = Field(default_factory=list)


class UsageTermBinding(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    asset: str
    term: str


JobKind = (
    JobKindMineAssociate
    | JobKindDatasetProfile
    | JobKindQualityEvaluate
    | JobKindProgramOptimize
    | JobKindSourceQueryLogIngest
    | JobKindUsageCluster
    | JobKindAnalyticalQuery
    | JobKindDispatch
)


JobOp = (
    JobOpSubmit
    | JobOpStatus
    | JobOpCancel
    | JobOpResume
    | JobOpWorkerClaim
    | JobOpWorkerRenew
    | JobOpWorkerCheckpoint
    | JobOpWorkerStage
    | JobOpWorkerPublish
    | JobOpWorkerFail
    | JobOpWorkerCancel
    | JobOpScheduleCreate
    | JobOpScheduleDelete
    | JobOpScheduleGet
    | JobOpScheduleList
    | JobOpScheduleTicks
    | JobOpScheduleCalendar
    | JobOpSchedulePause
    | JobOpScheduleResume
    | JobOpScheduleUpdate
)
