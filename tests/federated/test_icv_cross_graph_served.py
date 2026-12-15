"""MEDULLA-UNIFIED-DATA-PLANE-R795.2 served proof: one connection configures two graphs.

One connection on graph A, held by a `graph:admin` principal, configures the
integrity policy of graph B. A violating write on B then refuses, the same write on A
(which has no policy) refuses for the missing policy, and a principal without the scope
is refused.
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


async def _connect(graph: str, **context: object) -> MedullaClient:
    return await MedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        graph_name=graph,
        verified_context=request_context(**context),
    )


def _grant_write(agent_id: str, graphs: list[str]) -> None:
    """Register `agent_id` with read and write on exactly `graphs`."""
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
    _grant_write(admin_id, [graph_a, graph_b])
    admin = await _connect(
        graph_a,
        agent_id=admin_id,
        scopes=["graph:admin", "security:admin", "graph:write"],
    )
    try:
        assert await admin.rdf.icv_configure(SHAPES, graph=graph_b)
        # A has no policy: the write refuses for the missing policy.
        with pytest.raises(EngineResponseError, match="policy"):
            await admin.rdf.add_triples(turtle=VIOLATING)
    finally:
        await admin.close()

    on_b = await _connect(graph_b)
    try:
        with pytest.raises(EngineResponseError, match="integrity"):
            await on_b.rdf.add_triples(turtle=VIOLATING)
    finally:
        await on_b.close()

    # Without the scope the call refuses ACCESS_DENIED and names the scope.
    plain_id = f"icv-plain-{run}"
    _grant_write(plain_id, [graph_a, graph_b])
    plain = await _connect(
        graph_a, agent_id=plain_id, scopes=["security:admin", "graph:write"]
    )
    try:
        with pytest.raises(EngineResponseError, match="ACCESS_DENIED") as refused:
            await plain.rdf.icv_configure(SHAPES, graph=graph_b)
        assert "graph:admin" in str(refused.value)
    finally:
        await plain.close()
