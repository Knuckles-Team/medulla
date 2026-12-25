"""MEDULLA-DURABLE-KERNEL-R086.12: a call waits a short time for its own graph.

A client that sends each call once writes to a graph that is not in memory. The store is
loaded in pages of a few rows, so the graph is still opening when the write arrives. The
client is the one of this build without its own repeat, and the released one of the
previous patch when `MEDULLA_PREVIOUS_PATCH_BINARY` names the engine inside its package.
"""

from __future__ import annotations

import json
import os
import subprocess
import sys
from pathlib import Path
from typing import Any

import pytest
from conftest import server_timeout
from test_store_copy_restore import _binary
from test_upgrade_store_listing import (
    AUTH_SECRET,
    TENANT_GRAPH,
    _context,
    _populate,
    _Store,
    _writers,
)

pytestmark = [
    pytest.mark.no_engine,  # The case owns its engine on its own store.
    pytest.mark.spec("MEDULLA-DURABLE-KERNEL-R086.12"),
]

CLIENT = Path(__file__).with_name("_single_send_client.py")
ROWS = 3_000
PAGES = {"MEDULLA_LAZY_OPEN_PAGE_SIZE": "20"}


def _call(socket: str, released: str, *actions: str) -> list[dict[str, Any]]:
    """The answers a client process gets to ``actions``."""
    settings = {
        "socket_path": socket,
        "auth_secret": AUTH_SECRET,
        "graph_name": TENANT_GRAPH,
        "verified_context": _context(),
    }
    env = dict(os.environ)
    if released:
        # <site-packages>/medulla/_bin/medulla-server
        env["PYTHONPATH"] = str(Path(released).resolve().parents[2])
    done = subprocess.run(
        [sys.executable, str(CLIENT), json.dumps(settings), *actions],
        capture_output=True,
        text=True,
        timeout=server_timeout(),
        env=env,
    )
    assert done.returncode == 0, done.stderr
    return json.loads(done.stdout)


@pytest.mark.parametrize("released", _writers())
def test_a_write_sent_once_is_stored_once(released: str, tmp_path: Path) -> None:
    binary = _binary()
    store = _Store(tmp_path)

    async def written() -> None:
        await _populate(store.socket)
        (rows,) = _call(store.socket, "", f"rows:{ROWS}")
        assert "refused" not in rows, rows

    async def not_in_memory() -> None:
        answers = _call(
            store.socket,
            released,
            "add:after-restart",
            "count",
            "evict",
            "add:after-eviction",
            "count",
        )
        assert [answer.get("refused") for answer in answers] == [None] * 5, answers
        once = [answer["sent"] for answer in answers if answer["action"] != "evict"]
        assert once == [1] * 4, answers
        assert [answer["value"] for answer in answers] == [
            None,
            ROWS + 1,
            ROWS + 1,
            None,
            ROWS + 2,
        ]

    store.run(binary, written, **PAGES)
    store.run(binary, not_in_memory, **PAGES)
