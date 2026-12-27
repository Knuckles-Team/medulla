"""Every write of the gateway that names or picks rows, against the rows of others.

MEDULLA-IDENTITY-R760.5: whoever may write to a graph changes the rows of it they may
read, and no other. A write answers for a row it may not read as for a missing one.
"""

from __future__ import annotations

import asyncio
import re
import time
from collections.abc import Callable, Iterator
from typing import Any

import msgpack
import pytest

from identity.row_sight_setup import KINDS, VECTOR, RowSightSetup, row_sight_setup
from medulla.client import EngineResponseError, SyncMedullaClient

pytestmark = pytest.mark.spec("MEDULLA-IDENTITY-R760.5")

#: One write: the method and its parameters, for a row id and the label of all the rows.
Write = Callable[[str, str], tuple[str, dict[str, Any]]]

TAKEN = "taken-by-the-caller"
OTHER_VECTOR = [1.0, 0.0, 0.0, -1.0]
POSE = {
    "translation": {"x": 1.0, "y": 0.0, "z": 0.0},
    "rotation": {"x": 0.0, "y": 0.0, "z": 0.0, "w": 1.0},
    "scale": {"x": 1.0, "y": 1.0, "z": 1.0},
}


def _pack(value: Any) -> bytes:
    return msgpack.packb(value, use_bin_type=True)


def _now() -> int:
    return int(time.time() * 1000)


def _batch(**operation: Any) -> tuple[str, dict[str, Any]]:
    return "Batch", {"operations": [operation]}


def _batch_update(**operation: Any) -> tuple[str, dict[str, Any]]:
    return "BatchUpdate", {"operations_msgpack": _pack([operation])}


CAS = {"conditions_msgpack": _pack({}), "updates_msgpack": _pack({"word": TAKEN})}
CLAIM = {"updates_msgpack": _pack({"status": "claimed", "word": TAKEN})}
MEMORY = {"now_ms": _now() + 10**9, "half_life_ms": 1}

#: The writes that name a row by id.
NAMED: dict[str, Write] = {
    "cas": lambda i, _: ("CompareAndSetNodeFields", {"node_id": i, **CAS}),
    "remove": lambda i, _: ("RemoveNode", {"node_id": i}),
    "reinforce": lambda i, _: ("Reinforce", {"node_id": i, "now_ms": 5, "weight": 3.0}),
    "decay_node": lambda i, _: ("DecayNode", {"node_id": i, **MEMORY}),
    "decay_memories": lambda i, _: ("DecayMemories", {"ids": [i], **MEMORY}),
    "touch": lambda i, _: ("TouchNodes", {"node_ids": [i]}),
    "evict_mark": lambda i, _: (
        "EvictBelow",
        {"ids": [i], "threshold": 99.0, "delete": False},
    ),
    "evict_delete": lambda i, _: (
        "EvictBelow",
        {"ids": [i], "threshold": 99.0, "delete": True},
    ),
    "maintain": lambda i, _: (
        "Maintain",
        {"ids": [i], **MEMORY, "evict_threshold": 99.0, "delete": True},
    ),
    "pose": lambda i, _: ("SetPose", {"node_id": i, "pose_msgpack": _pack(POSE)}),
    "append_step": lambda i, _: (
        "AppendStep",
        {"traj_id": i, "action_msgpack": _pack({"a": 1}), "reward": 1.0, "t": 1},
    ),
    "embedding": lambda i, _: (
        "AddEmbedding",
        {"node_id": i, "embedding": OTHER_VECTOR},
    ),
    "consolidate": lambda i, _: (
        "Consolidate",
        {"episodic_ids": [i], "semantic_props_msgpack": _pack({"type": "Semantic"})},
    ),
    "batch_read": lambda i, _: _batch(op="GetNodeProperties", node_id=i),
    "batch_cas": lambda i, _: _batch(op="CompareAndSetNodeFields", node_id=i, **CAS),
    "batch_reinforce": lambda i, _: _batch(
        op="Reinforce", node_id=i, now_ms=5, weight=3.0
    ),
    "batch_update_remove": lambda i, _: _batch_update(op="remove_node", id=i),
    "batch_update_embedding": lambda i, _: _batch_update(
        op="add_embedding", id=i, embedding=OTHER_VECTOR
    ),
    "broker_ack": lambda i, _: (
        "BrokerAck",
        {"queue": "q", "node_id": i, "consumer": "c", "now_ms": _now()},
    ),
    "broker_reject": lambda i, _: (
        "BrokerReject",
        {"queue": "q", "node_id": i, "requeue": False, "now_ms": _now()},
    ),
}
#: The writes that put a row whether the graph holds it or not: a hidden one is refused.
PUTS: dict[str, Write] = {
    "add": lambda i, _: (
        "AddNode",
        {"node_id": i, "properties_msgpack": _pack({"word": TAKEN})},
    ),
    "batch_update_add": lambda i, _: _batch_update(
        op="add_node", id=i, properties={"word": TAKEN}
    ),
    "batch_update_upsert": lambda i, _: _batch_update(
        op="upsert_node", id=i, properties={"word": TAKEN}
    ),
    "summary_id": lambda i, _: (
        "CreateSummaryNode",
        {"level": 1, "child_ids": [], "props_msgpack": _pack({"id": i, "word": TAKEN})},
    ),
    "trajectory_id": lambda i, _: (
        "StartTrajectory",
        {"props_msgpack": _pack({"id": i, "word": TAKEN})},
    ),
}
#: The writes that link to a row or leave a stored one as it is. They change no content.
LINKS: dict[str, Write] = {
    "create_if_absent": lambda i, _: (
        "CreateNodeIfAbsent",
        {"node_id": i, "properties_msgpack": _pack({"word": TAKEN})},
    ),
    "batch_create_if_absent": lambda i, _: _batch(
        op="CreateNodeIfAbsent", node_id=i, properties_msgpack=_pack({"word": TAKEN})
    ),
    "summary_child": lambda i, _: (
        "CreateSummaryNode",
        {"level": 1, "child_ids": [i], "props_msgpack": _pack({"type": "Summary"})},
    ),
    "scene_parent": lambda i, _: (
        "AddSceneObject",
        {"pose_msgpack": _pack(POSE), "parent": i},
    ),
    "reparent": lambda i, _: ("Reparent", {"node_id": i, "new_parent": None}),
}
#: The writes that pick a row themselves.
PICKS: dict[str, Write] = {
    "claim": lambda _, label: ("ClaimNext", {"label": label, **CLAIM}),
    "batch_claim": lambda _, label: _batch(op="ClaimNext", label=label, **CLAIM),
}


