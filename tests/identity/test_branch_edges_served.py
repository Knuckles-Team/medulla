"""MEDULLA-BRANCH-MERGE-R012: a merge keeps the edges that ``main`` changed.

The branch keeps what ``main`` held between two nodes when it first wrote there.
Each case is a pair of nodes of its own. One branch writes them all, ``main``
changes some afterwards, the engine is started again, and the branch is merged.
"""

from __future__ import annotations

import asyncio
import time
import uuid
from collections.abc import Awaitable, Callable

import msgpack
import pytest
from conftest import TEST_TENANT, find_server_binary, request_context

from medulla.client import MedullaClient

from .test_typed_metadata_served import SECRET, Engine, engine

pytestmark = [
    pytest.mark.no_engine,
    pytest.mark.skipif(find_server_binary() is None, reason="medulla-server not built"),
]


BRANCH = "feature/edges"


class Graph:
    """``main`` and one branch of it, as one connection sees them."""

    def __init__(self, client: MedullaClient, name: str) -> None:
        self.client, self.name, self.source = client, name, BRANCH

    async def main(self, method: str, **params):
        return await self.client._send(method, params, graph=self.name)

    async def add(self, case: str, relation: str, value: int) -> None:
        await self.main("AddEdge", **_edge(case, relation, value))

    async def remove(self, case: str) -> None:
        ends = {"source_id": f"{case}:a", "target_id": f"{case}:b"}
        await self.main("RemoveEdge", **ends, relationship=None)

    async def held(self, source: str, target: str) -> list[tuple[str, int]]:
        ends = {"source_id": source, "target_id": target}
        images = await self.main("GetEdgeProperties", **ends) or []
        edges = [
            edge if isinstance(edge, dict) else msgpack.unpackb(edge) for edge in images
        ]
        assert all("tx_from" in edge for edge in edges), edges
        return sorted((edge["relationship"], edge["value"]) for edge in edges)

    async def cut(self, name: str = BRANCH) -> None:
        await self.client._send(
            "CreateBranch", {"tenant": TEST_TENANT, "graph": self.name, "name": name}
        )

    async def branch(self, method: str, **params) -> None:
        write = {
            "tenant": TEST_TENANT,
            "graph": self.name,
            "branch": self.source,
            "mutation": {"method": method, "params": params},
        }
        await self.client._send("BranchWrite", write, idempotency_key=uuid.uuid4().hex)

    async def branch_edge(self, case: str, relation: str, value: int) -> None:
        for end in "ab":
            node = {"node_id": f"{case}:{end}", "properties_msgpack": b"\x80"}
            await self.branch("CreateNodeIfAbsent", **node)
        await self.branch("AddEdge", **_edge(case, relation, value))

    async def merge(self) -> dict:
        return await self.client._send(
            "BranchMerge",
            {
                "tenant": TEST_TENANT,
                "graph": self.name,
                "source": self.source,
                "target": "main",
            },
        )


def _edge(case: str, relation: str, value: int) -> dict:
    image = {"relationship": relation, "value": value}
    return {
        "source_id": f"{case}:a",
        "target_id": f"{case}:b",
        "properties_msgpack": msgpack.packb(image),
    }


def _run(served: Engine, steps: Callable[[Graph], Awaitable[None]]) -> None:
    async def connected() -> None:
        client = await MedullaClient.connect(
            socket_path=served.socket_path,
            auth_secret=SECRET,
            verified_context=request_context(),
            timeout=30,
        )
        try:
            await steps(Graph(client, "branch-edges"))
        finally:
            await client.close()

    asyncio.run(connected())


def _named(receipt: dict) -> list[str]:
    return sorted(record["entity"] for record in receipt["conflicts"])


# What `main` holds after the merge.
PAIRS = {
    "new": [("likes", 5)],
    "alone": [("knows", 5)],
    "beside": [("knows", 1), ("likes", 5)],
    "twice": [("knows", 1), ("likes", 5), ("trusts", 6)],
    "same": [("knows", 5)],
    "back": [("likes", 5)],
    "added": [("trusts", 9)],
    "changed": [("knows", 9)],
    "closed": [("knows", 1)],
    "removed": [],
    "late": [("trusts", 9)],
}
AT_THE_CUT = ("alone", "beside", "twice", "same", "changed", "closed", "removed")
CONFLICTS = ("added", "changed", "closed", "removed", "late")


