"""MEDULLA-CONTRACT-R072.1: ``apply_mutation`` forwards its idempotency key."""

from __future__ import annotations

import asyncio
from typing import Any

import pytest

from medulla.client import MedullaClient

pytestmark = pytest.mark.no_engine

REPORT: dict[str, Any] = {
    "operations": 1,
    "inserted": 1,
    "deleted": 0,
    "updated_graphs": [],
    "created_graphs": [],
    "request_sha256": "00" * 32,
    "batch_id": "batch-1",
}


class _Sender(MedullaClient):
    def __init__(self) -> None:
        self.sent: list[tuple[str, Any, object]] = []

    async def _send(
        self,
        method: str,
        params: dict[str, Any] | None = None,
        graph: str | None = None,
        *,
        idempotency_key: str | None = None,
    ) -> Any:
        self.sent.append((method, params, idempotency_key))
        return REPORT


@pytest.mark.spec("MEDULLA-CONTRACT-R072.1")
def test_the_key_reaches_the_sender_and_a_blank_key_refuses() -> None:
    client = _Sender()
    update = "INSERT DATA { <urn:a> <urn:b> <urn:c> }"
    report = asyncio.run(client.apply_mutation("sparql", update, idempotency_key="k1"))
    assert report == REPORT
    assert client.sent == [
        (
            "ApplyMutation",
            {"event_type": "sparql", "query": update, "idempotency_key": "k1"},
            None,
        )
    ]

    asyncio.run(client.apply_mutation("sparql", update))
    assert "idempotency_key" not in client.sent[-1][1]

    for blank in ("", "   "):
        with pytest.raises(ValueError, match="IDEMPOTENCY_KEY_BLANK"):
            asyncio.run(client.apply_mutation("sparql", update, idempotency_key=blank))
    assert len(client.sent) == 2
