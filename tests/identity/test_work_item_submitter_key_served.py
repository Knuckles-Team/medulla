"""No generic way to write a row plants the submitter of a WorkItem.

The engine decides by the submitter a row records who reads and cancels a WorkItem, so
only the engine writes that key (MEDULLA-IDENTITY-R763.2).
"""

from __future__ import annotations

import os
import uuid
from collections.abc import Callable, Iterator
from contextlib import suppress

import msgpack
import pytest

from medulla.client import EngineResponseError, SyncMedullaClient

from ._write_paths import (
    CREATES,
    CREATES_ONLY,
    MERGES,
    RefusedInAnswer,
    Target,
    send,
)

try:
    from conftest import TEST_TENANT, request_context
except ModuleNotFoundError:  # package-root import
    from tests.conftest import TEST_TENANT, request_context

pytestmark = pytest.mark.spec("MEDULLA-IDENTITY-R763.2")

KEY = "work_item_submitter"
#: A plain key of the same length, so an exported image stays well formed.
PLAIN_KEY = "work_item_submitxxx"
FORGED = {"principal": "principal:somebody", "tenant": TEST_TENANT}


@pytest.fixture(scope="module")
def client() -> Iterator[SyncMedullaClient]:
    """A caller with every scope, so the row rule alone stands before the key."""
    graph = f"medulla-submitter-{uuid.uuid4().hex}"
    system = SyncMedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        graph_name=graph,
        verified_context=request_context(),
    )
    system.tenants.create(graph, graph_type="Global")
    try:
        yield system
    finally:
        system.tenants.delete(graph)
        system.close()


def _graph(client: SyncMedullaClient) -> str:
    return client._client._graph_name


def _name() -> str:
    return f"item:{uuid.uuid4().hex}"


def _holds_the_key(client: SyncMedullaClient) -> bool:
    return KEY.encode() in bytes(send(client, "ToMsgpack", {}))


@pytest.mark.parametrize("write", sorted(CREATES | CREATES_ONLY | MERGES))
def test_no_way_to_create_a_row_plants_the_key(
    client: SyncMedullaClient, write: str
) -> None:
    run = (CREATES | CREATES_ONLY | MERGES)[write]
    target = Target(_graph(client), _name(), "forged", "WorkItem", KEY)
    with suppress(EngineResponseError, RefusedInAnswer):
        run(client, target)
    assert not _holds_the_key(client)


def _pack(value: object) -> bytes:
    return msgpack.packb(value)


#: Changes that name the key on a stored row.
SETS: dict[str, Callable[[SyncMedullaClient, str], object]] = {
    "node-cas": lambda c, n: c.nodes.compare_and_set(n, {}, {KEY: FORGED}),
    "batch-upsert": lambda c, n: send(
        c,
        "BatchUpdate",
        {
            "operations_msgpack": _pack(
                [{"op": "upsert_node", "id": n, "properties": {KEY: FORGED}}]
            )
        },
    ),
    "cypher-set": lambda c, n: c.query.cypher_write(
        f"MATCH (n:Note {{key: '{n}'}}) SET n.{KEY} = 'forged'"
    ),
    "cypher-set-map": lambda c, n: c.query.cypher_write(
        f"MATCH (n:Note {{key: '{n}'}}) SET n += {{{KEY}: 'forged'}}"
    ),
    "graphql-update": lambda c, n: c.query.graphql(
        f'mutation {{ updateNode(id: "{n}", props: {{{KEY}: "forged"}}) {{ id }} }}'
    ),
    "sql-update": lambda c, n: c.query.sql(
        f"UPDATE nodes SET {KEY} = 'forged' WHERE id = '{n}'"
    ),
}


@pytest.mark.parametrize("write", sorted(SETS))
def test_no_change_of_a_row_plants_the_key(
    client: SyncMedullaClient, write: str
) -> None:
    node = _name()
    client.nodes.add(node, {"type": "Note", "node_type": "Note", "key": node})
    before = client.nodes.properties(node)
    with pytest.raises(EngineResponseError):
        SETS[write](client, node)
    assert client.nodes.properties(node) == before
    assert not _holds_the_key(client)


def test_no_import_of_a_graph_plants_the_key(client: SyncMedullaClient) -> None:
    client.nodes.add(_name(), {"type": "Note", PLAIN_KEY: "forged"})
    image = bytes(send(client, "ToMsgpack", {}))
    assert PLAIN_KEY.encode() in image
    forged = image.replace(PLAIN_KEY.encode(), KEY.encode())
    with pytest.raises(EngineResponseError):
        send(client, "FromMsgpack", {"msgpack": forged})
    assert not _holds_the_key(client)


def test_no_branch_and_no_merge_plants_the_key(client: SyncMedullaClient) -> None:
    scope = {"tenant": TEST_TENANT, "graph": _graph(client)}
    stem = uuid.uuid4().hex[:8]
    source, target = f"feature/source-{stem}", f"feature/target-{stem}"
    for name in (source, target):
        send(client, "CreateBranch", {**scope, "name": name})
    with suppress(EngineResponseError):
        send(
            client,
            "BranchWrite",
            {
                **scope,
                "branch": source,
                "mutation": {
                    "method": "AddNode",
                    "params": {
                        "node_id": _name(),
                        "properties_msgpack": _pack(
                            {"type": "WorkItem", "node_type": "WorkItem", KEY: FORGED}
                        ),
                    },
                },
            },
        )
    with suppress(EngineResponseError):
        send(client, "BranchMerge", {**scope, "source": source, "target": target})
    assert not _holds_the_key(client)
