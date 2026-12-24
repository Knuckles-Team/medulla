# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: messaging calls.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated, Any, Literal

from pydantic import BaseModel, ConfigDict, Field

from .._shared import _EgOctets


class CdcEvent(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    after: _EgOctets = Field(default_factory=bytes)
    before: _EgOctets = Field(default_factory=bytes)
    graph: str
    had_after: bool | None = None
    had_before: bool | None = None
    kind: CdcKind
    label: str | None = None
    node_id: str
    seq: Annotated[int, Field(ge=0)]
    target_id: str | None = None
    table: str = ""
    committed_at_ms: Annotated[int, Field(ge=0)] = 0


class CdcKind(str, Enum):
    ADDNODE = "AddNode"
    REMOVENODE = "RemoveNode"
    UPDATENODE = "UpdateNode"
    ADDEDGE = "AddEdge"
    REMOVEEDGE = "RemoveEdge"
    INSERT_ROW = "InsertRow"
    UPDATE_ROW = "UpdateRow"
    DELETE_ROW = "DeleteRow"


class CdcReadResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    epoch: Annotated[int, Field(ge=0)]
    events: list[CdcEvent]
    gap: bool
    head_seq: Annotated[int, Field(ge=0)]
    watermark: Annotated[int, Field(ge=0)]


class CepEvent(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    attrs: dict[str, Any] | None = None
    key: str
    ts: Annotated[int, Field(ge=0)]


class CepMatch(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    end_ts: Annotated[int, Field(ge=0)]
    events: list[CepEvent]
    start_ts: Annotated[int, Field(ge=0)]


class ChannelCreated(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    channel: str


class ChannelDepartureStatus(str, Enum):
    LEFT = "left"
    CLOSED = "closed"


class ChannelImprint(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    channel_id: str
    channel_type: ChannelType
    closed_at: Annotated[int, Field(ge=0)]
    created_at: Annotated[int, Field(ge=0)]
    creator: str
    message_count: Annotated[int, Field(ge=0)]
    participants: list[str]
    summary_embedding: list[float] | None = None
    topic_metadata: str | None = None


class ChannelMessage(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    payload: str
    sender: str
    timestamp: Annotated[int, Field(ge=0)]


class ChannelSummary(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    id: str
    members: Annotated[int, Field(ge=0)]
    type: ChannelType


class ChannelType(str, Enum):
    PEERTOPEER = "PeerToPeer"
    GROUP = "Group"


class ClassVolatility(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    class_: str = Field(..., alias="class")
    max_staleness_ms: Annotated[int, Field(ge=0)] | None = None
    volatility: VolatilityClass


class ConfirmToken(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    confirmed: bool
    delivery_tag: int


class ContinuousQueryResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    name: str
    through_seq: Annotated[int, Field(ge=0)]
    value: float


class FiredAction(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    action: _EgOctets = Field(default_factory=bytes)
    change_seq: Annotated[int, Field(ge=0)]
    fire_seq: Annotated[int, Field(ge=0)]
    graph: str
    node_id: str
    trigger: str


class FiredTriggersResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    epoch: Annotated[int, Field(ge=0)]
    fired: list[FiredAction]
    gap: bool
    head_seq: Annotated[int, Field(ge=0)]
    watermark: Annotated[int, Field(ge=0)]


class ForeignSourceFreshness(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    age_ms: Annotated[int, Field(ge=0)] | None = None
    max_staleness_ms: Annotated[int, Field(ge=0)] | None = None
    name: str
    stale: bool
    watermark: str | None = None


class FreshnessFeed(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    epoch: Annotated[int, Field(ge=0)]
    events: list[InvalidationEvent]
    foreign: list[ForeignSourceFreshness] = Field(default_factory=list)
    gap: bool
    head_version: Annotated[int, Field(ge=0)]
    policy: list[ClassVolatility] | None = None
    policy_diagnostics: list[str] = Field(default_factory=list)
    policy_version: Annotated[int, Field(ge=0)]


class IdempotentPublish(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    confirmed: bool
    delivered: Annotated[int, Field(ge=0)]
    duplicate: bool


class InvalidationEvent(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    classes: list[str] = Field(default_factory=list)
    edge_types: list[str] = Field(default_factory=list)
    scope: InvalidationScope
    version: Annotated[int, Field(ge=0)]


class InvalidationScope(str, Enum):
    CLASSES = "classes"
    ALL = "all"


class MethodDeclareExchange(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["DeclareExchange"]
    params: MethodDeclareExchangeParams


class MethodDeleteExchange(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["DeleteExchange"]
    params: MethodDeleteExchangeParams


class MethodBindQueue(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["BindQueue"]
    params: MethodBindQueueParams


class MethodUnbindQueue(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["UnbindQueue"]
    params: MethodUnbindQueueParams


class MethodPublish(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["Publish"]
    params: MethodPublishParams


class MethodDeclareQueue(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["DeclareQueue"]
    params: MethodDeclareQueueParams


class MethodPublishEx(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["PublishEx"]
    params: MethodPublishExParams


class MethodBrokerConsume(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["BrokerConsume"]
    params: MethodBrokerConsumeParams


class MethodBrokerAck(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["BrokerAck"]
    params: MethodBrokerAckParams


class MethodBrokerReject(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["BrokerReject"]
    params: MethodBrokerRejectParams


class MethodSweepExpired(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["SweepExpired"]
    params: MethodSweepExpiredParams


class MethodStreamDeclare(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["StreamDeclare"]
    params: MethodStreamDeclareParams


class MethodStreamPublish(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["StreamPublish"]
    params: MethodStreamPublishParams


class MethodStreamRead(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["StreamRead"]
    params: MethodStreamReadParams


class MethodStreamTrim(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["StreamTrim"]
    params: MethodStreamTrimParams


class MethodStreamCommitOffset(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["StreamCommitOffset"]
    params: MethodStreamCommitOffsetParams


class MethodStreamCommittedOffset(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["StreamCommittedOffset"]
    params: MethodStreamCommittedOffsetParams


class MethodPublishConfirmed(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["PublishConfirmed"]
    params: MethodPublishConfirmedParams


class MethodPublishIdempotent(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["PublishIdempotent"]
    params: MethodPublishIdempotentParams


class MethodBrokerAckTag(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["BrokerAckTag"]
    params: MethodBrokerAckTagParams


class MethodBrokerNackTag(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["BrokerNackTag"]
    params: MethodBrokerNackTagParams


class MethodBrokerRenewTag(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["BrokerRenewTag"]
    params: MethodBrokerRenewTagParams


class MethodCreateChannel(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["CreateChannel"]
    params: MethodCreateChannelParams


class MethodJoinChannel(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["JoinChannel"]
    params: MethodJoinChannelParams


class MethodLeaveChannel(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["LeaveChannel"]
    params: MethodLeaveChannelParams


class MethodCloseChannel(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["CloseChannel"]
    params: MethodCloseChannelParams


class MethodSendMessage(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["SendMessage"]
    params: MethodSendMessageParams


class MethodGetChannelMessages(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["GetChannelMessages"]
    params: MethodGetChannelMessagesParams


class MethodGetChannelMembers(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["GetChannelMembers"]
    params: MethodGetChannelMembersParams


class MethodCdcRead(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["CdcRead"]
    params: MethodCdcReadParams


class MethodRegisterContinuousQuery(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["RegisterContinuousQuery"]
    params: MethodRegisterContinuousQueryParams


class MethodReadContinuousQuery(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ReadContinuousQuery"]
    params: MethodReadContinuousQueryParams


class MethodDropContinuousQuery(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["DropContinuousQuery"]
    params: MethodDropContinuousQueryParams


class MethodWatch(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["Watch"]
    params: MethodWatchParams


class MethodAwaitWatermark(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["AwaitWatermark"]
    params: MethodAwaitWatermarkParams


class MethodRegisterTrigger(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["RegisterTrigger"]
    params: MethodRegisterTriggerParams


class MethodDropTrigger(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["DropTrigger"]
    params: MethodDropTriggerParams


class MethodListTriggers(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ListTriggers"]
    params: MethodListTriggersParams


class MethodFiredTriggers(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FiredTriggers"]
    params: MethodFiredTriggersParams


class MethodCepSubscribe(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["CepSubscribe"]
    params: MethodCepSubscribeParams


class MethodCepPoll(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["CepPoll"]
    params: MethodCepPollParams


class MethodCepUnsubscribe(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["CepUnsubscribe"]
    params: MethodCepUnsubscribeParams


class MethodFreshnessFeed(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FreshnessFeed"]
    params: MethodFreshnessFeedParams


class MethodBindQueueParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    exchange: str
    queue: str
    routing_key: str


class MethodBrokerAckParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    consumer: str = ""
    node_id: str
    now_ms: Annotated[int, Field(ge=0)] | None = None
    queue: str


class MethodBrokerAckTagParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    consumer: str
    delivery_tag: int
    now_ms: Annotated[int, Field(ge=0)] | None = None


class MethodBrokerConsumeParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    consumer: str
    group: str
    lease_ms: Annotated[int, Field(ge=0)]
    now_ms: Annotated[int, Field(ge=0)]
    prefetch: Annotated[int, Field(ge=0)]
    queue: str


class MethodBrokerNackTagParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    consumer: str
    delivery_tag: int
    now_ms: Annotated[int, Field(ge=0)]
    requeue: bool


class MethodBrokerRejectParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    node_id: str
    now_ms: Annotated[int, Field(ge=0)]
    queue: str
    requeue: bool


class MethodBrokerRenewTagParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    consumer: str
    delivery_tag: int
    lease_ms: Annotated[int, Field(ge=0)]
    now_ms: Annotated[int, Field(ge=0)]


class MethodCdcReadParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    from_seq: Annotated[int, Field(ge=0)]
    graph: str
    limit: Annotated[int, Field(ge=0)] | None = None


class MethodCepPollParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    sub_id: Annotated[int, Field(ge=0)]
    timeout_ms: Annotated[int, Field(ge=0)] | None = None


class MethodCepSubscribeParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    buffer: Annotated[int, Field(ge=0)] | None = None
    pattern_msgpack: _EgOctets


class MethodCepUnsubscribeParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    sub_id: Annotated[int, Field(ge=0)]


class MethodCloseChannelParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    channel_id: str
    summary_embedding: list[float] | None = None
    topic_metadata: str | None = None


class MethodCreateChannelParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    channel_id: str
    channel_type: ChannelType
    creator: str
    initial_members: list[str]


class MethodDeclareExchangeParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    exchange: str
    kind: str


class MethodDeclareQueueParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    dl_exchange: str | None = None
    dl_routing_key: str | None = None
    max_delivery_count: Annotated[int, Field(ge=0)] | None = None
    max_priority: Annotated[int, Field(ge=0, le=255)] | None = None
    message_ttl_ms: Annotated[int, Field(ge=0)] | None = None
    queue: str
    queue_expiry_ms: Annotated[int, Field(ge=0)] | None = None


class MethodDeleteExchangeParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    exchange: str


class MethodDropContinuousQueryParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    name: str


class MethodDropTriggerParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    name: str


class MethodFiredTriggersParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    from_seq: Annotated[int, Field(ge=0)]
    graph: str
    limit: Annotated[int, Field(ge=0)] | None = None


class MethodFreshnessFeedParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    after_version: Annotated[int, Field(ge=0)]
    limit: Annotated[int, Field(ge=0)] | None = None
    policy_after: Annotated[int, Field(ge=0)] | None = None


class MethodGetChannelMembersParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    channel_id: str


class MethodGetChannelMessagesParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    channel_id: str
    limit: Annotated[int, Field(ge=0)] | None = None


class MethodJoinChannelParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    agent_id: str
    channel_id: str


class MethodLeaveChannelParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    agent_id: str
    channel_id: str


class MethodListTriggersParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graph: str


class MethodPublishConfirmedParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    delay_ms: Annotated[int, Field(ge=0)] | None = None
    exchange: str
    now_ms: Annotated[int, Field(ge=0)] | None = None
    payload: _EgOctets
    priority: int | None = None
    routing_key: str
    ttl_ms: Annotated[int, Field(ge=0)] | None = None


class MethodPublishExParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    delay_ms: Annotated[int, Field(ge=0)] | None = None
    exchange: str
    now_ms: Annotated[int, Field(ge=0)] | None = None
    payload: _EgOctets
    priority: int | None = None
    routing_key: str
    ttl_ms: Annotated[int, Field(ge=0)] | None = None


class MethodPublishIdempotentParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    delay_ms: Annotated[int, Field(ge=0)] | None = None
    exchange: str
    now_ms: Annotated[int, Field(ge=0)] | None = None
    payload: _EgOctets
    priority: int | None = None
    producer_id: str | None = None
    routing_key: str
    seq: int | None = None
    ttl_ms: Annotated[int, Field(ge=0)] | None = None


class MethodPublishParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    exchange: str
    payload: _EgOctets
    routing_key: str


class MethodReadContinuousQueryParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    name: str


class MethodRegisterContinuousQueryParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    name: str
    spec_msgpack: _EgOctets


class MethodRegisterTriggerParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    action_msgpack: _EgOctets = Field(default_factory=bytes)
    graph: str
    label: str | None = None
    name: str
    op: str


class MethodSendMessageParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    channel_id: str
    payload: str
    sender: str


class MethodStreamCommitOffsetParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    group: str
    offset: int
    stream: str


class MethodStreamCommittedOffsetParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    group: str
    stream: str


class MethodStreamDeclareParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    max_age_ms: Annotated[int, Field(ge=0)] | None = None
    max_messages: Annotated[int, Field(ge=0)] | None = None
    stream: str


class MethodStreamPublishParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    now_ms: Annotated[int, Field(ge=0)]
    payload: _EgOctets
    stream: str


class MethodStreamReadParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    from_offset: int
    max: Annotated[int, Field(ge=0)]
    stream: str


class MethodStreamTrimParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    now_ms: Annotated[int, Field(ge=0)]
    stream: str


class MethodSweepExpiredParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    now_ms: Annotated[int, Field(ge=0)]


class MethodUnbindQueueParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    exchange: str
    queue: str
    routing_key: str


class MethodWatchParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    from_seq: Annotated[int, Field(ge=0)]
    graph: str
    label: str | None = None
    timeout_ms: Annotated[int, Field(ge=0)] | None = None


class MethodAwaitWatermarkParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    at_least: Annotated[int, Field(ge=0)]
    deadline_ms: Annotated[int, Field(ge=0)]
    resource: str


class TriggerInfo(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    fire_count: Annotated[int, Field(ge=0)]
    graph: str
    label: str | None = None
    name: str
    op: str


class VolatilityClass(str, Enum):
    IMMUTABLE = "immutable"
    SLOW = "slow"
    FAST = "fast"
    LIVE = "live"


class WatchBatch(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    epoch: Annotated[int, Field(ge=0)] | None = None
    events: list[CdcEvent]
    gap: bool | None = None
    head_seq: Annotated[int, Field(ge=0)] | None = None
    next_seq: Annotated[int, Field(ge=0)]
    watermark: Annotated[int, Field(ge=0)] | None = None


class WatermarkAwaited(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    reached: bool
    watermark: Annotated[int, Field(ge=0)]


BrokerConsumeResultValue = Annotated[tuple[str, Any], Field(min_length=2, max_length=2)]


BrokerConsumeResult = BrokerConsumeResultValue | None


CepPollResult = list[CepMatch]


ChannelDeparture = ChannelImprint | ChannelDepartureStatus


GetChannelMessagesResult = list[ChannelMessage]


ListChannelsResult = list[ChannelSummary]


ListTriggersResult = list[TriggerInfo]


StreamCommittedOffsetResult = int | None


StreamReadResultValueItem = Annotated[
    tuple[int, _EgOctets],
    Field(
        min_length=2,
        max_length=2,
    ),
]


StreamReadResult = list[StreamReadResultValueItem]
