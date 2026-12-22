"""MEDULLA-UNIFIED-DATA-PLANE-R942 served acceptance: a source written into a query.

A foreign source written out in full (an address, a file, an operation) needs the right
to register one, ``federation:admin``. A caller without it is refused
``INLINE_SOURCE_FORBIDDEN`` on every way that takes a plan or a query text, before the
engine connects to anything: a loopback listener on an address the operator allows
counts the connections. Both callers are the same agent, so only the scopes differ.
"""

from __future__ import annotations

import json
import os
import uuid
from collections.abc import AsyncIterator, Awaitable, Callable, Iterator
from dataclasses import dataclass, field
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from threading import Thread
from typing import Any

import pytest
import pytest_asyncio
from conftest import request_context

from medulla.client import EngineResponseError, MedullaClient
from medulla.generated import cluster, query

from .conftest import INLINE_PORT

pytestmark = pytest.mark.spec("MEDULLA-UNIFIED-DATA-PLANE-R942")

BASE = f"http://127.0.0.1:{INLINE_PORT}"
CODE = "INLINE_SOURCE_FORBIDDEN"
#: What the outside server says when it fails, and the user part of an address.
PRIVATE_TEXT, USER_PART = "outside-server-text", "reader:user-part"
# Every right these ways need, and not the one that registers a source.
ORDINARY = ["kg:read", "kg:write", "txn:control", "matview:admin"]
ROWS = ["inline-1", "inline-2"]

HTTP_SOURCE: dict[str, Any] = {
    "HttpJson": {
        "url": f"{BASE}/rows",
        "json_path": "data",
        "field_map": {"id": "id"},
    }
}
SOURCES: dict[str, dict[str, Any]] = {
    "http": HTTP_SOURCE,
    "sql": {
        "Sql": {
            "dsn": f"postgres://reader@127.0.0.1:{INLINE_PORT}/db",
            "query": "SELECT id FROM t",
            "id_field": "id",
        }
    },
    "engine": {"RemoteEngine": {"endpoint": f"127.0.0.1:{INLINE_PORT}", "graph": "g"}},
    "file": {"SqliteFile": {"path": "/nonexistent/inline.db", "table": "t"}},
    "tool": {"Mcp": {"server": "some-mcp", "tool": "read", "capabilities": {}}},
}
MAPPING = """SOURCE  ext
SUBJECT http://example.org/x/{id}
COLUMN  http://example.org/n n"""
VIRTUAL = "SELECT ?n WHERE { ?s <http://example.org/n> ?n }"


@dataclass
class Listener:
    """The allowed address an inline source names, and the connections it received."""

    connections: list[tuple[str, int]] = field(default_factory=list)


@pytest.fixture
def listener() -> Iterator[Listener]:
    seen = Listener()

    class Server(ThreadingHTTPServer):
        def verify_request(self, request: Any, client_address: Any) -> bool:
            seen.connections.append(client_address)
            return True

        def handle_error(self, request: Any, client_address: Any) -> None:
            """A client that speaks another protocol is counted, not reported."""

    class Handler(BaseHTTPRequestHandler):
        def do_GET(self) -> None:
            if self.path == "/broken":
                self.send_error(500, explain=PRIVATE_TEXT)
                return
            payload = json.dumps({"data": [{"id": row} for row in ROWS]}).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(payload)))
            self.end_headers()
            self.wfile.write(payload)

        def log_message(self, *args: object) -> None:
            return

    server = Server(("127.0.0.1", INLINE_PORT), Handler)
    thread = Thread(target=server.serve_forever, daemon=True)
    thread.start()
    try:
        yield seen
    finally:
        server.shutdown()
        server.server_close()
        thread.join()


async def _connect(scopes: list[str]) -> MedullaClient:
    return await MedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        verified_context=request_context(scopes=scopes),
    )


@pytest_asyncio.fixture
async def ordinary(clean_graph: Any) -> AsyncIterator[MedullaClient]:
    client = await _connect(ORDINARY)
    try:
        yield client
    finally:
        await client.close()


@pytest_asyncio.fixture
async def administrator(clean_graph: Any) -> AsyncIterator[MedullaClient]:
    client = await _connect([*ORDINARY, "federation:admin"])
    try:
        yield client
    finally:
        await client.close()


