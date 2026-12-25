"""A stored row is a property map, whichever method writes it and whoever calls.

Without sign-in no rule about rights judges the rows, so their form is judged where
every row is stored (MEDULLA-UNIFIED-DATA-PLANE-R798.4).
"""

from __future__ import annotations

import uuid
from collections.abc import Callable, Iterator
from typing import Any

import msgpack
import pytest
from test_native_no_auth_served import ok, rpc, server

pytestmark = [
    pytest.mark.no_engine,  # The module owns a process without sign-in.
    pytest.mark.spec("MEDULLA-UNIFIED-DATA-PLANE-R798.4"),
]

_ENDS = {"source_id": "first", "target_id": "second"}
Call = Callable[[str, dict[str, Any]], dict[str, Any]]

#: What stands in the place of the properties, and none of it is a property map.
NOT_A_MAP = {
    "a number": b"\x00",
    "a list": msgpack.packb([1]),
    "text": msgpack.packb("region"),
    "nothing": b"",
    "a map without its value": b"\x81\xa1a",
    "a map and a rest": msgpack.packb({"a": 1}) + b"\x00",
    "a key that is a number": msgpack.packb({1: 1}),
    "the same key twice": b"\x82\xa1a\x01\xa1a\x02",
}


@pytest.fixture(scope="module")
def engine(tmp_path_factory: pytest.TempPathFactory) -> Iterator[Any]:
    # A transaction is kept only by a store with a data key.
    key = {"MEDULLA_ENCRYPTION_KEY": "test-medulla-encryption-key"}
    with server(tmp_path_factory.mktemp("row-shape"), extra_env=key) as sock:
        yield sock


@pytest.fixture
def call(engine: Any) -> Call:
    """A call of the local owner; the graph holds two rows and an edge."""

    def send(method: str, params: dict[str, Any] | None = None) -> dict[str, Any]:
        return rpc(engine, method, params, key=uuid.uuid4().hex)

    ok(send("ClearGraph"))
    for name in ("first", "second"):
        row = msgpack.packb({"type": "Shape", "name": name, "status": "pending"})
        ok(send("AddNode", {"node_id": name, "properties_msgpack": row}))
    relation = msgpack.packb({"relationship": "knows"})
    ok(send("AddEdge", {**_ENDS, "properties_msgpack": relation}))
    return send


def _operations(row: Any, *names: str) -> bytes:
    shapes = {
        "add_node": {"op": "add_node", "id": "new", "properties": row},
        "upsert_node": {"op": "upsert_node", "id": "first", "properties": row},
        "add_edge": {
            "op": "add_edge",
            "source": "first",
            "target": "second",
            "properties": row,
        },
    }
    return msgpack.packb([shapes[name] for name in names])


def _image(call: Call, row: bytes, *, edge: bool = False) -> bytes:
    """The image of the graph with one more row, or one more edge."""
    image = msgpack.unpackb(bytes(ok(call("ToMsgpack"))), raw=False)
    nodes, edges = (image["nodes"], image["edges"])
    if edge:
        edges.append(["first", "second", list(row)])
    else:
        nodes.append(["new", list(row)])
    return msgpack.packb(image)


def _transaction(call: Call, method: str, params: dict[str, Any]) -> dict[str, Any]:
    txn = ok(call("BeginTxn", {"graph": None, "isolation": None}))
    txn = txn["txn_id"] if isinstance(txn, dict) else txn
    staged = call(method, {"txn_id": txn, **params})
    if staged.get("error"):
        return staged
    return call("Commit", {"txn_id": txn, "idempotency_key": None})


NEXT_CENTURY = 4_102_444_800_000

