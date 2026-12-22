"""Fixtures of the served federation acceptance tests.

``pg_source`` is a disposable PostgreSQL server the served engine reads as an external
SQL source (MEDULLA-UNIFIED-DATA-PLANE-R038.3.6). It is provisioned without a container
runtime from the ``test`` extra's PostgreSQL wheel (`tests/_postgres_server.py`, which
names its loopback endpoint). The loopback endpoints and knobs the engine needs are the
environment of the engine these modules start (`engine_env`), not of this process.
"""

from __future__ import annotations

import json
import socket
import threading
import time
from collections.abc import Iterator
from dataclasses import dataclass, field
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from typing import Any

import pytest
from _postgres_server import PostgresServer, allowed_endpoint, provisioned_postgres


def _free_port() -> int:
    with socket.socket() as probe:
        probe.bind(("127.0.0.1", 0))
        return int(probe.getsockname()[1])


GATEWAY_PORT = _free_port()
# A port nothing listens on: the endpoint of a source whose catalog cannot be read.
DEAD_PORT = _free_port()
# The recorded Hive metastore the metastore-source tests stand up (hms_recorded.py).
HMS_PORT = _free_port()
# The address the written-source tests name (test_inline_source_rights_served.py).
INLINE_PORT = _free_port()
# The served engine reaches connector tools through the fleet gateway; the tests stand a
# loopback gateway on this port. The web cache TTL is two seconds so a test crosses it.
# The environment belongs to the engine these modules start (`engine_env`, see
# `dedicated_engine`), never to this process's os.environ.
ENGINE_ENV = {
    "MEDULLA_FEDERATION_ALLOW": ",".join(
        f"127.0.0.1:{port}" for port in (GATEWAY_PORT, DEAD_PORT, HMS_PORT, INLINE_PORT)
    ),
    "MEDULLA_CONNECTOR_GATEWAY_URL": f"http://127.0.0.1:{GATEWAY_PORT}/gateway",
    "MEDULLA_FEDERATION_WEB_CACHE_TTL_S": "2",
}


@pytest.fixture(scope="module")
def engine_env() -> dict[str, str]:
    return _with_postgres_allow(ENGINE_ENV)


def _with_postgres_allow(env: dict[str, str]) -> dict[str, str]:
    """The engine environment with the PostgreSQL source's loopback port allowed."""
    allow = [*env["MEDULLA_FEDERATION_ALLOW"].split(","), allowed_endpoint()]
    return {**env, "MEDULLA_FEDERATION_ALLOW": ",".join(allow)}


@pytest.fixture(scope="session")
def pg_source() -> Iterator[PostgresServer]:
    with provisioned_postgres() as server:
        yield server


@pytest.fixture
def hms_port() -> int:
    """The loopback port the outbound allow-list admits for the recorded metastore."""
    return HMS_PORT


@pytest.fixture
def dead_port() -> int:
    """A loopback port the outbound allow-list admits but nothing listens on."""
    return DEAD_PORT


@pytest.fixture
def dead_pg_dsn() -> str:
    """A PostgreSQL DSN the outbound allow-list admits but nothing answers."""
    return f"postgres://postgres:unused@127.0.0.1:{DEAD_PORT}/postgres"


WEB_SERVER = "web-stub-mcp"
WEB_TOOL = "web_search"
RECORDED = json.loads(
    (Path(__file__).parent / "web_search_recorded.json").read_text(encoding="utf-8")
)
# The recorded search index (MEDULLA-UNIFIED-DATA-PLANE-R038.5.6): thirty hits in score
# order, served as `offset`/`k` slices by the tool `index_search`.
SEARCH_SERVER = "search-stub-mcp"
SEARCH_TOOL = "index_search"
SEARCH_HITS = json.loads(
    (Path(__file__).parent / "search_index_recorded.json").read_text(encoding="utf-8")
)


@dataclass
class WebGateway:
    """A loopback fleet gateway: replays a recorded `web_search` reply, counts calls."""

    calls: list[dict] = field(default_factory=list)
    # Each call of the recorded search tool (`index_search`), as posted.
    search_calls: list[dict] = field(default_factory=list)
    # Read-time access checks (MEDULLA-FEDERATED-QUERY-R703.3): each check the engine
    # posted, and the record refs this gateway answers as denied.
    access_calls: list[dict] = field(default_factory=list)
    denied_refs: set[str] = field(default_factory=set)
    # Seconds each access check waits before answering (zero: answer at once).
    access_delay_s: float = 0.0
    # Raw-access tool calls (MEDULLA-FEDERATED-QUERY-R729): each call the engine
    # posted, the bytes each tool reports scanning, and the ids the check refuses
    # to clear.
    raw_calls: list[dict] = field(default_factory=list)
    raw_scan_bytes: dict[str, int] = field(
        default_factory=lambda: {
            "raw_search": 4096,
            "raw_check_context": 1024,
            "raw_read_span": 2048,
        }
    )
    raw_uncleared: set[str] = field(default_factory=lambda: {"raw-doc-2"})
    # Event-stream tool calls (MEDULLA-FEDERATED-QUERY-R073.2): each call as posted.
    stream_calls: list[dict] = field(default_factory=list)

    @property
    def row_calls(self) -> int:
        return len(self.calls)


