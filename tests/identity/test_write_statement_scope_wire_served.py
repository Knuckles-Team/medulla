"""The graph store protocol and Bolt follow the write rule of the native protocol.

MEDULLA-IDENTITY-R760.9: a write statement sees and changes only what its caller may.
"""

from __future__ import annotations

import http.client
import os
import socket
import struct
import urllib.parse
import uuid
from collections.abc import Iterator
from typing import Any

import pytest

from medulla.client import SyncMedullaClient

try:
    from conftest import (
        TEST_AGENT_ID,
        TEST_SIGNER_KEY,
        bootstrap_context,
        find_server_binary,
        register_commons_agents,
        request_context,
        spawn_server,
        stop_server,
        strict_server_env,
        tenant_request_context,
        wait_for_server,
    )
except ModuleNotFoundError:  # package-root import
    from tests.conftest import (
        TEST_AGENT_ID,
        TEST_SIGNER_KEY,
        bootstrap_context,
        find_server_binary,
        register_commons_agents,
        request_context,
        spawn_server,
        stop_server,
        strict_server_env,
        tenant_request_context,
        wait_for_server,
    )

pytestmark = [
    pytest.mark.spec("MEDULLA-IDENTITY-R760.9"),
    pytest.mark.no_engine,
]

SECRET = "write-scope-wire-secret"  # sanitizer:ignore — test-only value
GRAPH = "write-scope-wire"
OWNER, OTHER = "wire-owner", "wire-other"
LABEL = "http://www.w3.org/2004/02/skos/core#prefLabel"


def _free_port() -> int:
    with socket.socket() as probe:
        probe.bind(("127.0.0.1", 0))
        return probe.getsockname()[1]


class Engine:
    """One engine with a SPARQL and a Bolt listener on the loopback interface."""

    def __init__(self, socket_path: str, sparql_port: int, bolt_port: int) -> None:
        self.socket_path = socket_path
        self.sparql_port = sparql_port
        self.bolt_port = bolt_port

    def client(
        self, context: dict[str, object], graph: str = GRAPH
    ) -> SyncMedullaClient:
        return SyncMedullaClient.connect(
            socket_path=self.socket_path,
            auth_secret=SECRET,
            graph_name=graph,
            verified_context=context,
        )

    def graph_store(
        self, client: SyncMedullaClient, verb: str, update: str, body: str
    ) -> tuple[int, str]:
        """One graph store request, signed for the update its verb stands for."""
        request: dict[str, Any] = {
            "id": 7,
            "graph": GRAPH,
            "auth_token": "",
            "method": "ApplyMutation",
            "params": {"event_type": "sparql_http_update_v1", "query": update},
        }
        token = client._client._compute_verified_token(request, None)
        connection = http.client.HTTPConnection("127.0.0.1", self.sparql_port, 60)
        try:
            connection.request(
                verb,
                "/rdf-graphs/service?graph=" + urllib.parse.quote(GRAPH, safe=""),
                body=body.encode(),
                headers={
                    "Content-Type": "application/n-triples",
                    "Authorization": f"Bearer {token}",
                    "X-Epistemic-Request-Id": "7",
                },
            )
            response = connection.getresponse()
            return response.status, response.read().decode()
        finally:
            connection.close()


@pytest.fixture(scope="module")
def engine(tmp_path_factory) -> Iterator[Engine]:
    binary = find_server_binary()
    assert binary, "supply a prebuilt full MEDULLA_TEST_BINARY"
    runtime = tmp_path_factory.mktemp("scope-wire")
    persist = runtime / "persist"
    persist.mkdir()
    log_path = runtime / "engine.log"
    served = Engine(str(runtime / "engine.sock"), _free_port(), _free_port())
    env = strict_server_env(
        str(runtime / "security"), auth_secret=SECRET, persist_dir=str(persist)
    )
    env.update(
        MEDULLA_ENCRYPTION_KEY="write-scope-wire-key",
        MEDULLA_SPARQL_ADDR=f"127.0.0.1:{served.sparql_port}",
        MEDULLA_BOLT_ADDR=f"127.0.0.1:{served.bolt_port}",
    )
    process = spawn_server(
        [binary, "--socket-path", served.socket_path],
        env={**os.environ, **env},
        log_path=log_path,
    )
    try:
        wait_for_server(
            process, served.socket_path, name="scope wire engine", log_path=log_path
        )
        with served.client(bootstrap_context(), "__commons__") as bootstrap:
            bootstrap.consensus.bootstrap_system_identity(
                agent_id=TEST_AGENT_ID,
                signer_id=TEST_AGENT_ID,
                signer_key=TEST_SIGNER_KEY,
            )
        with served.client(request_context()) as admin:
            admin.tenants.create(GRAPH, graph_type="Global")
        register_commons_agents(
            OWNER,
            OTHER,
            socket_path=served.socket_path,
            auth_secret=SECRET,
            graph=GRAPH,
        )
        yield served
    finally:
        stop_server(process, name="scope wire engine", log_path=log_path)


