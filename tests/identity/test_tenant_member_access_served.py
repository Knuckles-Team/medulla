"""Served access of tenant members to a new graph (MEDULLA-IDENTITY-R765.3)."""

import hashlib
import os
import uuid
from collections.abc import Callable

import pytest

from medulla.client import EngineResponseError, SyncMedullaClient

try:
    from conftest import (
        TEST_AGENT_ID,
        TEST_SIGNER_KEY,
        TEST_TENANT,
        request_context,
    )
except ModuleNotFoundError:  # package-root import
    from tests.conftest import (
        TEST_AGENT_ID,
        TEST_SIGNER_KEY,
        TEST_TENANT,
        request_context,
    )

AUTH_SECRET = "test-medulla-secret"
SCOPE = (
    "carrier-tenant:"
    + hashlib.sha256(b"carrier-tenant\0verified\0" + TEST_TENANT.encode()).hexdigest()
)
BY_ID = f"tenant:{TEST_TENANT}"
BY_SCOPE = f"tenant:{SCOPE}"


def _connect(principal: str, graph: str | None = None) -> SyncMedullaClient:
    return SyncMedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        auth_secret=AUTH_SECRET,
        verified_context=request_context(agent_id=principal),
        **({"graph_name": graph} if graph else {}),
    )


def _member(system: SyncMedullaClient, role: str) -> str:
    principal = f"usr:member-{uuid.uuid4().hex[:8]}"
    system.consensus.register_identity(
        principal,
        "Agent",
        [],
        [role],
        signer_id=TEST_AGENT_ID,
        signer_key=TEST_SIGNER_KEY,
    )
    return principal


def _refused(call: Callable[[], object]) -> None:
    with pytest.raises(EngineResponseError, match="ACCESS_DENIED"):
        call()


@pytest.mark.spec("MEDULLA-IDENTITY-R765.3")
@pytest.mark.parametrize("role", [BY_ID, BY_SCOPE])
def test_a_member_uses_a_new_tenant_graph_and_a_stranger_does_not(clean_graph, role):
    """No grant names the graph: the role of the member alone opens it."""
    graph = f"members-{uuid.uuid4().hex[:8]}"
    system = _connect(TEST_AGENT_ID)
    try:
        system.tenants.create(graph, graph_type="Tenant")
        member = _connect(_member(system, role), graph)
        stranger = _connect(_member(system, "tenant:tenant:other"), graph)
        try:
            member.nodes.add("note", {"node_type": "Note", "text": "mine"})
            assert member.nodes.has("note")
            _refused(lambda: stranger.nodes.has("note"))
            _refused(lambda: stranger.nodes.add("theirs", {"node_type": "Note"}))
            assert member.nodes.count() == 1
        finally:
            member.close()
            stranger.close()
    finally:
        system.close()


@pytest.mark.spec("MEDULLA-IDENTITY-R765.3")
@pytest.mark.parametrize("held", [BY_ID, BY_SCOPE])
@pytest.mark.parametrize("denied", [BY_ID, BY_SCOPE])
def test_a_deny_on_the_tenant_role_shuts_the_member_out(clean_graph, held, denied):
    """A Deny holds under either spelling, and only for the denied action."""
    graph = f"denied-{uuid.uuid4().hex[:8]}"
    system = _connect(TEST_AGENT_ID)
    try:
        system.tenants.create(graph, graph_type="Tenant")
        member = _connect(_member(system, held), graph)
        try:
            member.nodes.add("note", {"node_type": "Note"})
            system.rbac.add_role(denied)
            system.rbac.add_grant(denied, {"Graph": graph}, "Write", "Deny")
            _refused(lambda: member.nodes.add("late", {"node_type": "Note"}))
            assert member.nodes.has("note")
            assert not member.nodes.has("late")
        finally:
            member.close()
    finally:
        system.close()
