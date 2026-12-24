# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: run.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated, Literal

from pydantic import BaseModel, ConfigDict, Field

from .._shared import _EgOctets
from .shared_mutation import MutationScopeIdentity
from .shared_work import SubmitWorkItemRequest, WorkItemView


class CommitOutcomeBundle(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    artifacts: list[OutcomeArtifactRef] = Field(default_factory=list)
    capability_digest: str
    catalog_digest: str
    completeness: OutcomeCompleteness
    delegation_id: str
    delegator_id: str
    event_sequence: Annotated[int, Field(ge=0)]
    executor_lease_actor: str
    fence_token: Annotated[int, Field(ge=0)]
    langfuse_observation_refs: CommitOutcomeBundleLangfuseObservationRefs = Field(
        default_factory=list
    )
    missing_refs: list[str] = Field(default_factory=list)
    model_digest: str
    outbox_id: str
    outcome: str
    outcome_ref: str
    policy_digest: str
    result_digest: str | None = None
    result_ref: str | None = None
    run_id: str
    schema_version: Annotated[int, Field(ge=0, le=65535)]
    selected_agent_id: str
    tool_call_refs: list[str] = Field(default_factory=list)
    trace_ref: str
    work_item_id: str


class CommittedRunCompletion(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    commit_sequence: Annotated[int, Field(ge=0)]
    ordinal: Annotated[int, Field(ge=0)]
    payload: RunCompletionPayload
    payload_digest: str
    scope: MutationScopeIdentity


class LangfuseObservationRef(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    digest: str
    observation_id: str


class MethodCommitWorkItemResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["CommitWorkItemResult"]
    params: MethodCommitWorkItemResultParams


class MethodCommitWorkItemResultParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    error_ref: str | None = None
    fencing_token: Annotated[int, Field(ge=0)]
    idempotency_key: str
    lease_epoch: Annotated[int, Field(ge=0)]
    now_ms: Annotated[int, Field(ge=0)]
    outcome: str
    outcome_extension: TerminalOutcomeExtension | None = None
    result_ref: str | None = None
    retryable: bool | None = None
    run_completion: RunCompletionInput | None = None
    tenant: str
    work_item_id: str
    worker_id: str


class OutcomeArtifactRef(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    artifact_ref: str
    classification: str
    digest: str
    kind: str
    size_bytes: Annotated[int, Field(ge=0)]


class OutcomeCompleteness(str, Enum):
    COMPLETE = "complete"
    DEGRADED = "degraded"
    RECONCILING = "reconciling"


class ReceiptNode(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    delegation_id: str
    fence_token: Annotated[int, Field(ge=0)]
    kind: ReceiptNodeKind
    node_id: str
    outbox_id: str
    payload_digest: str
    payload_ref: str
    properties_msgpack: _EgOctets
    result_ref: str | None = None
    run_id: str
    work_item_id: str


class ReceiptNodeKind(str, Enum):
    RUN_TRACE = "run_trace"
    TOOL_CALL = "tool_call"
    OUTCOME_EVALUATION = "outcome_evaluation"
    MODEL_REQUEST = "model_request"
    RECURSIVE_TRACE_NODE = "recursive_trace_node"


class TimingPhase(str, Enum):
    REQUEST = "request"
    RUN = "run"
    QUEUE = "queue"
    TOOL = "tool"


class PhaseTiming(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    duration_ms: Annotated[int, Field(ge=0)]
    phase: TimingPhase


class RunCompletionInput(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    run_id: str
    schema_version: Annotated[int, Field(ge=0)]
    timings: list[PhaseTiming] = Field(default_factory=list)
    usage: RunUsage | None = None


class RunCompletionPayload(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    batch_id: str
    completion: RunCompletionInput
    error_ref: str | None = None
    outcome: str
    result_ref: str | None = None
    tenant: str
    work_item_id: str


class RunEvent(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    capability_digest: str
    carrier_digest: str
    catalog_digest: str
    completeness: OutcomeCompleteness
    cursor_token: str
    delegation_id: str
    delegator_id: str
    event_sequence: Annotated[int, Field(ge=0)]
    executor_lease_actor: str
    fence_token: Annotated[int, Field(ge=0)]
    kind: str
    missing_refs: list[str] = Field(default_factory=list)
    model_digest: str
    outbox_id: str
    outcome: str
    outcome_ref: str | None = None
    payload_digest: str
    policy_digest: str
    result_ref: str | None = None
    run_id: str
    schema_version: Annotated[int, Field(ge=0, le=65535)]
    selected_agent_id: str
    timestamp_ms: Annotated[int, Field(ge=0)]
    tool_call_ref: str | None = None
    work_item_id: str


class RunUsage(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    input_tokens: Annotated[int, Field(ge=0)] | None = None
    output_tokens: Annotated[int, Field(ge=0)] | None = None
    requests: Annotated[int, Field(ge=0)] | None = None
    tool_calls: Annotated[int, Field(ge=0)] | None = None
    total_tokens: Annotated[int, Field(ge=0)] | None = None


class RunWorkItemView(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    admission: SubmitWorkItemRequest
    run_completion: CommittedRunCompletion | None = None
    work_item: WorkItemView


class SessionTimingRecord(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    duration_ms: Annotated[int, Field(ge=0)]
    phase: TimingPhase
    run_id: str
    turn_index: Annotated[int, Field(ge=0)]


class SessionUsage(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    context_id: str
    count_coverage: dict[str, Annotated[int, Field(ge=0)]]
    counts: dict[str, Annotated[int, Field(ge=0)]]
    expected_runs: Annotated[int, Field(ge=0)]
    inventory_complete: bool
    missing_runs: Annotated[int, Field(ge=0)]
    recorded_runs: Annotated[int, Field(ge=0)]
    turn_timings: list[SessionTimingRecord] | None = None


class TerminalOutcomeExtension(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    outcome_bundle: CommitOutcomeBundle
    receipt_nodes: list[ReceiptNode] = Field(default_factory=list)
    run_event: RunEvent


CommitOutcomeBundleLangfuseObservationRefs = list[LangfuseObservationRef]


GetRunWorkItemResult = RunWorkItemView | None