STREAM_SERVER = "events-mcp"
STREAM_TOOL = "read_events"
STREAM_EVENTS = ["ev-1", "ev-2", "ev-3"]
RAW_SERVER = "docs-mcp"
RAW_IDS = ["raw-doc-1", "raw-doc-2", "raw-doc-3"]


def raw_reply(gateway: WebGateway, request: dict, scanned: int) -> dict[str, Any]:
    """The loopback connector's answer to one raw tool call."""
    tool = request["tool"]
    if tool == "raw_search":
        rows = [
            {"id": doc, "score": 0.9 - 0.1 * index} for index, doc in enumerate(RAW_IDS)
        ]
    else:
        asked = request["arguments"]["ids"]
        cleared = [doc for doc in asked if doc not in gateway.raw_uncleared]
        if tool == "raw_check_context":
            rows = [{"id": doc, "score": None} for doc in cleared]
        else:
            rows = [
                {"id": doc, "score": None, "texts": {"span": f"span of {doc}"}}
                for doc in cleared
            ]
    return {
        "source_label": request["source_label"],
        "rows": rows,
        "scan_bytes": scanned,
        "truncated": False,
        "missing_source": None,
    }


@pytest.fixture(scope="session")
def web_gateway() -> Iterator[WebGateway]:
    gateway = WebGateway()

    class Handler(BaseHTTPRequestHandler):
        def do_POST(self) -> None:
            body = json.loads(
                self.rfile.read(int(self.headers.get("Content-Length", "0")))
            )
            known = body.get("server") == WEB_SERVER and body.get("tool") == WEB_TOOL
            searchable = (
                body.get("server") == SEARCH_SERVER and body.get("tool") == SEARCH_TOOL
            )
            op = body["op"]
            if op == "declared_arguments":
                reply: dict[str, Any] = {
                    "arguments": (
                        ["query", "categories", "engines", "language", "pageno"]
                        if known
                        else ["query", "k", "offset"]
                        if searchable
                        else ["from_ms", "to_ms"]
                        if body.get("server") == STREAM_SERVER
                        else None
                    )
                }
            elif op == "access_check":
                gateway.access_calls.append(body)
                if gateway.access_delay_s:
                    time.sleep(gateway.access_delay_s)
                refs = body["record_refs"]
                reply = {
                    "allowed": [r for r in refs if r not in gateway.denied_refs],
                    "denied": [r for r in refs if r in gateway.denied_refs],
                    "checked_at": int(time.time() * 1000),
                }
            elif op == "web_capability":
                reply = {"capability": RECORDED["capability"] if known else None}
            elif op == "rows" and body["request"]["server"] == STREAM_SERVER:
                request = body["request"]
                gateway.stream_calls.append(request)
                reply = {
                    "source_label": request["source_label"],
                    "rows": [{"id": event, "score": None} for event in STREAM_EVENTS],
                    "truncated": False,
                    "missing_source": None,
                }
            elif op == "raw":
                request = body["request"]
                gateway.raw_calls.append(request)
                scanned = gateway.raw_scan_bytes[request["tool"]]
                if scanned > request["max_scan_bytes"]:
                    reply = {"error": "OVER_CEILING"}
                else:
                    reply = raw_reply(gateway, request, scanned)
            elif op == "rows" and body["request"]["server"] == SEARCH_SERVER:
                request = body["request"]
                gateway.search_calls.append(request)
                start = int(request["arguments"]["offset"])
                size = int(request["arguments"]["k"])
                reply = {
                    "source_label": request["source_label"],
                    "rows": SEARCH_HITS[start : start + size],
                    "truncated": False,
                    "missing_source": None,
                }
            else:
                request = body["request"]
                gateway.calls.append(request)
                reply = {
                    "source_label": request["source_label"],
                    "rows": RECORDED["rows"],
                    "truncated": False,
                    "missing_source": None,
                }
            payload = json.dumps(reply).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(payload)))
            self.end_headers()
            self.wfile.write(payload)

        def log_message(self, *args: object) -> None:
            return

    server = ThreadingHTTPServer(("127.0.0.1", GATEWAY_PORT), Handler)
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    try:
        yield gateway
    finally:
        server.shutdown()
