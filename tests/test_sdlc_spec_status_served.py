"""MEDULLA-SDLC-R005.3 and R005.4: the served ``SpecStatus`` read.

L4: every call goes through the running engine. Each test seeds the requirement rows,
changeset nodes and test bindings of one repository with a batch, then reads the status.
"""

from __future__ import annotations

import asyncio
import hashlib
import os
import uuid

import msgpack
import pytest
from conftest import TEST_TENANT, register_commons_agents, request_context

from medulla.client import MedullaClient
from medulla.generated.index_repository import IndexRepositoryScope


def _body(payload):
    if isinstance(payload, (bytes, bytearray)):
        return msgpack.unpackb(payload, raw=False)
    return payload


def _node(node_id: str, node_type: str, **props: str) -> dict:
    return {
        "op": "upsert_node",
        "id": node_id,
        "properties": {"type": node_type, **props},
    }


def _edge(source: str, relationship: str, target: str) -> dict:
    return {
        "op": "upsert_edge",
        "source": source,
        "target": target,
        "properties": {"relationship": relationship},
    }


def _seed() -> list[dict]:
    return [
        _node(
            "requirement:demo:DEMO-A-R001",
            "Requirement",
            repo="demo",
            rowId="DEMO-A-R001",
        ),
        _node(
            "requirement:demo:DEMO-A-R002",
            "Requirement",
            repo="demo",
            rowId="DEMO-A-R002",
        ),
        _node(
            "changeset:demo:c1",
            "Changeset",
            repo="demo",
            changeset_id="c1",
            created_at="1",
        ),
        _node(
            "changeset:demo:c2",
            "Changeset",
            repo="demo",
            changeset_id="c2",
            created_at="2",
        ),
        _edge("changeset:demo:c1", "citesRequirement", "requirement:demo:DEMO-A-R001"),
        _edge("changeset:demo:c2", "citesRequirement", "requirement:demo:DEMO-A-R002"),
        _node(
            "testfile:demo:tests/test_a.py",
            "TestFile",
            repo="demo",
            path="tests/test_a.py",
        ),
        _edge(
            "requirement:demo:DEMO-A-R001", "boundTest", "testfile:demo:tests/test_a.py"
        ),
    ]


async def _with_graph(seed: list[dict], body):
    graph = f"sdlc-status-{uuid.uuid4().hex[:8]}"
    client = await MedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        verified_context=request_context(),
        timeout=30,
    )
    try:
        await client.tenants.create(graph, "Global")
        await client._send(
            "BatchUpdate",
            {"operations_msgpack": msgpack.packb(seed, use_bin_type=True)},
            graph,
        )
        try:
            return await body(client, graph)
        finally:
            await client.tenants.delete(graph)
    finally:
        await client.close()


# spec: MEDULLA-SDLC-R005.3
@pytest.mark.spec("MEDULLA-SDLC-R005.3")
def test_served_status_reads_graph():
    async def body(client, graph):
        return _body(await client.spec_status("demo", "c2", graph))

    answer = asyncio.run(_with_graph(_seed(), body))
    states = {row["id"]: row["state"] for row in answer["rows"]}
    assert states == {"DEMO-A-R001": "VERIFIED", "DEMO-A-R002": "LANDED"}
    first = next(row for row in answer["rows"] if row["id"] == "DEMO-A-R001")
    assert first["landed_by"] == ["c1"] and first["verified_by"] == ["tests/test_a.py"]


# spec: MEDULLA-SDLC-R005.3
@pytest.mark.spec("MEDULLA-SDLC-R005.3")
def test_status_at_an_earlier_rev_and_spec_filter():
    async def body(client, graph):
        early = _body(await client.spec_status("demo", "c1", graph, "DEMO-A"))
        none = _body(await client.spec_status("demo", "c1", graph, "NOPE"))
        return early, none

    early, none = asyncio.run(_with_graph(_seed(), body))
    states = {row["id"]: row["state"] for row in early["rows"]}
    assert states["DEMO-A-R002"] == "SPECIFIED"
    assert none["rows"] == []


