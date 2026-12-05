"""MEDULLA-FEDERATED-QUERY-R745: every served query appends one query observer event.

A SQL query is answered, and the tenant observer log then holds exactly one `query`
event. Its attributes name the language, the duration, the row count and a digest of
the query text, and never hold the text itself.
"""

from __future__ import annotations

import asyncio
import hashlib
import os
import time
import uuid

import pytest
from conftest import tenant_request_context

from medulla.client import MedullaClient

QUERY = "SELECT   1 AS n"


async def _connect(context: dict[str, object]) -> MedullaClient:
    return await MedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        verified_context=context,
        timeout=60,
    )


def _digest(text: str) -> str:
    collapsed = " ".join(text.split())
    return hashlib.sha256(collapsed.encode()).hexdigest()[:16]


@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R745")
def test_a_query_appends_one_query_event(clean_graph):
    async def scenario() -> None:
        client = await _connect(
            tenant_request_context(f"tenant-obsq-{uuid.uuid4().hex[:8]}")
        )
        try:
            assert (await client.events.list(kinds=["query"]))["events"] == []
            rows = await client.query.sql(QUERY)
            assert rows
            deadline = time.monotonic() + 30
            events: list[dict] = []
            while time.monotonic() < deadline:
                events = (await client.events.list(kinds=["query"]))["events"]
                if events:
                    break
                await asyncio.sleep(0.5)
            assert len(events) == 1, events
            event = events[0]
            assert event["kind"] == "query"
            assert event["state"] == "ok"
            attrs = event["attrs"]
            assert attrs["language"] == "sql"
            assert attrs["query_digest"] == _digest(QUERY)
            assert int(attrs["rows"]) == len(rows)
            assert int(attrs["duration_ms"]) >= 0
            # The event never holds the query text.
            assert all("SELECT" not in value for value in attrs.values())
        finally:
            await client.close()

    asyncio.run(scenario())
