"""A restart leaves the memory usage counter of a tenant as it is.

The counter behind ``memory.tenant_max_bytes`` is a stored node. Opening the graph
again must not count the stored memories a second time, and a write after it still
counts.
"""

# spec: MEDULLA-DECISION-ENGINE-R154.1
from __future__ import annotations

import asyncio
from pathlib import Path
from typing import Any

import pytest
from conftest import (
    TEST_AGENT_ID,
    TEST_SIGNER_KEY,
    TEST_TENANT,
    _start_engine,
    bootstrap_context,
    register_commons_agents,
    request_context,
    stop_server,
    wait_for_server,
)

from medulla import decision_client as dc
from medulla.client import MedullaClient, SyncMedullaClient

pytestmark = pytest.mark.no_engine
SECRET = "test-medulla-secret"  # sanitizer:ignore — test-only value
RESTARTS = 3


async def _remember(
    socket_path: str, name: str, context: dict[str, object] | None = None
) -> None:
    client = await MedullaClient.connect(
        socket_path=socket_path,
        auth_secret=SECRET,
        verified_context=context or request_context(),
    )
    try:
        record = {
            "memory_id": name,
            "tenant": TEST_TENANT,
            "kind": "fact",
            "tier": "semantic",
            "text": f"what {name} says",
            "timestamp_ms": 1_000,
            "importance": 1.0,
            "token_estimate": 10,
        }
        await dc.DecisionClient(client=client).memory_remember(record, [1.0, 0.0])
    finally:
        await client.close()


class _Server:
    def __init__(self, directory: Path, run: int) -> None:
        self.name = f"memory-quota-{run}"
        self.process, self.socket, self.log = _start_engine(directory, self.name, {})
        wait_for_server(self.process, self.socket, name=self.name, log_path=self.log)

    def client(self, context=None) -> SyncMedullaClient:
        return SyncMedullaClient.connect(
            socket_path=self.socket,
            auth_secret=SECRET,
            verified_context=context or request_context(),
        )

    def rows(self) -> dict[str, dict[str, Any]]:
        client = self.client()
        try:
            return dict(client.nodes.list())
        finally:
            client.close()

    def counted(self) -> int:
        kind = "MemoryTenantUsage"
        (row,) = (row for row in self.rows().values() if row.get("type") == kind)
        return row["bytes"]

    def forget(self, name: str) -> None:
        (node,) = (node for node in self.rows() if node.endswith(f":{name}"))
        client = self.client()
        try:
            client.nodes.remove(node)
        finally:
            client.close()

    def bootstrap(self) -> None:
        boot = self.client(bootstrap_context())
        try:
            boot.consensus.bootstrap_system_identity(
                agent_id=TEST_AGENT_ID,
                signer_id=TEST_AGENT_ID,
                signer_key=TEST_SIGNER_KEY,
            )
        finally:
            boot.close()

    def stop(self) -> None:
        stop_server(self.process, name=self.name, log_path=self.log)


def test_a_restart_does_not_count_the_stored_memories_again(tmp_path: Path) -> None:
    server = _Server(tmp_path, 0)
    try:
        server.bootstrap()
        asyncio.run(_remember(server.socket, "row1"))
        each = server.counted()
        asyncio.run(_remember(server.socket, "row2"))
        assert server.counted() == 2 * each > 0
        for run in range(1, RESTARTS + 1):
            server.stop()
            server = _Server(tmp_path, run)
            assert server.counted() == 2 * each, f"after restart {run}"
        asyncio.run(_remember(server.socket, "row3"))
        assert server.counted() == 3 * each
        server.forget("row1")
        assert server.counted() == 2 * each
        server.stop()
        server = _Server(tmp_path, RESTARTS + 1)
        assert server.counted() == 2 * each, "a removed memory does not count again"
    finally:
        server.stop()


# spec: MEDULLA-DECISION-ENGINE-R154.1
def test_agents_without_rights_over_others_fill_one_counter(tmp_path: Path) -> None:
    """The counter is a row of the engine; every memory of the tenant still moves it."""
    server = _Server(tmp_path, 0)
    try:
        server.bootstrap()
        # A memory names its agent, so names of one length make rows of one size.
        agents = ("svc:first", "svc:other")
        register_commons_agents(*agents, socket_path=server.socket, auth_secret=SECRET)
        first, second = (
            request_context(agent_id=agent, roles=["commons-access"])
            for agent in agents
        )
        asyncio.run(_remember(server.socket, "row1", first))
        each = server.counted()
        asyncio.run(_remember(server.socket, "row2", first))
        assert server.counted() == 2 * each > 0
        asyncio.run(_remember(server.socket, "row3", second))
        assert server.counted() == 3 * each
    finally:
        server.stop()
