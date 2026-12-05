"""MEDULLA-FEDERATED-QUERY-R752.1: `add_triples` takes exactly one of four formats."""

from __future__ import annotations

from typing import Any

import pytest

from medulla.client import MedullaClient, RdfClient

# Fake-client unit tests only: never needs the shared native engine.
pytestmark = pytest.mark.no_engine


class _FakeClient(MedullaClient):
    def __init__(self) -> None:
        self.sent: list[tuple[str, dict[str, Any] | None]] = []

    async def _send(
        self,
        method: str,
        params: dict[str, Any] | None = None,
        graph: str | None = None,
        *,
        idempotency_key: str | None = None,
    ) -> Any:
        self.sent.append((method, params))
        return {"triples": 1, "multivalue": 0, "dropped_multivalue": 0}


@pytest.mark.spec("MEDULLA-FEDERATED-QUERY-R752.1")
@pytest.mark.asyncio
async def test_exactly_one_of_four_formats_is_required() -> None:
    """Verifies MEDULLA-FEDERATED-QUERY-R752.1: none or several formats raise before
    anything is sent."""
    fake = _FakeClient()
    ops = RdfClient(fake)
    document = "<urn:a> <urn:p> <urn:b> ."
    with pytest.raises(ValueError, match="exactly one"):
        await ops.add_triples()
    for first, second in (
        ("turtle", "ntriples"),
        ("nquads", "trig"),
        ("turtle", "trig"),
    ):
        with pytest.raises(ValueError, match="exactly one"):
            await ops.add_triples(**{first: document, second: document})
    assert fake.sent == []