# spec: MEDULLA-SDLC-R005.4
@pytest.mark.spec("MEDULLA-SDLC-R005.4")
def test_status_refusals():
    async def body(client, graph):
        with pytest.raises(Exception, match="SPEC_STATUS_REV_UNKNOWN"):
            await client.spec_status("demo", "nope", graph)
        with pytest.raises(Exception, match="SPEC_TREE_ABSENT"):
            await client.spec_status("elsewhere", "c1", graph)

    asyncio.run(_with_graph(_seed(), body))
    # A graph that holds no spec tree is absent too.
    asyncio.run(_with_graph([], _absent))


async def _absent(client, graph):
    with pytest.raises(Exception, match="SPEC_TREE_ABSENT"):
        await client.spec_status("demo", "c1", graph)


# spec: MEDULLA-SDLC-R005.5
@pytest.mark.spec("MEDULLA-SDLC-R005.5")
def test_matches_shared_generator():
    """Each row equals the shared status generator on the same revision: LANDED when a
    changeset cites it, VERIFIED when it is also bound to a test, and a landed row names
    its changeset ids in ``landed_by``."""

    def expected(cited_by, bound_tests):
        if not cited_by:
            return "SPECIFIED"
        return "VERIFIED" if bound_tests else "LANDED"

    async def body(client, graph):
        return _body(await client.spec_status("demo", "c2", graph))

    answer = asyncio.run(_with_graph(_seed(), body))
    cited = {"DEMO-A-R001": ["c1"], "DEMO-A-R002": ["c2"]}
    bound = {"DEMO-A-R001": ["tests/test_a.py"], "DEMO-A-R002": []}
    for row in answer["rows"]:
        assert row["state"] == expected(cited[row["id"]], bound[row["id"]])
        assert row["landed_by"] == cited[row["id"]]
        assert row["verified_by"] == bound[row["id"]]


ROWS = 2_000
LANDED_ROWS = 1_000
VERIFIED_ROWS = 500
MODE = 0o100644
SPEC_PATH = "specs/demo/requirements.md"
TEST_PATH = "tests/test_journey.py"


def _row_ids(rows: int = ROWS) -> list[str]:
    return [f"DEMO-J-R{n:04d}" for n in range(1, rows + 1)]


def _journey_files(
    rows: int = ROWS, bound: int = VERIFIED_ROWS
) -> list[tuple[str, bytes]]:
    """A generated tree: ``rows`` rows, and a test file binding the first ``bound``."""
    ids = _row_ids(rows)
    table = "".join(
        f"| `{row}` | **Row.** Caller chain: `serve` -> `src/demo.py:1`. | "
        f"Test: `tests/test_journey.py::test_row` (L3). |\n"
        for row in ids
    )
    spec = (
        "# Requirements\n\n| ID | Requirement | Acceptance |\n|----|----|----|\n"
        + table
    )
    tests = "".join(f"# spec: {row}\n" for row in ids[:bound])
    return [(SPEC_PATH, spec.encode()), (TEST_PATH, tests.encode())]


async def _land_journey_tree(
    client, graph: str, files, person: str, landed_rows: int = LANDED_ROWS
) -> str:
    """Land the tree and one changeset that cites the first 1,000 rows through
    ``SubmitChangeset``, then ingest the same tree through ``IndexRepository``.
    Returns the id of the changeset.

    A person lands the tree: a spec edit by the loop (a service or agent principal)
    must deliver an approved proposal (MEDULLA-SDLC-R017.4), and this journey is
    about the status of what a person landed."""
    lander = await MedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        verified_context=request_context(agent_id=person, principal=person),
        timeout=120,
    )
    await client._send(
        "SetPathGrant",
        {
            "request": {
                "repo": graph,
                "principal": person,
                "prefix": "",
                "read": True,
                "write": True,
            }
        },
    )
    cited = ", ".join(_row_ids(landed_rows)[:landed_rows])
    paths = []
    for path, data in files:
        digest = await lander.blob.store(data)
        paths.append(
            {
                "path": path,
                "op": "add",
                "blob": {"digest": digest, "size": len(data)},
                "mode": MODE,
                "renamed_from": None,
            }
        )
    # The changeset chain is the branch commit chain (MEDULLA-BRANCH-MERGE-
    # R002); the trunk ``main`` is not a branch row and refuses writes.
    branch = f"feature/sdlc-status-{uuid.uuid4().hex[:8]}"
    try:
        await lander._send(
            "CreateBranch",
            {"tenant": TEST_TENANT, "graph": graph, "name": branch},
        )
        receipt = await lander._send(
            "SubmitChangeset",
            {
                "request": {
                    "repo": graph,
                    "branch": branch,
                    "base_head": None,
                    "message": f"feat: the journey rows\n\nSpec: {cited}",
                    "paths": paths,
                    "trailers": None,
                    "run_trace_id": None,
                }
            },
            idempotency_key=f"{graph}-journey",
        )
        # The rows count when they are on the default branch (MEDULLA-SDLC-R015.4).
        landed = await lander._send(
            "BranchMerge",
            {
                "tenant": TEST_TENANT,
                "graph": graph,
                "source": branch,
                "target": "main",
            },
        )
        assert landed["outcome"] == "fast_forward"
    finally:
        await lander.close()
    scope = IndexRepositoryScope.model_validate(
        {
            "repository_id": graph,
            "commits": [],
            "refs": [
                {
                    "ref_name": "refs/heads/main",
                    "revision_id": "e" * 40,
                    "status": "live",
                }
            ],
            "file_versions": [
                {
                    "ref_name": "refs/heads/main",
                    "path": path,
                    "blob_digest": "sha256:" + hashlib.sha256(data).hexdigest(),
                }
                for path, data in files
            ],
        }
    )
    await client.graph.index_repository(files, scope=scope, graph=graph)
    return receipt["changeset"]["id"]


