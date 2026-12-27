"""MEDULLA-UNIFIED-DATA-PLANE-R798.2: a store refuses what it could not open again.

One engine without a data key. Each way of writing a node or an edge sends a payload
that only looks sealed, to a graph of its own, as an ordinary agent. After a restart
every one of these graphs is still read.
"""

from __future__ import annotations

import asyncio
import hashlib
import time
import uuid
from collections.abc import Awaitable, Callable
from typing import Any

import msgpack
import pytest
from _harness_envelope import governed_fields, op
from conftest import (
    TEST_AGENT_ID,
    TEST_SIGNER_KEY,
    bootstrap_context,
    register_commons_agents,
    request_context,
    spawn_one_engine,
)

from medulla.client import EngineResponseError, MedullaClient, SyncMedullaClient
from medulla.generated import coordination, graph, storage, transactions

SECRET = "test-medulla-secret"  # sanitizer:ignore synthetic
SEALED_LOOKING = b"\xe6" + b"\x01" * 40
SCOPES = ["graph:read", "graph:write", "kg:read", "kg:write", "txn:control"]

Write = Callable[[MedullaClient, str], Awaitable[Any]]


def _second(name: str) -> str:
    """The second graph of a transaction over `name`."""
    return f"{name}-second"


def _node() -> dict[str, Any]:
    return {"node_id": "new", "properties_msgpack": SEALED_LOOKING}


def _edge() -> dict[str, Any]:
    return {
        "source_id": "a",
        "target_id": "b",
        "properties_msgpack": SEALED_LOOKING,
    }


async def _add_node(client: MedullaClient, name: str) -> None:
    await graph.send_add_node(client, _node(), name, idempotency_key="w")


async def _create_node(client: MedullaClient, name: str) -> None:
    await graph.send_create_node_if_absent(client, _node(), name, idempotency_key="w")


async def _add_edge(client: MedullaClient, name: str) -> None:
    await graph.send_add_edge(client, _edge(), name, idempotency_key="w")


async def _batch(client: MedullaClient, name: str) -> None:
    await coordination.send_batch(
        client,
        {"operations": [{"op": "CreateNodeIfAbsent", **_node()}]},
        name,
        idempotency_key="w",
    )


async def _bulk(client: MedullaClient, name: str, operation: dict[str, Any]) -> None:
    packed = msgpack.packb([{**operation, "properties": SEALED_LOOKING}])
    await transactions.send_batch_update(
        client, {"operations_msgpack": packed}, name, idempotency_key="w"
    )


async def _bulk_node(client: MedullaClient, name: str) -> None:
    await _bulk(client, name, {"op": "add_node", "id": "new"})


async def _bulk_edge(client: MedullaClient, name: str) -> None:
    await _bulk(client, name, {"op": "add_edge", "source": "a", "target": "b"})


async def _transaction(
    client: MedullaClient, name: str, send: Any, row: dict[str, Any]
) -> None:
    txn = await client.txn.begin(graph=name)
    await send(client, {"txn_id": txn, "graph": None, **row}, name)
    await client.txn.commit(txn, idempotency_key="w")


async def _transaction_node(client: MedullaClient, name: str) -> None:
    await _transaction(client, name, transactions.send_txn_add_node, _node())


async def _transaction_edge(client: MedullaClient, name: str) -> None:
    await _transaction(client, name, transactions.send_txn_add_edge, _edge())


async def _transaction_second_graph(client: MedullaClient, name: str) -> None:
    """A good row in the first graph, the refused one in the second."""
    txn = await client.txn.begin(graph=name)
    good = {"node_id": "good", "properties_msgpack": msgpack.packb({"v": 1})}
    for graph_name, row in ((name, good), (_second(name), _node())):
        await transactions.send_txn_add_node(
            client, {"txn_id": txn, "graph": graph_name, **row}, name
        )
    await client.txn.commit(txn, idempotency_key="w")


async def _envelope(
    client: MedullaClient, name: str, method: str, row: dict[str, Any]
) -> None:
    await client.changes.apply(
        {
            "schema_version": 1,
            "envelope_id": "envelope:w",
            "mutation": {
                "batch_id": "batch:w",
                "graph": name,
                "idempotency_key": "w",
                "operations": [op(0, method, row)],
                "outbox": [],
            },
            "content_version": {
                "object_id": "new",
                "digest_algorithm": "sha256",
                "digest": hashlib.sha256(SEALED_LOOKING).hexdigest(),
                "source_version": {"kind": "sequence", "value": 1},
            },
            **governed_fields("new"),
        }
    )


async def _envelope_node(client: MedullaClient, name: str) -> None:
    await _envelope(client, name, "AddNode", _node())


async def _envelope_edge(client: MedullaClient, name: str) -> None:
    await _envelope(client, name, "AddEdge", _edge())


async def _image(client: MedullaClient, name: str, member: str) -> bytes:
    """The graph's own image with one more member whose payload looks sealed."""
    stored = (await storage.send_to_msgpack(client, {}, name)).payload
    image = msgpack.unpackb(bytes(stored), raw=False)
    ends = ["new"] if member == "nodes" else ["a", "b"]
    image[member].append([*ends, list(SEALED_LOOKING)])
    return msgpack.packb(image)


async def _reconcile(client: MedullaClient, name: str, member: str) -> None:
    image = await _image(client, name, member)
    await graph.send_reconcile(
        client, {"graph_name": name, "msgpack": image}, name, idempotency_key="w"
    )


