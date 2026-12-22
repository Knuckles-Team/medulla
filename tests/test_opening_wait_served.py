"""MEDULLA-DURABLE-KERNEL-R086.12: a call waits a short time for its own graph.

The client sends each call once. The store is loaded in pages of a few rows, so its
graph is still opening when the first call after a restart or an eviction arrives.
"""

from __future__ import annotations

from collections.abc import Awaitable, Callable
from pathlib import Path

import pytest
from test_store_copy_restore import _binary
from test_upgrade_store_listing import (
    AUTH_SECRET,
    TENANT_GRAPH,
    _context,
    _populate,
    _Store,
)

import medulla.client as client_module
from medulla.client import MedullaClient

pytestmark = [
    pytest.mark.no_engine,  # The case owns its engine on its own store.
    pytest.mark.spec("MEDULLA-DURABLE-KERNEL-R086.12"),
]

ROWS = 3_000
PAGES = {"MEDULLA_LAZY_OPEN_PAGE_SIZE": "20"}


def test_a_call_sent_once_is_answered_after_an_eviction(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    monkeypatch.setattr(client_module, "_opening_pauses", lambda _end: iter(()))
    binary = _binary()
    store = _Store(tmp_path)

    async def with_client(use: Callable[[MedullaClient], Awaitable[None]]) -> None:
        client = await MedullaClient.connect(
            socket_path=store.socket,
            auth_secret=AUTH_SECRET,
            graph_name=TENANT_GRAPH,
            verified_context=_context(),
        )
        try:
            await use(client)
        finally:
            await client.close()

    async def write(client: MedullaClient) -> None:
        for start in range(0, ROWS, 500):
            await client.lifecycle.batch_update(
                [
                    {"op": "add_node", "id": f"n{i}", "properties": {"type": "Row"}}
                    for i in range(start, start + 500)
                ]
            )

    async def written() -> None:
        await _populate(store.socket)
        await with_client(write)

    async def call_cold(client: MedullaClient) -> None:
        await client.nodes.add("after-restart", {"type": "Row"})
        assert await client.lifecycle.evict_lru(1) == ROWS + 1
        assert await client.nodes.count() == ROWS + 1
        assert await client.lifecycle.evict_lru(1) == ROWS + 1
        await client.nodes.add("after-eviction", {"type": "Row"})
        assert await client.nodes.count() == ROWS + 2

    store.run(binary, written, **PAGES)
    store.run(binary, lambda: with_client(call_cold), **PAGES)