@pytest.mark.spec("MEDULLA-BRANCH-MERGE-R012")
def test_a_merge_keeps_every_edge_that_main_changed():
    async def written(graph: Graph) -> None:
        await graph.client.tenants.create(graph.name, "Global")
        for case in (*PAIRS, "gone", "kept"):
            for end in "ab":
                node = {"node_id": f"{case}:{end}", "properties_msgpack": b"\x80"}
                await graph.main("AddNode", **node)
        for case in (*AT_THE_CUT, "gone", "kept"):
            await graph.add(case, "knows", 1)
        await graph.cut()
        await graph.add("late", "trusts", 9)
        for case in ("alone", "same", "changed", "closed", "removed"):
            await graph.branch_edge(case, "knows", 5)
        for case in ("new", "beside", "twice", "back", "added", "late"):
            await graph.branch_edge(case, "likes", 5)
        await graph.branch_edge("twice", "trusts", 6)
        for case in ("gone", "kept"):
            await graph.branch("RemoveNode", node_id=f"{case}:a")

        await graph.remove("same")
        await graph.add("same", "knows", 5)
        await graph.add("back", "trusts", 9)
        await graph.remove("back")
        await graph.add("added", "trusts", 9)
        await graph.remove("changed")
        await graph.add("changed", "knows", 9)
        now = int(time.time() * 1000)
        closed = await graph.main(
            "InvalidateEdge",
            source_id="closed:a",
            target_id="closed:b",
            relationship="knows",
            invalid_at=now,
            tx_now=now,
        )
        assert closed == 1
        await graph.remove("removed")
        await graph.main(
            "AddEdge",
            source_id="new:b",
            target_id="kept:a",
            properties_msgpack=msgpack.packb({"relationship": "needs", "value": 7}),
        )

    async def merged(graph: Graph) -> None:
        receipt = await graph.merge()
        named = _named(receipt)
        for case, edges in PAIRS.items():
            assert await graph.held(f"{case}:a", f"{case}:b") == edges, (case, named)
            told = [name for name in named if f"{case}:a,{case}:b" in name]
            assert len(told) == (case in CONFLICTS), (case, named)
        assert receipt["outcome"] == "conflict"
        # A node that got an edge on `main` stays, and is named; another one goes.
        assert [name for name in named if name.startswith("node(")] == [
            f"node({TEST_TENANT},,kept:a)"
        ]
        assert await graph.held("new:b", "kept:a") == [("needs", 7)]
        assert await graph.held("kept:a", "kept:b") == [("knows", 1)]
        assert not await graph.main("HasNode", node_id="gone:a")

    with engine() as served:
        _run(served, written)
        served.restart()
        _run(served, merged)


@pytest.mark.spec("MEDULLA-BRANCH-MERGE-R012")
def test_a_branch_that_landed_goes_on_from_there():
    async def steps(graph: Graph) -> None:
        await graph.client.tenants.create(graph.name, "Global")
        for end in "ab":
            node = {"node_id": f"x:{end}", "properties_msgpack": b"\x80"}
            await graph.main("AddNode", **node)
        await graph.cut()
        for value in (1, 2):
            await graph.branch_edge("x", "knows", value)
            assert _named(await graph.merge()) == []
            assert await graph.held("x:a", "x:b") == [("knows", value)]
        await graph.remove("x")
        await graph.branch_edge("x", "knows", 3)
        receipt = await graph.merge()
        assert len(_named(receipt)) == 1, receipt
        assert await graph.held("x:a", "x:b") == []

    with engine() as served:
        _run(served, steps)


@pytest.mark.spec("MEDULLA-BRANCH-MERGE-R012")
def test_a_second_branch_sees_what_the_first_one_landed():
    async def steps(graph: Graph) -> None:
        await graph.client.tenants.create(graph.name, "Global")
        for end in "ab":
            node = {"node_id": f"x:{end}", "properties_msgpack": b"\x80"}
            await graph.main("AddNode", **node)
        for name in ("feature/first", "feature/second"):
            await graph.cut(name)
        graph.source = "feature/first"
        await graph.branch_edge("x", "knows", 1)
        assert _named(await graph.merge()) == []
        graph.source = "feature/second"
        await graph.branch_edge("x", "knows", 2)
        receipt = await graph.merge()
        assert len(_named(receipt)) == 1, receipt
        assert await graph.held("x:a", "x:b") == [("knows", 1)]

    with engine() as served:
        _run(served, steps)


@pytest.mark.spec("MEDULLA-BRANCH-MERGE-R012")
def test_a_branch_from_before_a_restart_does_not_write_over_a_changed_node():
    def row(value: int) -> bytes:
        return msgpack.packb({"type": "Part", "value": value})

    async def cut(graph: Graph) -> None:
        await graph.client.tenants.create(graph.name, "Global")
        for node in ("early", "late", "still"):
            await graph.main("AddNode", node_id=node, properties_msgpack=row(1))
        await graph.cut()
        await graph.branch("AddNode", node_id="early", properties_msgpack=row(2))
        await graph.branch("AddNode", node_id="still", properties_msgpack=row(2))
        for node in ("early", "late"):
            await graph.main("AddNode", node_id=node, properties_msgpack=row(9))

    async def merged(graph: Graph) -> None:
        # The first write at this node comes after the restart.
        await graph.branch("AddNode", node_id="late", properties_msgpack=row(2))
        await graph.branch("AddNode", node_id="new", properties_msgpack=row(2))
        named = _named(await graph.merge())
        assert [name.rsplit(",", 1)[1] for name in named] == ["early)", "late)"], named
        for node, value in (("early", 9), ("late", 9), ("still", 2), ("new", 2)):
            held = await graph.main("GetNodeProperties", node_id=node)
            if isinstance(held, bytes):
                held = msgpack.unpackb(held)
            assert held["value"] == value, (node, held)

    with engine() as served:
        _run(served, cut)
        served.restart()
        _run(served, merged)