async def _reconcile_node(client: MedullaClient, name: str) -> None:
    await _reconcile(client, name, "nodes")


async def _reconcile_edge(client: MedullaClient, name: str) -> None:
    await _reconcile(client, name, "edges")


async def _import(client: MedullaClient, name: str, member: str) -> None:
    image = await _image(client, name, member)
    await storage.send_from_msgpack(
        client, {"msgpack": image}, name, idempotency_key="w"
    )


async def _import_node(client: MedullaClient, name: str) -> None:
    await _import(client, name, "nodes")


async def _import_edge(client: MedullaClient, name: str) -> None:
    await _import(client, name, "edges")


TWO_GRAPHS = "transaction-second-graph"
WAYS: dict[str, Write] = {
    "add-node": _add_node,
    "create-node": _create_node,
    "add-edge": _add_edge,
    "batch": _batch,
    "bulk-node": _bulk_node,
    "bulk-edge": _bulk_edge,
    "transaction-node": _transaction_node,
    "transaction-edge": _transaction_edge,
    TWO_GRAPHS: _transaction_second_graph,
    "envelope-node": _envelope_node,
    "envelope-edge": _envelope_edge,
    "reconcile-node": _reconcile_node,
    "reconcile-edge": _reconcile_edge,
    "import-node": _import_node,
    "import-edge": _import_edge,
}


def _client(socket: str, name: str, context: dict[str, object]) -> SyncMedullaClient:
    return SyncMedullaClient.connect(
        socket_path=socket,
        auth_secret=SECRET,
        graph_name=name,
        verified_context=context,
    )


async def _answer(socket: str, name: str, way: str) -> str:
    """The refusal the ordinary agent of `way` gets, or `accepted`."""
    scopes = [*SCOPES, "graph:admin"] if way.startswith("import") else SCOPES
    client = await MedullaClient.connect(
        socket_path=socket,
        auth_secret=SECRET,
        graph_name=name,
        verified_context=request_context(agent_id=f"agent:{way}", scopes=scopes),
    )
    try:
        await WAYS[way](client, name)
    except EngineResponseError as refused:
        return str(refused)
    finally:
        await client.close()
    return "accepted"


def _names_after_load(socket: str, name: str) -> list[str]:
    """The node ids of a graph, read again while the graph is still loading."""
    deadline = time.monotonic() + 15
    with _client(socket, name, request_context()) as client:
        while True:
            try:
                return sorted(node for node, _ in client.nodes.list())
            except EngineResponseError as refused:
                if time.monotonic() > deadline:
                    return [f"unreadable: {refused}"]
                time.sleep(0.2)


def _graphs_of(way: str, name: str) -> list[str]:
    return [name, _second(name)] if way == TWO_GRAPHS else [name]


def _prepare(socket: str, way: str, names: list[str]) -> None:
    """Create the graphs of `way`, with two nodes each that its agent wrote."""
    for name in names:
        with _client(socket, "__commons__", request_context()) as commons:
            commons.tenants.create(name)
        register_commons_agents(
            f"agent:{way}", socket_path=socket, auth_secret=SECRET, graph=name
        )
        agent = request_context(agent_id=f"agent:{way}", scopes=SCOPES)
        with _client(socket, name, agent) as client:
            client.nodes.add("a", {"v": 1})
            client.nodes.add("b", {"v": 1})
    if len(names) > 1:
        # A registration replaces the roles of the agent, so the last names both.
        with _client(socket, "__commons__", request_context()) as system:
            system.consensus.register_identity(
                f"agent:{way}",
                "Agent",
                [],
                [f"graph-access:{name}" for name in names],
                signer_id=TEST_AGENT_ID,
                signer_key=TEST_SIGNER_KEY,
            )


@pytest.fixture(scope="module")
def outcomes(tmp_path_factory) -> dict[str, tuple[str, list[list[str]]]]:
    """Per way: the answer to the write, and its node ids after a restart."""
    root = tmp_path_factory.mktemp("sealed-looking")
    environment = {"MEDULLA_ENCRYPTION_KEY": ""}
    graphs = {way: f"{way}-{uuid.uuid4().hex[:8]}" for way in WAYS}
    answers: dict[str, str] = {}
    with spawn_one_engine(root, environment) as engine:
        socket = engine.socket_path
        with _client(socket, "__commons__", bootstrap_context()) as first:
            first.consensus.bootstrap_system_identity(
                agent_id=TEST_AGENT_ID,
                signer_id=TEST_AGENT_ID,
                signer_key=TEST_SIGNER_KEY,
            )
        for way, name in graphs.items():
            _prepare(socket, way, _graphs_of(way, name))
            answers[way] = asyncio.run(_answer(socket, name, way))
    with spawn_one_engine(root, environment) as engine:
        return {
            way: (
                answers[way],
                [
                    _names_after_load(engine.socket_path, graph_name)
                    for graph_name in _graphs_of(way, name)
                ],
            )
            for way, name in graphs.items()
        }


@pytest.mark.spec("MEDULLA-UNIFIED-DATA-PLANE-R798.2")
@pytest.mark.parametrize("way", WAYS)
def test_a_payload_that_looks_sealed_is_refused(outcomes, way: str) -> None:
    answer, names = outcomes[way]
    assert all(ids == ["a", "b"] for ids in names), (answer, names)
    assert answer != "accepted"
    if not way.startswith("bulk"):
        assert "INVALID_ARGUMENT" in answer, answer