@pytest.fixture
def only_shared() -> Iterator[RowSightSetup]:
    """The rows as their owners shared them: for reading."""
    with row_sight_setup() as setup:
        # The rows of others stand first in the order of a claim.
        for place, kind in enumerate(sorted(KINDS, key=lambda kind: kind == "own")):
            writer = {"own": setup.reader, "foreign": setup.system}.get(
                kind, setup.author
            )
            _send(
                writer,
                "CompareAndSetNodeFields",
                {
                    "node_id": setup.ids[kind],
                    "conditions_msgpack": _pack({}),
                    "updates_msgpack": _pack(
                        {"status": "pending", "seq": place, "importance": 5.0}
                    ),
                },
            )
        yield setup


@pytest.fixture
def rows(only_shared: RowSightSetup) -> RowSightSetup:
    """The owner of the shared row lets everybody who reads it change it too."""
    node = only_shared.ids["shared"]
    only_shared.author.nodes.compare_and_set(
        node, {}, {"_grant_rights": {"*": "write"}}
    )
    return only_shared


def _send(client: SyncMedullaClient, method: str, params: dict[str, Any]) -> Any:
    call = client._client._send(method, params)
    return asyncio.run_coroutine_threadsafe(call, client._loop).result(timeout=60)


def _answer(client: SyncMedullaClient, method: str, params: dict[str, Any]) -> str:
    try:
        return str(_send(client, method, params))
    except EngineResponseError as refused:
        return f"refused: {refused}"


def _state(rows: RowSightSetup) -> dict[str, str]:
    """Every row with its embedding, as its own reader or the engine sees it."""
    scores = dict(rows.system.graph.semantic_search(VECTOR, 1000))
    state = {}
    for kind, node in rows.ids.items():
        client = rows.holder if kind == "marked" else rows.system
        held = client.nodes.has(node)
        content = client.nodes.properties(node) if held else None
        state[kind] = f"{content} {scores.get(node)}"
    return state


def _neutral(answer: str, *names: str) -> str:
    """The answer without the ids, digests and times that differ from call to call."""
    for name in names:
        answer = answer.replace(name, "ROW")
    return re.sub(r"[0-9a-f]{12,}|cause-\w+|\d{10,}", "N", answer)


HIDDEN = ("private", "named", "marked", "sourced", "foreign")


@pytest.mark.parametrize("kind", HIDDEN)
@pytest.mark.parametrize("way", [*NAMED, *PUTS, *LINKS])
def test_a_hidden_row_is_neither_changed_nor_told(
    rows: RowSightSetup, way: str, kind: str
) -> None:
    write = {**NAMED, **PUTS, **LINKS}[way]
    before = _state(rows)
    method, params = write(rows.ids[kind], rows.label)
    answer = _answer(rows.reader, method, params)
    assert _state(rows) == before, answer
    assert rows.told(answer) == set(), answer
    if way in PUTS:
        assert "INVALID_ARGUMENT" in answer and "does not exist" in answer, answer
    elif way in NAMED:
        missing = f"none-{rows.word}"
        method, params = write(missing, rows.label)
        absent = _answer(rows.reader, method, params)
        if way in ("cas", "remove", "embedding", *_batch_updates()):
            # These refuse a hidden row with the text for a missing one.
            assert "does not exist" in answer, answer
        else:
            assert _neutral(answer, rows.ids[kind]) == _neutral(absent, missing)


