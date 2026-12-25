"""MEDULLA-DURABLE-KERNEL-R068.7 served proof.

Every writer creates its graphs and writes to them while the others do the same. Each
kind of write must commit every time, and the store must hold exactly what was answered
as committed.
"""

from __future__ import annotations

import contextlib
import os
import uuid
from collections.abc import Callable
from concurrent.futures import ThreadPoolExecutor

import msgpack
import pytest
from conftest import request_context

from medulla.client import EngineResponseError, SyncMedullaClient

from ._write_paths import envelope

WRITERS, GRAPHS, WRITES = 6, 4, 8
PROPERTIES = msgpack.packb({"type": "Doc"})


def _client(graph: str | None = None) -> SyncMedullaClient:
    named = {"graph_name": graph} if graph else {}
    return SyncMedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        verified_context=request_context(),
        **named,
    )


def _update(client: SyncMedullaClient, graph: str, node: str) -> None:
    triple = f"<http://ex/{node}> <http://ex/p> <http://ex/o>"
    client.apply_mutation("sparql_http_update_v1", f"INSERT DATA {{ {triple} }}")


def _operation(node: str) -> dict:
    return {"op": "add_node", "id": f"http://ex/{node}", "properties": {"type": "Doc"}}


def _batch(client: SyncMedullaClient, graph: str, node: str) -> None:
    client.lifecycle.batch_update([_operation(node)])


def _many_graphs(client: SyncMedullaClient, graph: str, node: str) -> None:
    answer = client.lifecycle.multi_graph_batch_update({graph: [_operation(node)]})
    assert not answer["errors"], answer["errors"]


def _envelope(client: SyncMedullaClient, graph: str, node: str) -> None:
    operation = {"node_id": f"http://ex/{node}", "properties_msgpack": PROPERTIES}
    client.changes.apply(envelope(graph, ("AddNode", operation)))


def _transaction(client: SyncMedullaClient, graph: str, node: str) -> None:
    transaction = client.txn.begin(graph=graph)
    client.txn.add_node(transaction, f"http://ex/{node}", {"type": "Doc"}, graph=graph)
    client.txn.commit(transaction)


def _writer(write: Callable) -> tuple[dict[str, set[str]], list[str]]:
    committed: dict[str, set[str]] = {}
    refused = []
    with contextlib.closing(_client()) as creator:
        for _ in range(GRAPHS):
            graph = f"beside-{uuid.uuid4().hex[:10]}"
            creator.tenants.create(graph)
            committed[graph] = set()
            with contextlib.closing(_client(graph)) as client:
                for number in range(WRITES):
                    try:
                        write(client, graph, f"n{number}")
                        committed[graph].add(f"http://ex/n{number}")
                    except (EngineResponseError, AssertionError) as error:
                        refused.append(str(error))
    return committed, refused


@pytest.mark.spec("MEDULLA-DURABLE-KERNEL-R068.7")
@pytest.mark.parametrize(
    "write", [_update, _batch, _many_graphs, _envelope, _transaction]
)
def test_writers_on_different_graphs_do_not_refuse_each_other(write: Callable) -> None:
    with ThreadPoolExecutor(WRITERS) as pool:
        answers = list(pool.map(lambda _: _writer(write), range(WRITERS)))
    refused = [text for _, texts in answers for text in texts]
    print(write.__name__, "refused", len(refused), "of", WRITERS * GRAPHS * WRITES)
    for committed, _ in answers:
        for graph, nodes in committed.items():
            with contextlib.closing(_client(graph)) as client:
                stored = {node.strip("<>") for node, _ in client.nodes.list()}
            assert {node for node in stored if "/n" in node} == nodes, graph
    assert refused == []
