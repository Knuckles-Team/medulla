"""MEDULLA-IDENTITY-R760.17 served proof: the queues and streams of a graph serve every
person who may write to it, and only the queue operations read or write their rows."""

from __future__ import annotations

import contextlib
import os
import uuid
from collections.abc import AsyncIterator
from typing import Any

import pytest
import pytest_asyncio
from conftest import register_commons_agents, request_context

from medulla.client import EngineResponseError, MedullaClient

pytestmark = [pytest.mark.spec("MEDULLA-IDENTITY-R760.17"), pytest.mark.asyncio]
NOW = 1_000_000


@pytest_asyncio.fixture
async def clients(start_medulla_server: Any) -> AsyncIterator[list[MedullaClient]]:
    """Two persons without administrator rights, and the System identity."""
    names = [f"usr:{who}-{uuid.uuid4().hex[:8]}" for who in ("first", "second")]
    register_commons_agents(*names)
    contexts = [request_context(agent_id=name) for name in names] + [request_context()]
    opened = [
        await MedullaClient.connect(
            socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
            graph_name="__commons__",
            verified_context=context,
        )
        for context in contexts
    ]
    yield opened
    for client in opened:
        await client.close()


async def _queue(client: MedullaClient) -> tuple[str, str]:
    exchange, queue = f"x-{uuid.uuid4().hex[:8]}", f"q-{uuid.uuid4().hex[:8]}"
    await client.broker.declare_exchange(exchange, "direct")
    await client.broker.declare_queue(queue)
    await client.broker.bind_queue(exchange, queue, "k")
    return exchange, queue


async def test_two_persons_share_a_queue(clients: list[MedullaClient]) -> None:
    first, second, _ = clients
    exchange, queue = await _queue(first)
    for client in (first, second):  # a second declaration changes nothing
        await client.broker.declare_exchange(exchange, "direct")
        await client.broker.declare_queue(queue)
        await client.broker.bind_queue(exchange, queue, "k")
    sent = [(first, b"1"), (second, b"2"), (first, b"3"), (second, b"4")]
    for client, body in sent:
        assert await client.broker.publish(exchange, "k", body) == 1
    for client in (first, second, first):
        token = await client.broker.publish_confirmed(exchange, "k", b"c", now_ms=NOW)
        assert token["confirmed"]
        await client.broker.publish_ex(exchange, "k", b"p", now_ms=NOW)
    for client, producer in ((first, "p1"), (second, "p2"), (first, "p1")):
        await client.broker.publish_idempotent(
            exchange, "k", b"i", producer_id=producer + queue, seq=1, now_ms=NOW
        )

    # Four publishes, three confirmed, three with a policy, and one repeat that is none.
    taken = []
    for number in range(12):
        consumer = ("first", "second")[number % 2]
        message = await clients[number % 2].broker.consume(
            queue, group="g", consumer=consumer, now_ms=NOW, lease_ms=1_000
        )
        assert message is not None, number
        assert await clients[number % 2].broker.ack(
            queue, message[0], consumer=consumer, now_ms=NOW + 1
        )
        taken.append(message[0])
    assert len(set(taken)) == 12
    left = await first.broker.consume(
        queue, group="g", consumer="first", now_ms=NOW, lease_ms=1_000
    )
    assert left is None


async def test_two_persons_share_a_stream(clients: list[MedullaClient]) -> None:
    first, second, _ = clients
    stream = f"s-{uuid.uuid4().hex[:8]}"
    for client in (first, first, second):
        await client.broker.stream_declare(stream, max_messages=2)
    offsets = [
        await client.broker.stream_publish(stream, b"m", NOW + number)
        for number, client in enumerate((first, first, second, first))
    ]
    assert offsets == [0, 1, 2, 3]
    for client, offset in ((first, 1), (first, 2), (second, 3)):
        await client.broker.stream_commit_offset(stream, "g", offset)
    assert await first.broker.stream_committed_offset(stream, "g") == 3
    assert await second.broker.stream_trim(stream, NOW + 9) == 2