async def _journey(
    body, rows: int = ROWS, landed: int = LANDED_ROWS, bound: int = VERIFIED_ROWS
):
    graph = f"sdlc-status-{uuid.uuid4().hex[:8]}"
    client = await MedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        verified_context=request_context(),
        timeout=120,
    )
    # The person is registered before the graph exists, so no graph-creation write
    # races the policy save.
    person = f"person-{uuid.uuid4().hex[:8]}"
    register_commons_agents(person, graph=graph)
    try:
        await client.tenants.create(graph, "Global")
        try:
            changeset = await _land_journey_tree(
                client, graph, _journey_files(rows, bound), person, landed
            )
            return await body(client, graph, changeset)
        finally:
            await client.tenants.delete(graph)
    finally:
        await client.close()


# spec: MEDULLA-SDLC-R005.6
@pytest.mark.spec("MEDULLA-SDLC-R005.6")
def test_status_journey_over_2000_rows():
    async def body(client, graph, changeset):
        return _body(await client.spec_status(graph, changeset, graph))

    answer = asyncio.run(_journey(body))
    rows = {row["id"]: row for row in answer["rows"]}
    assert len(rows) == ROWS
    for n, row_id in enumerate(_row_ids(), start=1):
        row = rows[row_id]
        if n <= VERIFIED_ROWS:
            assert row["state"] == "VERIFIED"
            assert len(row["landed_by"]) == 1
            assert row["verified_by"] == [TEST_PATH]
        elif n <= LANDED_ROWS:
            assert row["state"] == "LANDED" and row["verified_by"] == []
        else:
            assert row["state"] == "SPECIFIED" and row["landed_by"] == []


# spec: MEDULLA-SDLC-R005.3
@pytest.mark.spec("MEDULLA-SDLC-R005.3")
def test_landed_row_with_a_passing_bound_test_answers_verified():
    """The journey's served route over four rows: R1 is landed and bound to a test
    file (VERIFIED), R2 is landed with no bound test (LANDED), R3 and R4 are cited by
    no changeset (SPECIFIED). The stored ``rowStatus`` of R1 and the served answer
    agree: the lifecycle accept of the index must not replace the ``boundTest`` edge
    the index wrote between the row and its test file."""

    async def body(client, graph, changeset):
        return _body(await client.spec_status(graph, changeset, graph))

    # 4 rows, the first 2 landed, the first 1 bound to a test.
    answer = asyncio.run(_journey(body, rows=4, landed=2, bound=1))
    rows = {row["id"]: row for row in answer["rows"]}
    assert {row_id: row["state"] for row_id, row in rows.items()} == {
        "DEMO-J-R0001": "VERIFIED",
        "DEMO-J-R0002": "LANDED",
        "DEMO-J-R0003": "SPECIFIED",
        "DEMO-J-R0004": "SPECIFIED",
    }
    assert rows["DEMO-J-R0001"]["verified_by"] == [TEST_PATH]
    assert rows["DEMO-J-R0002"]["verified_by"] == []