@pytest.fixture
def private(engine: Engine) -> Iterator[tuple[str, SyncMedullaClient]]:
    """A row only its owner reads, and the client of the administrator."""
    node = f"<urn:wire:{uuid.uuid4().hex}>"
    with engine.client(request_context(agent_id=OWNER)) as owner:
        owner.nodes.add(
            node,
            {"type": "Note", "_shared_scope": "private", LABEL: "for the owner"},
        )
    with engine.client(request_context()) as admin:
        yield node, admin


@pytest.mark.parametrize("verb", ["POST", "PUT", "DELETE"])
def test_a_graph_store_request_follows_the_rule(
    engine: Engine, private: tuple[str, SyncMedullaClient], verb: str
) -> None:
    node, admin = private
    before = admin.nodes.properties(node)
    triple = f'{node} <{LABEL}> "changed" .'
    insert = f"INSERT DATA {{\n{triple}\n}}"
    update, body = {
        "POST": (insert, triple),
        "PUT": (f"CLEAR DEFAULT; {insert}", triple),
        "DELETE": ("CLEAR DEFAULT", ""),
    }[verb]
    with engine.client(request_context(agent_id=OTHER)) as other:
        status, text = engine.graph_store(other, verb, update, body)
    assert status >= 400 and status != 401, (status, text)
    expected = "INVALID_ARGUMENT" if verb == "POST" else "ACCESS_DENIED"
    assert expected in text
    assert admin.nodes.properties(node) == before
    foreign = tenant_request_context("tenant-of-others", agent_id=OTHER)
    with engine.client(foreign) as stranger:
        status, text = engine.graph_store(stranger, verb, update, body)
    assert status >= 400 and node not in text, (status, text)
    assert admin.nodes.properties(node) == before


def _pack(value: object) -> bytes:
    if isinstance(value, dict):
        fields = b"".join(_pack(key) + _pack(item) for key, item in value.items())
        return bytes([0xA0 + len(value)]) + fields
    if isinstance(value, int):
        return struct.pack(">b", value)
    text = str(value).encode()
    return b"\xd2" + struct.pack(">I", len(text)) + text


class Bolt:
    """The few messages of the Bolt protocol this test sends."""

    def __init__(self, port: int, auth: dict[str, str]) -> None:
        self.socket = socket.create_connection(("127.0.0.1", port), 60)
        self.socket.sendall(b"\x60\x60\xb0\x17\x00\x00\x04\x04" + b"\x00" * 12)
        assert self._read(4) == b"\x00\x00\x04\x04"
        self.hello = self.send(0x01, auth)

    def _read(self, length: int) -> bytes:
        data = b""
        while len(data) < length:
            part = self.socket.recv(length - len(data))
            assert part, "the listener closed the connection"
            data += part
        return data

    def _message(self) -> bytes:
        body = b""
        while size := struct.unpack(">H", self._read(2))[0]:
            body += self._read(size)
        return body

    def send(self, tag: int, *fields: object) -> bytes:
        """Send one message; answer its last reply: success 0x70, failure 0x7f."""
        body = bytes([0xB0 + len(fields), tag]) + b"".join(map(_pack, fields))
        for start in range(0, len(body), 0xFFFF):
            part = body[start : start + 0xFFFF]
            self.socket.sendall(struct.pack(">H", len(part)) + part)
        self.socket.sendall(b"\x00\x00")
        while (reply := self._message())[1] == 0x71:
            pass
        return reply


@pytest.mark.parametrize(
    "text",
    [
        "MATCH (n:Note {mark: '%s'}) SET n.text = 'changed'",
        "MATCH (n:Note {mark: '%s'}) DETACH DELETE n",
        "MATCH (n:Note {mark: '%s'}) CREATE (:Copy {text: 'seen'})",
    ],
)
def test_a_bolt_write_follows_the_rule(engine: Engine, text: str) -> None:
    mark = uuid.uuid4().hex
    with engine.client(request_context(agent_id=OWNER)) as owner:
        owner.nodes.add(
            mark,
            {
                "type": "Note",
                "_shared_scope": "private",
                "mark": mark,
                "text": "for the owner",
            },
        )
    with engine.client(request_context()) as admin:
        before = admin.nodes.properties(mark)
        with engine.client(request_context(agent_id=OTHER)) as other:
            auth = other._client.fresh_bolt_auth_token(GRAPH)
        session = Bolt(engine.bolt_port, auth)
        try:
            assert session.hello[1] == 0x70, session.hello
            ran = session.send(0x10, text % mark, {}, {})
            assert ran[1] == 0x70, ran
            assert session.send(0x3F, {"n": -1})[1] == 0x70
        finally:
            session.socket.close()
        assert admin.nodes.properties(mark) == before
        assert admin.query.cypher_read("MATCH (n:Copy) RETURN n.text") == []