#: Every method that takes the bytes of a row, or values that become one. `Consolidate`
#: is not here: its row is bound to a receipt by the digest of its JSON object.
DOORS: dict[str, Callable[[Call, bytes], dict[str, Any]]] = {
    "AddNode": lambda call, row: call(
        "AddNode", {"node_id": "new", "properties_msgpack": row}
    ),
    "AddNode over a row": lambda call, row: call(
        "AddNode", {"node_id": "first", "properties_msgpack": row}
    ),
    "CreateNodeIfAbsent": lambda call, row: call(
        "CreateNodeIfAbsent", {"node_id": "new", "properties_msgpack": row}
    ),
    "CompareAndSetNodeFields": lambda call, row: call(
        "CompareAndSetNodeFields",
        {
            "node_id": "first",
            "conditions_msgpack": msgpack.packb({}),
            "updates_msgpack": row,
        },
    ),
    "ClaimNext": lambda call, row: call(
        "ClaimNext", {"label": "Shape", "updates_msgpack": row}
    ),
    "Batch": lambda call, row: call(
        "Batch",
        {
            "operations": [
                {
                    "op": "CreateNodeIfAbsent",
                    "node_id": "new",
                    "properties_msgpack": row,
                }
            ]
        },
    ),
    "CreateSummaryNode": lambda call, row: call(
        "CreateSummaryNode", {"level": 0, "child_ids": [], "props_msgpack": row}
    ),
    "StartTrajectory": lambda call, row: call(
        "StartTrajectory", {"props_msgpack": row}
    ),
    "AddSceneObject": lambda call, row: call(
        "AddSceneObject", {"pose_msgpack": row, "parent": None}
    ),
    "SetPose": lambda call, row: call(
        "SetPose", {"node_id": "first", "pose_msgpack": row}
    ),
    "AddEdge": lambda call, row: call("AddEdge", {**_ENDS, "properties_msgpack": row}),
    "SupersedeEdge": lambda call, row: call(
        "SupersedeEdge",
        {
            **_ENDS,
            "properties_msgpack": row,
            "prior_source": "first",
            "prior_target": "second",
            "prior_relationship": "knows",
            "valid_at": NEXT_CENTURY,
            "tx_now": NEXT_CENTURY,
        },
    ),
    "TxnAddNode": lambda call, row: _transaction(
        call, "TxnAddNode", {"node_id": "new", "properties_msgpack": row, "graph": None}
    ),
    "TxnAddEdge": lambda call, row: _transaction(
        call, "TxnAddEdge", {**_ENDS, "properties_msgpack": row, "graph": None}
    ),
    "TxnCas": lambda call, row: _transaction(
        call,
        "TxnCas",
        {
            "node_id": "first",
            "conditions_msgpack": msgpack.packb({}),
            "updates_msgpack": row,
            "graph": None,
        },
    ),
    "FromMsgpack": lambda call, row: call(
        "FromMsgpack", {"msgpack": _image(call, row)}
    ),
    "FromMsgpack with an edge": lambda call, row: call(
        "FromMsgpack", {"msgpack": _image(call, row, edge=True)}
    ),
    "Reconcile": lambda call, row: call(
        "Reconcile", {"graph_name": "__commons__", "msgpack": _image(call, row)}
    ),
    "ApplyLedger": lambda call, row: call(
        "ApplyLedger", {"transactions": [f"ADD_NODE|new|{row.hex()}"]}
    ),
    "ApplyLedger with an edge": lambda call, row: call(
        "ApplyLedger", {"transactions": [f"ADD_EDGE|first|second|{row.hex()}"]}
    ),
}

#: The doors of a batch take values, not bytes.
NO_ROW = {"a number": 0, "a list": [1], "text": "region"}
for _name in ("add_node", "upsert_node", "add_edge"):
    DOORS[f"BatchUpdate {_name}"] = lambda call, row, name=_name: call(
        "BatchUpdate", {"operations_msgpack": _operations(row, name)}
    )
    DOORS[f"MultiGraphBatchUpdate {_name}"] = lambda call, row, name=_name: call(
        "MultiGraphBatchUpdate",
        {"batches_msgpack": msgpack.packb([["__commons__", _operations(row, name)]])},
    )
CASES = [
    pytest.param(door, row, id=f"{door}: {shape}")
    for door in DOORS
    for shape, row in (NO_ROW if "BatchUpdate" in door else NOT_A_MAP).items()
]


def _rows(call: Call) -> tuple[list[str], list[str]]:
    image = msgpack.unpackb(
        bytes(ok(call("ToMsgpack"))), raw=False, strict_map_key=False
    )
    return tuple(sorted(map(repr, image[kind])) for kind in ("nodes", "edges"))


def _refusal(answer: dict[str, Any]) -> str:
    result = answer.get("result")
    inner = result.get("errors") if isinstance(result, dict) else None
    told = f"{answer.get('error') or ''} {answer.get('error_detail') or ''}"
    return told.strip() or str(inner or "")


@pytest.mark.parametrize(("door", "row"), CASES)
def test_no_method_stores_a_row_that_is_no_property_map(
    call: Call, door: str, row: Any
) -> None:
    before = _rows(call)
    answer = DOORS[door](call, row)
    refused = _refusal(answer)
    stored = _rows(call) != before
    assert "INVALID_ARGUMENT" in refused and not stored, (answer, stored)
    assert "request encoding" not in refused, "the call itself was wrong"


@pytest.mark.parametrize("door", DOORS)
def test_the_same_call_stores_a_property_map(call: Call, door: str) -> None:
    """Each call is right but for its row, so the refusal above is one of the row."""
    before = _rows(call)
    row = {"region": "eu", "x": 1.0, "y": 1.0, "z": 1.0}
    answer = DOORS[door](call, row if "BatchUpdate" in door else msgpack.packb(row))
    assert not _refusal(answer), answer
    assert _rows(call) != before, answer
