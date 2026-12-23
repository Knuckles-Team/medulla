"""MEDULLA-IDENTITY-R760.5 served proof: a caller who names another queue cannot settle
a message. It answers as for a missing message, and the message does not change."""

from __future__ import annotations

import os
import uuid

import pytest
from conftest import register_commons_agents, request_context


@pytest.mark.spec("MEDULLA-IDENTITY-R760.5")
@pytest.mark.asyncio
@pytest.mark.parametrize("publisher", ["system", "person"])
async def test_a_settle_that_names_another_queue_reaches_no_message(
    start_medulla_server, publisher: str
) -> None:
    from medulla.client import MedullaClient

    suffix = uuid.uuid4().hex[:8]
    owner, other = f"usr:owner-{suffix}", f"usr:other-{suffix}"
    register_commons_agents(owner, other)
    clients = []
    try:
        # Whoever publishes it, a message names no owner (MEDULLA-IDENTITY-R760.17).
        for context in (
            request_context()
            if publisher == "system"
            else request_context(agent_id=owner),
            request_context(agent_id=other),
            request_context(),
        ):
            clients.append(
                await MedullaClient.connect(
                    socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
                    graph_name="__commons__",
                    verified_context=context,
                )
            )
        mine, theirs, system = clients
        exchange, queue, elsewhere = f"x-{suffix}", f"q-{suffix}", f"e-{suffix}"
        now = 1_000_000
        await mine.broker.declare_exchange(exchange, "direct")
        await mine.broker.declare_queue(queue)
        await mine.broker.bind_queue(exchange, queue, "k")
        await theirs.broker.declare_queue(elsewhere)
        assert await mine.broker.publish(exchange, "k", b"payload") == 1
        claimed = await mine.broker.consume(
            queue, group="g", consumer="c1", now_ms=now, lease_ms=100
        )
        assert claimed is not None
        node_id, _ = claimed
        before = await system.nodes.properties(node_id)
        assert before is not None
        assert "_owner_id" not in before and "_owner" not in before

        missing = await theirs.broker.reject(
            elsewhere, f"missing-{suffix}", requeue=False, now_ms=now + 10
        )
        refused = await theirs.broker.reject(
            elsewhere, node_id, requeue=False, now_ms=now + 10
        )
        assert refused == missing == "absent"
        assert await system.nodes.properties(node_id) == before

        assert not await theirs.broker.ack(
            elsewhere, node_id, consumer="c1", now_ms=now + 20
        )
        assert await system.nodes.properties(node_id) == before

        # Its own queue still delivers it once the lease has lapsed.
        again = await mine.broker.consume(
            queue, group="g", consumer="c1", now_ms=now + 100, lease_ms=100
        )
        assert again is not None and again[0] == node_id
        # A reject that names the right queue still works.
        rightful = theirs if publisher == "system" else mine
        proper = await rightful.broker.reject(
            queue, node_id, requeue=False, now_ms=now + 110
        )
        assert proper == "dropped"
    finally:
        for client in clients:
            await client.close()
