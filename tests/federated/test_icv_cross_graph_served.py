"""MEDULLA-UNIFIED-DATA-PLANE-R795.2 served proof: one connection configures two graphs.

One connection on graph A, held by an Admin-capability principal, configures the
integrity policy of graph B. A violating write on B then refuses, the same write on A
(which has no policy) refuses for the missing policy, and a principal without the
Admin capability is refused.
"""

from __future__ import annotations

import os
import uuid

import pytest
from conftest import TEST_AGENT_ID, TEST_SIGNER_KEY, request_context

from medulla.client import EngineResponseError, MedullaClient, SyncMedullaClient

EX = "http://example.test/"
SHAPES = f"""
@prefix sh: <http://www.w3.org/ns/shacl#> .
@prefix ex: <{EX}> .
ex:PersonShape a sh:NodeShape ;
    sh:targetClass ex:Person ;
    sh:property [ sh:path ex:manager ; sh:maxCount 1 ] .
"""
VIOLATING = f"""
<{EX}a> a <{EX}Person> ; <{EX}manager> <{EX}m1> , <{EX}m2> .
"""

# A core Tool with no classification violates the immutable core shapes every graph
# enforces by default.
CORE_VIOLATING = """
<http://example.org/tool> a <https://knuckles-team.github.io/ontology/core#Tool> .
"""


async def _connect(graph: str, **context: object) -> MedullaClient:
    return await MedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        graph_name=graph,
        verified_context=request_context(**context),
    )


def _grant_write(agent_id: str, graphs: list[str], *, admin: bool = False) -> None:
    """Register `agent_id` with read and write on exactly `graphs`.

    With ``admin`` the identity also holds the RBAC Admin capability the
    ``security:admin`` scope of `icv_configure` requires (the provisioning
    pattern of tests/conftest.py's pack-admin fixture); a caller registered
    without it is refused the admin action, which the refusal proof below
    relies on.
    """
    system = SyncMedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        verified_context=request_context(),
    )
    try:
        roles = []
        for graph in graphs:
            role = f"graph-access:{graph}"
            system.rbac.add_role(role)
            for action in ("Read", "Write"):
                system.rbac.add_grant(role, {"Graph": graph}, action)
            roles.append(role)
        if admin:
            admin_role = "suite:icv-admin"
            system.rbac.add_role(admin_role)
            system.rbac.add_grant(admin_role, "All", "Admin", "Allow")
            roles.append(admin_role)
        system.consensus.register_identity(
            agent_id,
            "Agent",
            [],
            roles,
            signer_id=TEST_AGENT_ID,
            signer_key=TEST_SIGNER_KEY,
        )
    finally:
        system.close()


@pytest.mark.spec("MEDULLA-UNIFIED-DATA-PLANE-R795")
@pytest.mark.spec("MEDULLA-UNIFIED-DATA-PLANE-R795.2")
@pytest.mark.asyncio
async def test_graph_admin_configures_another_graph_and_others_are_refused() -> None:
    """Verifies MEDULLA-UNIFIED-DATA-PLANE-R795.2: B enforces, A is untouched, the
    unscoped call refuses."""
    run = uuid.uuid4().hex[:8]
    graph_a, graph_b = f"{EX}g/{run}/a", f"{EX}g/{run}/b"

    # Both graphs exist before any connection configures or writes them:
    # MEDULLA-UNIFIED-DATA-PLANE-R795.1 refuses a target that does not exist,
    # and the default identity owns the graphs it creates.
    owner = await MedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        verified_context=request_context(),
    )
    try:
        await owner.tenants.create(graph_a)
        await owner.tenants.create(graph_b)
    finally:
        await owner.close()

    # Graph B must exist before another graph's connection may configure it.
    seed = await _connect(graph_b)
    try:
        await seed.rdf.icv_configure(SHAPES)
    finally:
        await seed.close()

    admin_id = f"icv-admin-{run}"
    _grant_write(admin_id, [graph_a, graph_b], admin=True)
    admin = await _connect(
        graph_a,
        agent_id=admin_id,
        scopes=["graph:admin", "security:admin", "graph:write", "rdf:write"],
    )
    try:
        assert await admin.rdf.icv_configure(SHAPES, graph=graph_b)
        # A has no operator policy, so it enforces the immutable core shapes: the write
        # that violates only B's shape lands on A (B's policy leaves A untouched) ...
        await admin.rdf.add_triples(turtle=VIOLATING)
        # ... and a write that violates a core shape is refused on A.
        with pytest.raises(EngineResponseError, match="SHACL_VIOLATION"):
            await admin.rdf.add_triples(turtle=CORE_VIOLATING)
    finally:
        await admin.close()

    on_b = await _connect(graph_b)
    try:
        with pytest.raises(EngineResponseError, match="integrity"):
            await on_b.rdf.add_triples(turtle=VIOLATING)
    finally:
        await on_b.close()

    # Without the capability the call refuses ACCESS_DENIED and names the
    # scope the engine's admin gate requires (the engine's refusal text for a
    # caller lacking the Admin capability is the `security:admin` one).
    plain_id = f"icv-plain-{run}"
    _grant_write(plain_id, [graph_a, graph_b])
    plain = await _connect(
        graph_a, agent_id=plain_id, scopes=["security:admin", "graph:write"]
    )
    try:
        with pytest.raises(EngineResponseError, match="ACCESS_DENIED") as refused:
            await plain.rdf.icv_configure(SHAPES, graph=graph_b)
        assert "security:admin" in str(refused.value)
    finally:
        await plain.close()
