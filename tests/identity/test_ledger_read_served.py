"""Who reads the log of changes of a graph (MEDULLA-IDENTITY-R760.34).

A line of the log holds the content of a row, also of one that is gone, and names nobody
who may read it. It is therefore for an administrator of the graph.
"""

from __future__ import annotations

import os
import uuid

import pytest

from medulla.client import EngineResponseError, SyncMedullaClient

try:
    from conftest import register_commons_agents, request_context
except ModuleNotFoundError:  # package-root import
    from tests.conftest import register_commons_agents, request_context

MEMBER = ["kg:read", "kg:write", "node:*", "query:*", "ledger:*", "ledger:read"]


def _connect(context: dict[str, object]) -> SyncMedullaClient:
    return SyncMedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"], verified_context=context
    )


@pytest.mark.spec("MEDULLA-IDENTITY-R760.34")
def test_the_log_of_changes_is_read_by_an_administrator() -> None:
    word = uuid.uuid4().hex
    owner, member = f"usr:owner-{word}", f"usr:member-{word}"
    register_commons_agents(owner, member)
    system = _connect(request_context())
    own = _connect(request_context(agent_id=owner, scopes=MEMBER))
    other = _connect(request_context(agent_id=member, scopes=MEMBER))
    node = f"note-{word}"
    try:
        own.nodes.add(
            node, {"type": "Note", "text": f"t-{word}", "_visibility": "private"}
        )
        assert not other.nodes.properties(node)
        assert any(node in line for line in system.ledger.get())
        for client in (other, own):
            with pytest.raises(EngineResponseError) as refused:
                client.ledger.get()
            assert "ACCESS_DENIED" in str(refused.value)
            assert word not in str(refused.value)
    finally:
        system.nodes.remove(node)
        for client in (system, own, other):
            client.close()
