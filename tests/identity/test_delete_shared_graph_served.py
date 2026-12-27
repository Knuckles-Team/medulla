"""A right to delete that was granted removes no rows of other people."""

from __future__ import annotations

import os
import uuid

import pytest
from conftest import register_commons_agents, request_context

from medulla.client import EngineResponseError, SyncMedullaClient


@pytest.mark.spec("MEDULLA-IDENTITY-R760.46")
def test_a_granted_right_removes_no_rows_of_others() -> None:
    word = uuid.uuid4().hex
    graph, bob = f"medulla-shared-{word}", f"usr:bob-{word}"

    def connect(**who: str) -> SyncMedullaClient:
        return SyncMedullaClient.connect(
            socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
            graph_name=graph,
            verified_context=request_context(**who),
        )

    system = connect()
    system.tenants.create(graph, graph_type="Global")
    register_commons_agents(bob, graph=graph)
    client = connect(agent_id=bob)
    try:
        client.nodes.add(f"own-{word}", {"type": "Note"})
        theirs = f"theirs-{word}"
        system.nodes.add(
            theirs,
            {"type": "Note", "_owner_id": "usr:cem", "_shared_scope": "private"},
        )
        with pytest.raises(EngineResponseError, match="holds rows of others") as told:
            client.tenants.delete(graph)
        assert "ACCESS_DENIED" in str(told.value)
        assert theirs not in str(told.value) and "usr:cem" not in str(told.value)
        assert system.nodes.has(theirs)
        system.nodes.remove(theirs)
        client.tenants.delete(graph)
        assert graph not in str(system.tenants.list())
    finally:
        client.close()
        if graph in str(system.tenants.list()):
            system.tenants.delete(graph)
        system.close()
