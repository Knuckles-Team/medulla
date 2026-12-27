"""Who moves the position of a source (MEDULLA-INGEST-WORKER-R936)."""

from __future__ import annotations

import uuid

import pytest
from conftest import register_commons_agents

from medulla.client import EngineResponseError
from medulla.generated.ingestion import (
    SourceIngestStatusRequest,
    send_source_ingest_status,
)

from .test_source_governance_served import _connect
from .test_source_stream_versions_served import (
    STREAM,
    _batch,
    _close,
    _connector,
    _ingest_client,
    _submit,
)


@pytest.mark.spec("MEDULLA-INGEST-WORKER-R936")
@pytest.mark.asyncio
async def test_only_its_own_identity_moves_a_position() -> None:
    connector = _connector()
    admin, graph = await _ingest_client(connector)
    word = uuid.uuid4().hex
    people = [f"usr:first-{word}", f"usr:second-{word}"]
    register_commons_agents(*people, graph=graph)
    scopes = ["kg:read", "kg:write"]
    first, second = [
        await _connect(graph, {"agent_id": person, "scopes": scopes})
        for person in people
    ]

    async def page() -> int:
        status = await send_source_ingest_status(
            admin, SourceIngestStatusRequest(connector=connector, stream=STREAM)
        )
        assert status.accepted_checkpoint is not None
        return status.accepted_checkpoint.position["page"]

    def batch(number: int, previous: int | None) -> dict:
        # A record of its own each time, so the position alone decides.
        sent = _batch(connector, number, previous, f"n{number}")
        sent["records"][0]["record_id"] = f"item-{number}"
        return sent

    try:
        await _submit(first, batch(1, None), "one")
        with pytest.raises(EngineResponseError, match="ACCESS_DENIED") as refused:
            await _submit(second, batch(9, 1), "nine")
        assert people[0] not in str(refused.value)
        assert await page() == 1
        await _submit(first, batch(2, 1), "two")
        # An administrator moves it, and the stream stays with its first identity.
        await _submit(admin, batch(3, 2), "three")
        await _submit(first, batch(4, 3), "four")
        assert await page() == 4
    finally:
        for one in (first, second):
            await one.close()
        await _close(admin, graph)