def _batch_updates() -> tuple[str, ...]:
    return tuple(way for way in NAMED if way.startswith("batch_update"))


@pytest.mark.parametrize("kind", ["own", "shared"])
@pytest.mark.parametrize(
    "way", ["cas", "reinforce", "decay_node", "embedding", "batch_cas", "evict_mark"]
)
def test_a_readable_row_is_changed(rows: RowSightSetup, way: str, kind: str) -> None:
    before = _state(rows)
    method, params = NAMED[way](rows.ids[kind], rows.label)
    answer = _answer(rows.reader, method, params)
    after = _state(rows)
    assert not answer.startswith("refused"), answer
    assert {k for k in KINDS if after[k] != before[k]} == {kind}, answer


@pytest.mark.spec("MEDULLA-IDENTITY-R760.35")
@pytest.mark.parametrize(
    "way",
    ["cas", "reinforce", "decay_node", "embedding", "batch_cas", "evict_mark", *PICKS],
)
def test_a_row_shared_for_reading_is_changed_by_its_owner_only(
    only_shared: RowSightSetup, way: str
) -> None:
    """Named, the row is refused. A write that picks its row passes over it."""
    rows = only_shared
    before = _state(rows)
    if way in PICKS:
        method, params = PICKS[way]("", rows.label)
        told = [rows.told(_answer(rows.reader, method, params)) for _ in range(2)]
        assert told == [{"own"}, set()]
        before.pop("own")
    else:
        answer = _answer(rows.reader, *NAMED[way](rows.ids["shared"], rows.label))
        assert "is shared with you for reading" in answer
    after = _state(rows)
    assert {kind for kind in before if after[kind] != before[kind]} == set()


@pytest.mark.parametrize("way", PICKS)
def test_a_claim_takes_only_rows_the_caller_may_read(
    rows: RowSightSetup, way: str
) -> None:
    """The hidden rows stand before the own one and stay as they are."""
    before = _state(rows)
    method, params = PICKS[way]("", rows.label)
    told = [rows.told(_answer(rows.reader, method, params)) for _ in range(3)]
    after = _state(rows)
    assert told == [{"shared"}, {"own"}, set()]
    assert {k for k in KINDS if after[k] != before[k]} == {"shared", "own"}


# spec: MEDULLA-IDENTITY-R760.5
@pytest.mark.spec("MEDULLA-IDENTITY-R760.4")
@pytest.mark.parametrize("way", PICKS)
def test_a_claim_takes_no_ownership_of_a_readable_row(
    rows: RowSightSetup, way: str
) -> None:
    before = _state(rows)
    owner = rows.system.nodes.properties(rows.ids["own"])["_owner_id"]
    keys = {"status": "claimed", "_owner_id": owner, "_grants": owner}
    claim = {"label": rows.label, "updates_msgpack": _pack(keys)}
    if way == "claim":
        answer = _answer(rows.reader, "ClaimNext", claim)
    else:
        answer = _answer(rows.reader, *_batch(op="ClaimNext", **claim))
    assert "only its owner" in answer, answer
    assert _state(rows) == before


def test_a_list_of_memories_changes_the_readable_ones_only(rows: RowSightSetup) -> None:
    before = _state(rows)
    everything = list(rows.ids.values())
    answer = _answer(rows.reader, "DecayMemories", {"ids": everything, **MEMORY})
    after = _state(rows)
    assert {k for k in KINDS if after[k] != before[k]} == {"own", "shared"}, answer
    assert re.search(r"\b2\b", answer), answer


#: The writes that go over the whole graph.
SWEEPS: dict[str, Callable[[SyncMedullaClient, str], tuple[str, dict[str, Any]]]] = {
    "decay_sweep": lambda _, __: (
        "DecaySweep",
        {"half_life_secs": 0.001, "floor": 99.0, "prune": True},
    ),
    "prune": lambda _, __: ("PruneByLifecycle", {"max_age_secs": 0, "min_score": 99.0}),
    "compact": lambda _, label: (
        "CompactNodesByType",
        {"node_type": label, "threshold": 0},
    ),
    "import": lambda client, _: (
        "FromMsgpack",
        {"msgpack": _send(client, "ToMsgpack", {})},
    ),
    "clear": lambda _, __: ("ClearGraph", {}),
}


@pytest.mark.parametrize("way", SWEEPS)
def test_a_sweep_leaves_the_hidden_rows(rows: RowSightSetup, way: str) -> None:
    """The rows and embeddings of others stay, and the answer holds none of them."""
    before = _state(rows)
    try:
        method, params = SWEEPS[way](rows.reader, rows.label)
    except EngineResponseError as refused:
        pytest.fail(f"the caller cannot read its own rows: {refused}")
    answer = _answer(rows.reader, method, params)
    after = _state(rows)
    changed = {kind for kind in KINDS if after[kind] != before[kind]}
    assert not changed & set(HIDDEN), answer
    assert not rows.told(answer) & set(HIDDEN), answer
    if way == "clear":
        assert answer.startswith("refused"), answer