async def test_no_node_call_reads_or_writes_the_rows_of_a_queue(
    clients: list[MedullaClient],
) -> None:
    first, second, system = clients
    exchange, queue = await _queue(first)
    assert await first.broker.publish(exchange, "k", b"for the consumer only") == 1
    label = f"qmsg:{queue}"
    message, counter = f"broker:msg:{queue}:0", f"broker:seq:{queue}"
    rows = [
        message,
        counter,
        f"broker:qpolicy:{queue}",
        f"broker:ex:{exchange}",
        f"broker:bind:{exchange}\x01{queue}\x01k",
    ]
    before = {row: await system.nodes.properties(row) for row in rows}
    assert None not in before.values()
    forged = {"type": label, "status": "pending", "payload": "ff", "seq": 0}
    fresh = f"broker:msg:{queue}:99"
    for person in (first, second):
        for row in rows:
            assert await person.nodes.properties(row) is None
        listed = await person._send(
            "GetNodesByLabel", {"label": label, "limit": 9}, "__commons__"
        )
        assert not listed
        for row in (*rows, fresh, f"broker:seq:new-{queue}"):
            with pytest.raises(EngineResponseError):
                await person.nodes.add(row, dict(forged))
            with pytest.raises(EngineResponseError):
                await person.lifecycle.batch_update(
                    [{"op": "upsert_node", "id": row, "properties": dict(forged)}]
                )
        with pytest.raises(EngineResponseError):
            await person.nodes.create_if_absent(fresh, dict(forged))
        for row in rows:
            with pytest.raises(EngineResponseError):
                await person.nodes.remove(row)
        # A statement sees none of the rows: refused or without a match, it leaves them
        # as they are.
        for statement in (
            f"MATCH (n) WHERE n.queue = '{queue}' SET n.payload = 'ff'",
            f"MATCH (n) WHERE n.queue = '{queue}' DETACH DELETE n",
            f"CREATE (n:Note {{id: '{fresh}', payload: 'ff'}})",
        ):
            with contextlib.suppress(EngineResponseError):
                await person.query.cypher_write(statement)
    assert {row: await system.nodes.properties(row) for row in rows} == before
    assert await system.nodes.properties(fresh) is None


@pytest.mark.parametrize("shared", [False, True])
async def test_a_row_that_only_looks_like_a_message_is_none(
    clients: list[MedullaClient], shared: bool
) -> None:
    first, second, _ = clients
    exchange, queue = await _queue(first)
    stream, other = f"s-{uuid.uuid4().hex[:8]}", f"q-{uuid.uuid4().hex[:8]}"
    await first.broker.stream_declare(stream, max_messages=1)
    await first.broker.publish(exchange, "k", b"real")
    await first.broker.stream_publish(stream, b"real", NOW)
    await first.broker.declare_queue(other)
    access = {"_shared_scope": "org"} if shared else {}
    message: dict[str, Any] = {
        "type": f"qmsg:{queue}",
        "queue": queue,
        "status": "pending",
    }
    planted: list[dict[str, Any]] = [
        {**message, "seq": -1, "priority": 999_999, "payload": "ff"},
        {**message, "seq": -2, "payload": "ff", "expires_at": 1},
        {"type": f"smsg:{stream}", "offset": 0, "ts": 1, "payload": "ff"},
        {"type": "BrokerBinding", "exchange": exchange, "queue": other}
        | {"routing_key": "k"},
    ]
    for row in planted:
        await second.nodes.add(f"note-{uuid.uuid4().hex}", {**row, **access})

    taken = await first.broker.consume(
        queue, group="g", consumer="first", now_ms=NOW, lease_ms=1_000
    )
    assert taken is not None and taken[1]["payload"] == b"real".hex()
    for client in (first, second):
        rest = await client.broker.consume(
            queue, group="g", consumer="second", now_ms=NOW, lease_ms=1_000
        )
        assert rest is None
        read = await client.broker.stream_read(stream)
        assert [payload for _, payload in read] == [b"real"]
    # A planted binding sends no copy to a queue its writer reads.
    assert await first.broker.publish(exchange, "k", b"again") == 1
    assert await first.broker.stream_trim(stream, NOW) == 0
