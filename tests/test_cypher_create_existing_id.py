"""A Cypher ``CREATE`` never replaces a stored node.

MEDULLA-UNIFIED-DATA-PLANE-R941.
"""

from __future__ import annotations

import asyncio
import os
import uuid
from collections.abc import Iterator

import pytest

from medulla import decision_client as dc
from medulla.client import EngineResponseError, MedullaClient, SyncMedullaClient

try:
    from conftest import (
        TEST_AGENT_ID,
        TEST_SIGNER_KEY,
        register_commons_agents,
        request_context,
    )
except ModuleNotFoundError:  # package-root import
    from tests.conftest import (
        TEST_AGENT_ID,
        TEST_SIGNER_KEY,
        register_commons_agents,
        request_context,
    )

pytestmark = pytest.mark.spec("MEDULLA-UNIFIED-DATA-PLANE-R941")

WRITER, OWNER = "create-writer", "create-owner"


def _connect(graph: str, context: dict[str, object]) -> SyncMedullaClient:
    return SyncMedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        graph_name=graph,
        verified_context=context,
    )


@pytest.fixture
def clients() -> Iterator[tuple[SyncMedullaClient, SyncMedullaClient, str]]:
    """The administrator, one agent and the name of a fresh graph."""
    graph = f"medulla-create-{uuid.uuid4().hex}"
    admin = _connect(graph, request_context())
    admin.tenants.create(graph, graph_type="Global")
    register_commons_agents(WRITER, OWNER, graph=graph)
    writer = _connect(graph, request_context(agent_id=WRITER))
    try:
        yield admin, writer, graph
    finally:
        writer.close()
        try:
            admin.tenants.delete(graph)
        finally:
            admin.close()


def test_create_with_a_stored_id_is_refused_and_keeps_the_node(
    clients: tuple[SyncMedullaClient, SyncMedullaClient, str],
) -> None:
    admin, writer, _ = clients
    writer.query.cypher_write("CREATE (:Note {id: 'kept', text: 'first'})")
    stored = admin.nodes.properties("kept")

    with pytest.raises(EngineResponseError, match="NODE_ID_EXISTS"):
        writer.query.cypher_write(
            "CREATE (:Note {id: 'other'}) CREATE (:Task {id: 'kept', text: 'second'})"
        )

    assert admin.nodes.properties("kept") == stored
    assert admin.nodes.properties("other") is None
    writer.query.cypher_write("MERGE (n:Note {id: 'kept'}) SET n.text = 'changed'")
    assert admin.nodes.properties("kept")["text"] == "changed"


def test_one_statement_creates_an_id_once(
    clients: tuple[SyncMedullaClient, SyncMedullaClient, str],
) -> None:
    admin, writer, _ = clients

    with pytest.raises(EngineResponseError, match="NODE_ID_EXISTS"):
        writer.query.cypher_write(
            "CREATE (:Note {id: 'twice'}) CREATE (:Note {id: 'twice'})"
        )

    assert admin.nodes.properties("twice") is None


def test_create_over_an_unreadable_node_is_refused_and_keeps_it(
    clients: tuple[SyncMedullaClient, SyncMedullaClient, str],
) -> None:
    admin, writer, graph = clients
    owner = _connect(graph, request_context(agent_id=OWNER))
    try:
        owner.nodes.add("hidden", {"type": "Note", "_shared_scope": "private"})
    finally:
        owner.close()
    stored = admin.nodes.properties("hidden")

    with pytest.raises(EngineResponseError):
        writer.query.cypher_write("CREATE (:Note {id: 'hidden', text: 'second'})")

    assert admin.nodes.properties("hidden") == stored


def _register_administrator(agent_id: str) -> None:
    system = _connect("__commons__", request_context())
    try:
        role = "suite:create-admin"
        system.rbac.add_role(role)
        system.rbac.add_grant(role, "All", "Admin", "Allow")
        for action in ("Read", "Write"):
            system.rbac.add_grant(role, "All", action, "Allow")
        system.consensus.register_identity(
            agent_id,
            "Agent",
            [],
            [role],
            signer_id=TEST_AGENT_ID,
            signer_key=TEST_SIGNER_KEY,
        )
    finally:
        system.close()


def test_an_administrator_does_not_create_over_an_unreadable_node(
    clients: tuple[SyncMedullaClient, SyncMedullaClient, str],
) -> None:
    admin, _, graph = clients
    owner = _connect(graph, request_context(agent_id=OWNER))
    try:
        owner.nodes.add("hidden", {"type": "Note", "_shared_scope": "private"})
    finally:
        owner.close()
    stored = admin.nodes.properties("hidden")
    _register_administrator("create-administrator")
    administrator = _connect(graph, request_context(agent_id="create-administrator"))
    try:
        with pytest.raises(EngineResponseError, match="NODE_ID_EXISTS"):
            administrator.query.cypher_write("CREATE (:Note {id: 'hidden', x: 'y'})")
    finally:
        administrator.close()

    assert admin.nodes.properties("hidden") == stored


async def _create_over_a_shared_profile(tag: str) -> tuple[str, object, object]:
    """An Admin-share holder creates the id of a profile hidden from its statements."""
    owner_id, holder_id = f"service:{tag}-owner", f"service:{tag}-holder"
    role, graph_role = f"suite:share-{tag}", f"suite:share-graph-{tag}"
    socket_path = os.environ["GRAPH_SERVICE_SOCKET"]
    system = await MedullaClient.connect(
        socket_path=socket_path, verified_context=request_context()
    )
    clients = [system]
    try:
        await system.rbac.add_role(role)
        await system.rbac.add_role(graph_role)
        for action in ("Read", "Write"):
            await system.rbac.add_grant(graph_role, {"Graph": "__commons__"}, action)
        for agent_id, roles in ((owner_id, []), (holder_id, [role])):
            await system.consensus.register_identity(
                agent_id,
                "Agent",
                [],
                [*roles, graph_role],
                signer_id=TEST_AGENT_ID,
                signer_key=TEST_SIGNER_KEY,
            )
        for agent_id in (owner_id, holder_id):
            clients.append(
                await MedullaClient.connect(
                    socket_path=socket_path,
                    verified_context=request_context(agent_id=agent_id),
                )
            )
        owner, holder = clients[1], clients[2]
        profile_id = f"profile-{tag}"
        profiles = dc.DecisionClient(client=owner)
        await profiles.assistant_profile(
            dc.put_profile_op(
                dc.assistant_profile_wire(
                    profile_id=profile_id,
                    name="Helper",
                    owner_principal=owner_id,
                    instructions="Answer from the cited documents only.",
                    tool_allowlist=["web_search"],
                    preferred_model_profile_refs=["large"],
                    max_context_tokens=32_000,
                    shares=[dc.profile_share(role, "Admin")],
                )
            )
        )
        before = await profiles.assistant_profile(dc.get_profile_op(profile_id))
        refusal = ""
        try:
            await holder.query.cypher_write(
                f"CREATE (:Note {{id: 'assistant_profile:{profile_id}', x: 'y'}})"
            )
        except EngineResponseError as error:
            refusal = str(error)
        after = await profiles.assistant_profile(dc.get_profile_op(profile_id))
        return refusal, before, after
    finally:
        for client in clients:
            await client.close()


def test_a_share_holder_does_not_create_over_a_hidden_record() -> None:
    refusal, before, after = asyncio.run(
        _create_over_a_shared_profile(uuid.uuid4().hex[:10])
    )

    assert "does not exist" in refusal
    assert after == before
