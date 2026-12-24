"""A memory belongs to the agent that stores it, and others read it when it is shared.

Two agents of one tenant without administrator rights store, recall, export and share
over the wire; a restart changes nothing.
"""

# spec: MEDULLA-DECISION-ENGINE-R651.3
from __future__ import annotations

import asyncio
from pathlib import Path
from typing import Any

import msgpack
import pytest
from conftest import TEST_TENANT, register_commons_agents, request_context

from medulla import decision_client as dc
from medulla.client import EngineResponseError, MedullaClient

from .test_memory_quota_restart_served import SECRET, _Server

pytestmark = [
    pytest.mark.no_engine,
    pytest.mark.spec("MEDULLA-DECISION-ENGINE-R651.3"),
]
FIRST, SECOND = "svc:first", "svc:second"
SESSION = "talk-1"
UNKNOWN = "INVALID_ARGUMENT invalid request encoding: a field this engine does not know"


def _record(name: str, **more: Any) -> dict[str, Any]:
    return {
        "memory_id": name,
        "tenant": TEST_TENANT,
        "kind": "fact",
        "tier": "semantic",
        "text": f"harbour note {name}",
        "timestamp_ms": 1_000,
        "importance": 1.0,
        "token_estimate": 10,
        **more,
    }


class _Agent:
    def __init__(self, server: _Server, name: str) -> None:
        self.server = server
        self.context = request_context(agent_id=name, roles=["commons-access"])

    def _call(self, call: Any) -> Any:
        async def run() -> Any:
            client = await MedullaClient.connect(
                socket_path=self.server.socket,
                auth_secret=SECRET,
                verified_context=self.context,
            )
            try:
                return await call(dc.DecisionClient(client=client))
            finally:
                await client.close()

        return asyncio.run(run())

    def raw_remember(self, record: dict[str, Any]) -> str:
        """The refusal of a frame no model of the client has seen; it is not signed, and
        the engine reads a request before it looks at the signature."""
        request = {
            "id": 7,
            "graph": "__commons__",
            "auth_token": "",
            "agent_id": self.context["agent_id"],
            "method": "MemoryRemember",
            "params": {"request": {"record": record, "embedding": [1.0, 0.0]}},
        }
        frame = msgpack.packb(request, use_bin_type=True)
        answer = self._call(
            lambda d: d.client._roundtrip(frame, req_id=7, method="MemoryRemember")
        )
        assert answer.get("result") is None
        return f"{answer.get('error')} {answer.get('error_detail')}"

    def remember(self, record: dict[str, Any], **more: Any) -> Any:
        return self._call(lambda d: d.memory_remember(record, [1.0, 0.0], **more))

    def recalled(self) -> tuple[list[str], list[str], list[str]]:
        """The ids by keyword, by vector and in the export."""
        words = {"keywords": ["harbour"], "budget": 10_000}
        vector = {"query_embedding": [1.0, 0.0], "budget": 10_000}
        found = [
            sorted(
                hit["record"]["memory_id"]
                for hit in self._call(lambda d, r=request: d.memory_recall(r))["hits"]
            )
            for request in (words, vector)
        ]
        export = self._call(lambda d: d.memory_export())
        exported = sorted(record["memory_id"] for record in export["records"])
        return found[0], found[1], exported


def _node(server: _Server, name: str) -> str:
    (node,) = (node for node in server.rows() if node.endswith(f":{name}"))
    return node


def test_an_agent_recalls_its_own_memories_and_another_only_shared_ones(
    tmp_path: Path,
) -> None:
    server = _Server(tmp_path, 0)
    try:
        server.bootstrap()
        register_commons_agents(
            FIRST, SECOND, socket_path=server.socket, auth_secret=SECRET
        )
        first, second = _Agent(server, FIRST), _Agent(server, SECOND)
        first.remember(_record("one"))
        first.remember(_record("two"))
        assert first.recalled() == (["one", "two"],) * 3
        assert second.recalled() == ([], [], [])
        second.remember(_record("three"))
        assert second.recalled() == (["three"],) * 3
        assert first.recalled() == (["one", "two"],) * 3
        # A record under the id of somebody else is not there for this caller.
        with pytest.raises(EngineResponseError, match="one does not exist"):
            second.remember(_record("one"))
        # Nor does a request name another owner or open the row.
        for key, value in (("_owner_id", SECOND), ("_visibility", "public")):
            with pytest.raises(ValueError, match=f"unknown field `{key}`"):
                first.remember(_record("named", **{key: value}))
            # The engine itself refuses it, also for a client that checks nothing.
            assert UNKNOWN not in first.raw_remember(_record("named"))
            record = _record("named", **{key: value})
            assert UNKNOWN in first.raw_remember(record)
            assert first.recalled() == (["one", "two"],) * 3

        client = server.client(first.context)
        try:
            client.rbac.share_grant(_node(server, "one"), "tenant", [SECOND])
        finally:
            client.close()
        shared = ["one", "three"]
        assert second.recalled() == (shared,) * 3
        server.stop()
        server = _Server(tmp_path, 1)
        first, second = _Agent(server, FIRST), _Agent(server, SECOND)
        assert first.recalled() == (["one", "two"],) * 3
        assert second.recalled() == (shared,) * 3
    finally:
        server.stop()


def test_an_episode_seals_only_records_its_caller_may_read(tmp_path: Path) -> None:
    server = _Server(tmp_path, 0)
    try:
        server.bootstrap()
        register_commons_agents(
            FIRST, SECOND, socket_path=server.socket, auth_secret=SECRET
        )
        first, second = _Agent(server, FIRST), _Agent(server, SECOND)

        def turn(name: str, at: int) -> dict[str, Any]:
            episodic = {"tier": "episodic", "session_id": SESSION, "timestamp_ms": at}
            return _record(name, **episodic)

        def seal(name: str, preceding: str) -> dict[str, Any]:
            return {
                "episode_id": name,
                "session_id": SESSION,
                "preceding": [preceding],
            }

        first.remember(turn("t1", 1_000))
        with pytest.raises(EngineResponseError, match="t1 does not exist"):
            second.remember(turn("t2", 2_000), episode=seal("e2", "t1"))
        first.remember(turn("t3", 3_000), episode=seal("e1", "t1"))
        episode = server.rows()[_node(server, "e1")]
        assert episode["_owner_id"] == FIRST
        assert episode["_visibility"] == "private"
    finally:
        server.stop()
