"""A remote engine is reached only on a named port (MEDULLA-FEDERATED-QUERY-R043.3).

Two stand-in servers listen on loopback. The operator named the port of one. The other
one stands for any service on the same host: no connection may reach it.
"""

from __future__ import annotations

import socket
import threading
import uuid
from collections.abc import Iterator
from typing import Any

import pytest

from medulla.client import EngineResponseError

REFUSED = "OUTBOUND_TARGET_DENIED"
SETTING = "foreign.engine.allowed_ports"


class Listener:
    """A server that counts its connections and closes each one."""

    def __init__(self) -> None:
        self.connections = 0
        self.socket = socket.create_server(("127.0.0.1", 0))
        self.port = int(self.socket.getsockname()[1])
        threading.Thread(target=self._serve, daemon=True).start()

    def _serve(self) -> None:
        while True:
            try:
                connection, _ = self.socket.accept()
            except OSError:
                return
            self.connections += 1
            connection.close()


@pytest.fixture(scope="module")
def listeners() -> Iterator[tuple[Listener, Listener]]:
    named, other = Listener(), Listener()
    yield named, other
    named.socket.close()
    other.socket.close()


@pytest.fixture(scope="module")
def engine_env(listeners: tuple[Listener, Listener]) -> dict[str, str]:
    named, _ = listeners
    return {"MEDULLA_FOREIGN_ENGINE_ALLOWED_PORTS": str(named.port)}


def _source(port: int) -> dict[str, Any]:
    return {
        "RemoteEngine": {
            "endpoint": f"127.0.0.1:{port}",
            "graph": "__commons__",
            "secret": "stand-in-secret",  # sanitizer:ignore - test-only value
            "context": {
                "principal": "agent:ports-test",
                "agent_id": "agent:ports-test",
                "tenant": "tenant-test",
                "audience": "medulla",
                "roles": [],
                "scopes": ["kg:read"],
                "policy_version": "test",
                "delegation": [],
            },
            "uql": "MATCH (:Doc)",
        }
    }


@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R043.3")
def test_only_a_named_port_is_reached(
    clean_graph: Any, listeners: tuple[Listener, Listener]
) -> None:
    named, other = listeners

    # The registration refuses the other port and names the source and the setting.
    name = f"peer-{uuid.uuid4().hex[:8]}"
    with pytest.raises(EngineResponseError) as refused:
        clean_graph.query.register_foreign_source(name, _source(other.port))
    answer = str(refused.value)
    assert REFUSED in answer and SETTING in answer and name in answer, answer
    assert str(other.port) not in answer, answer

    # A source written into the plan is refused as well, before any connection.
    plan = [{"ForeignScan": {"source": _source(other.port), "join": False}}]
    with pytest.raises(EngineResponseError) as refused:
        clean_graph.query.unified(plan)
    assert REFUSED in str(refused.value), str(refused.value)
    assert other.connections == 0

    # The named port is dialled; the stand-in is no engine, so the read itself fails.
    clean_graph.query.register_foreign_source(name, _source(named.port))
    plan = [{"ForeignScan": {"source": {"Named": {"name": name}}, "join": False}}]
    with pytest.raises(EngineResponseError) as failed:
        clean_graph.query.unified(plan)
    assert REFUSED not in str(failed.value), str(failed.value)
    assert named.connections >= 1
    assert other.connections == 0
