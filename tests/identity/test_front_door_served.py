"""What each listener grants a connection before anybody has signed in on it.

A connection that says nothing is closed after the time for the sign-in, only so many
may wait at once, and a first message nested too deep is refused by a server that goes
on.
"""

from __future__ import annotations

import os
import re
import socket
import struct
import time
from pathlib import Path

import pytest
from conftest import request_context

from medulla.client import SyncMedullaClient

pytestmark = pytest.mark.spec("MEDULLA-IDENTITY-R760.44")

SOURCES = Path(__file__).resolve().parents[2] / "crates"
PLACES = 3
WIRES = ("AMQP", "BOLT", "MQTT", "MSSQL", "MYSQL", "PGWIRE", "REDIS", "SQLITE", "STOMP")
HTTP = ("FEDERATED", "GRAPHQL", "ICEBERG", "OBS", "SPARQL", "VIZ_INTERACTIVE")
#: What bounds a listener that takes no `Arrival` itself.
OTHER_BOUNDS = {
    "medulla-kernel/src/metrics/serve.rs": "HEAD_TIME",
    "medulla-raft/src/raft/multi.rs": "MAX_RAFT_INBOUND_CONNECTIONS",
    "medulla-server/src/transport.rs": "ConnectionLimits::configured",
}


def _free_port() -> int:
    with socket.socket() as probe:
        probe.bind(("127.0.0.1", 0))
        return int(probe.getsockname()[1])


@pytest.fixture(scope="module")
def ports() -> dict[str, int]:
    return {name: _free_port() for name in (*WIRES, *HTTP)}


@pytest.fixture(scope="module")
def engine_env(ports: dict[str, int]) -> dict[str, str]:
    addresses = {
        f"MEDULLA_{name}_ADDR": f"127.0.0.1:{port}" for name, port in ports.items()
    }
    return {
        **addresses,
        "MEDULLA_WIRE_SIGN_IN_TIMEOUT_MS": "1500",
        "MEDULLA_WIRE_SIGN_IN_CONNECTIONS": str(PLACES),
        "MEDULLA_PGWIRE_STARTUP_TIMEOUT_MS": "1500",
    }


def _closed_after(connection: socket.socket, most: float) -> float:
    """The seconds until the server closed the connection; it may greet first."""
    started = time.monotonic()
    connection.settimeout(most)
    try:
        while connection.recv(4096):
            pass
    except ConnectionResetError:
        pass
    return time.monotonic() - started


def _open(port: int) -> socket.socket:
    return socket.create_connection(("127.0.0.1", port), timeout=5)


def _serves() -> bool:
    with SyncMedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        auth_secret="test-medulla-secret",
        verified_context=request_context(),
    ) as client:
        return client.nodes.count() >= 0


@pytest.mark.parametrize("name", (*WIRES, *HTTP))
def test_a_silent_connection_is_closed(ports: dict[str, int], name: str) -> None:
    with _open(ports[name]) as silent:
        assert _closed_after(silent, 20) < 19


@pytest.mark.parametrize("name", WIRES)
def test_only_so_many_connections_wait_for_a_sign_in(
    ports: dict[str, int], name: str
) -> None:
    waiting = [_open(ports[name]) for _ in range(PLACES)]
    try:
        time.sleep(0.2)
        with _open(ports[name]) as further:
            assert _closed_after(further, 1.0) < 0.9
        for connection in waiting:
            _closed_after(connection, 10)
        with _open(ports[name]) as later:
            later.settimeout(0.5)
            with pytest.raises(TimeoutError):
                while later.recv(4096):
                    pass
    finally:
        for connection in waiting:
            connection.close()


@pytest.mark.parametrize(
    "message",
    [
        pytest.param(b"\x91" * 1_000_000 + b"\xc0", id="lists"),
        pytest.param(b"\xa1\x81a" * 500_000 + b"\xc0", id="maps"),
        pytest.param(b"\xb1\x01" * 500_000 + b"\xc0", id="structures"),
        pytest.param(b"\xd6\xff\xff\xff\xff", id="announced values"),
    ],
)
def test_a_first_bolt_message_is_refused_and_the_server_goes_on(
    ports: dict[str, int], message: bytes
) -> None:
    with _open(ports["BOLT"]) as connection:
        connection.sendall(b"\x60\x60\xb0\x17" + b"\x00\x00\x04\x04" + bytes(12))
        assert connection.recv(4) == b"\x00\x00\x04\x04"
        for start in range(0, len(message), 65_535):
            part = message[start : start + 65_535]
            connection.sendall(struct.pack(">H", len(part)) + part)
        connection.sendall(b"\x00\x00")
        assert b"Neo.ClientError.Request.Invalid" in connection.recv(4096)
    assert _serves()


def test_every_listener_bounds_what_comes_before_the_sign_in() -> None:
    """A new listener without a bound fails here."""
    accepts = re.compile(r"listener\s*\.accept\(\)\s*\.await")
    seen = {}
    for path in SOURCES.glob("*/src/**/*.rs"):
        if "test" in path.name or path.relative_to(SOURCES).parts[0].endswith("-tests"):
            continue
        served = re.split(r"\n\s*#\[cfg\(test\)\]", path.read_text(encoding="utf-8"))[0]
        if accepts.search(served):
            name = path.relative_to(SOURCES).as_posix()
            bound = OTHER_BOUNDS.get(name, r"\.admit\(\)|read_request\(")
            seen[name] = bool(re.search(bound, served))
    assert len(seen) >= len(WIRES) + len(HTTP)
    assert [name for name, bounded in seen.items() if not bounded] == []
