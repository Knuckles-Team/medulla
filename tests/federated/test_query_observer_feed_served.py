"""MEDULLA-FEDERATED-QUERY-R745: every served query appends one query observer event.

A SQL query is answered, and the tenant observer log then holds one `query`
event for it. Its attributes name the language, the duration, the row count and a
digest of the query text, and never hold the text itself. The deployment holds
the one `MEDULLA_TENANT` tenant (MEDULLA-IDENTITY-R727) and concurrent tests
share its log, so the proof counts the events carrying this query's digest —
its text carries a fresh uuid — instead of demanding an empty log.
"""

from __future__ import annotations

import asyncio
import hashlib
import os
import time
import uuid

import pytest
from conftest import request_context

from medulla.client import MedullaClient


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
        client = await _connect(request_context())
        query = f"SELECT 1 AS n, '{uuid.uuid4().hex}' AS marker"
        digest = _digest(query)

        async def events_with_digest() -> list[dict]:
            """Every retained query event of this digest, paging the whole log."""
            found: list[dict] = []
            after: int | None = None
            while True:
                page = await client.events.list(
                    kinds=["query"], after_seq=after, limit=500
                )
                found.extend(
                    event
                    for event in page["events"]
                    if event["attrs"].get("query_digest") == digest
                )
                after = page.get("next_after_seq")
                if after is None:
                    return found

        try:
            assert await events_with_digest() == []
            rows = await client.query.sql(query)
            assert rows
            deadline = time.monotonic() + 30
            events: list[dict] = []
            while time.monotonic() < deadline:
                events = await events_with_digest()
                if events:
                    break
                await asyncio.sleep(0.5)
            assert len(events) == 1, events
            event = events[0]
            assert event["kind"] == "query"
            assert event["state"] == "ok"
            attrs = event["attrs"]
            assert attrs["language"] == "sql"
            assert attrs["query_digest"] == digest
            assert int(attrs["rows"]) == len(rows)
            assert int(attrs["duration_ms"]) >= 0
            # The event never holds the query text.
            assert all("SELECT" not in value for value in attrs.values())
        finally:
            await client.close()

    asyncio.run(scenario())