def scan(source: dict[str, Any], *, join: bool = False) -> dict[str, Any]:
    return {"ForeignScan": {"source": source, "join": join}}


def nested(branch: list[dict[str, Any]]) -> dict[str, Any]:
    return {"FuseRrf": {"branches": [[{"Scan": {"label": "Doc"}}], branch], "k": 0.0}}


def ids(rows: list[dict[str, Any]]) -> list[str]:
    return sorted(row["id"] for row in rows)


async def _in_txn(client: MedullaClient) -> Any:
    txn = await client.txn.begin()
    try:
        return await client.txn.unified_query_plan(txn, [scan(HTTP_SOURCE)])
    finally:
        await client.txn.rollback(txn)


async def _define_view(client: MedullaClient) -> Any:
    return await cluster.send_plan_mat_view_define(
        client,
        {
            "name": f"inline_{uuid.uuid4().hex}",
            "graph": "__commons__",
            "plan": {"ops": [scan(HTTP_SOURCE)]},
        },
    )


def _stored(name: str, *, materialize: bool = False) -> dict[str, Any]:
    return {
        "name": name,
        "version": 1,
        "language": "uql",
        "text": UQL,
        "params": {},
        "materialize": materialize,
        "refresh": {"kind": "on_change"},
    }


async def _store(client: MedullaClient, *, materialize: bool = False) -> str:
    name = f"inline_{uuid.uuid4().hex}"
    stored = _stored(name, materialize=materialize)
    await query.send_stored_query_put(client, {"query": stored})
    return name


async def _call(client: MedullaClient, name: str) -> dict[str, Any]:
    request: dict[str, Any] = {"name": name, "version": None, "args": {}}
    return (await query.send_stored_query_call(client, request)).payload


UQL = f"FOREIGN HTTP '{BASE}/rows' PATH 'data' ID 'id'"
Way = Callable[[MedullaClient], Awaitable[Any]]
WAYS: dict[str, Way] = {
    "plan": lambda c: c.query.unified([scan(HTTP_SOURCE)]),
    "plan_join": lambda c: c.query.unified(
        [{"Scan": {"label": "Doc"}}, scan(HTTP_SOURCE, join=True)]
    ),
    "plan_nested": lambda c: c.query.unified([nested([nested([scan(HTTP_SOURCE)])])]),
    "analytical_job": lambda c: c.query.unified(
        [scan(HTTP_SOURCE)], latency_class="analytical"
    ),
    "uql": lambda c: c.query.uql(UQL),
    "uql_explain": lambda c: c.query.uql(f"EXPLAIN {UQL}"),
    "uql_profile": lambda c: c.query.uql(f"PROFILE {UQL}"),
    "transaction": _in_txn,
    "retrieval_round": lambda c: c.graph.retrieval_round(
        {"ops": [scan(HTTP_SOURCE)]}, corpus_revision="c1", model_revision="m1"
    ),
    "mining": lambda c: c.mining.cluster(plan=[scan(HTTP_SOURCE)]),
    "view": _define_view,
    "stored_query": _store,
    "virtual_graph": lambda c: c.rdf.sparql_virtual(
        VIRTUAL,
        MAPPING,
        [],
        external_sources=[
            {
                "name": "ext",
                "dsn": f"postgres://reader@127.0.0.1:{INLINE_PORT}/db",
                "table": "t",
            }
        ],
    ),
}


@pytest.mark.asyncio
@pytest.mark.parametrize("way", WAYS)
async def test_a_caller_without_the_right_is_refused_on_every_way(
    way: str, ordinary: MedullaClient, listener: Listener
) -> None:
    await ordinary.nodes.add("doc-1", {"type": "Doc"})
    with pytest.raises(EngineResponseError) as refused:
        await WAYS[way](ordinary)
    text = str(refused.value)
    assert CODE in text, text
    assert "ask an administrator to register the source" in text
    assert str(INLINE_PORT) not in text
    assert listener.connections == []


@pytest.mark.asyncio
@pytest.mark.parametrize("kind", SOURCES)
async def test_every_kind_of_written_source_needs_the_right(
    kind: str, ordinary: MedullaClient, listener: Listener
) -> None:
    with pytest.raises(EngineResponseError) as refused:
        await ordinary.query.unified([scan(SOURCES[kind])])
    assert CODE in str(refused.value), str(refused.value)
    assert listener.connections == []


@pytest.mark.asyncio
async def test_an_administrator_reads_a_written_source_within_the_address_rule(
    administrator: MedullaClient, listener: Listener
) -> None:
    assert ids(await administrator.query.unified([scan(HTTP_SOURCE)])) == ROWS
    assert ids((await administrator.query.uql(UQL))["rows"]) == ROWS
    assert ids(await _in_txn(administrator)) == ROWS
    assert len(listener.connections) >= 3

    # The right does not widen the addresses: this loopback port is not on the list.
    outside = {
        "HttpJson": {**HTTP_SOURCE["HttpJson"], "url": "http://127.0.0.1:1/rows"}
    }
    with pytest.raises(EngineResponseError) as refused:
        await administrator.query.unified([scan(outside)])
    assert CODE not in str(refused.value)


FAILING: dict[str, tuple[dict[str, Any], str]] = {
    "http": (
        {"HttpJson": {**HTTP_SOURCE["HttpJson"], "url": f"{BASE}/broken"}},
        "HTTP JSON source returned an error",
    ),
    "sql": (
        {
            "Sql": {
                **SOURCES["sql"]["Sql"],
                "dsn": f"postgres://{USER_PART}@127.0.0.1:{INLINE_PORT}/db",
            }
        },
        "postgres",
    ),
}


@pytest.mark.asyncio
@pytest.mark.parametrize("way", ["plan", "mining"])
@pytest.mark.parametrize("kind", FAILING)
async def test_a_source_that_fails_names_its_kind_and_nothing_of_the_server(
    kind: str, way: str, administrator: MedullaClient, listener: Listener
) -> None:
    """Mining passes on the error of its plan, so it tells no more than the plan."""
    source, names = FAILING[kind]
    plan = [scan(source)]
    with pytest.raises(EngineResponseError) as refused:
        if way == "plan":
            await administrator.query.unified(plan)
        else:
            await administrator.mining.cluster(plan=plan)
    text = str(refused.value)
    assert names in text, text
    for private in (PRIVATE_TEXT, USER_PART, "user-part", str(INLINE_PORT)):
        assert private not in text
    assert listener.connections, "the source was asked"


@pytest.mark.asyncio
async def test_a_registered_name_is_read_as_before(
    administrator: MedullaClient, ordinary: MedullaClient, listener: Listener
) -> None:
    name = f"inline-registered-{uuid.uuid4().hex[:8]}"
    await administrator.query.register_foreign_source(name, HTTP_SOURCE)
    plan = [scan({"Named": {"name": name}})]
    assert ids(await ordinary.query.unified(plan)) == ROWS
    assert ids((await ordinary.query.uql(f"FOREIGN '{name}'"))["rows"]) == ROWS
    assert listener.connections


@pytest.mark.asyncio
async def test_an_administrators_answer_is_never_served_to_another_caller(
    administrator: MedullaClient, ordinary: MedullaClient, listener: Listener
) -> None:
    # Twice, so an answer that may be kept is kept.
    for _ in range(2):
        assert ids(await administrator.query.unified([scan(HTTP_SOURCE)])) == ROWS
        assert ids((await administrator.query.uql(UQL))["rows"]) == ROWS
    before = len(listener.connections)
    for way in ("plan", "uql"):
        with pytest.raises(EngineResponseError) as refused:
            await WAYS[way](ordinary)
        assert CODE in str(refused.value), str(refused.value)
        assert not any(row in str(refused.value) for row in ROWS)
    assert len(listener.connections) == before


@pytest.mark.asyncio
@pytest.mark.parametrize("materialize", [False, True])
async def test_a_stored_query_is_checked_again_for_the_caller_of_each_run(
    materialize: bool,
    administrator: MedullaClient,
    ordinary: MedullaClient,
    listener: Listener,
) -> None:
    """The author is the same agent as the later caller, who lacks the right by then."""
    name = await _store(administrator, materialize=materialize)
    for runs in (1, 2):
        answer = await _call(administrator, name)
        assert answer["row_count"] == len(ROWS)
        assert answer["materialized"] is False
        assert len(listener.connections) >= runs
    before = len(listener.connections)
    with pytest.raises(EngineResponseError) as refused:
        await _call(ordinary, name)
    assert CODE in str(refused.value), str(refused.value)
    assert len(listener.connections) == before
