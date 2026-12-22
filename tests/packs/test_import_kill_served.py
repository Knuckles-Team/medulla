"""An engine that is killed while pack imports wait keeps each pack once.

Several packs of one tenant are sent at the same time, so all but one wait. The engine
is killed as soon as the first is answered. After the restart every import is sent
again as it was: each pack then has one head at its first revision, and the import that
had been answered gives the same receipt.
"""

# spec: MEDULLA-TYPED-PACKS-R041
from __future__ import annotations

import asyncio
import json
import sys
from pathlib import Path
from typing import Any

import pytest
from conftest import (
    TEST_AGENT_ID,
    TEST_SIGNER_KEY,
    TEST_TENANT,
    _start_engine,
    bootstrap_context,
    request_context,
    stop_server,
    wait_for_server,
)

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "typed_packs"))
from ontology_pack_support import import_entries

from medulla import ConnectorPackEntryContent
from medulla.client import MedullaClient, SyncMedullaClient
from medulla.connector_pack import ConnectorPackClient
from medulla.generated.connector_pack import PackAnnotations, PackEntryKind

pytestmark = pytest.mark.no_engine
SECRET = "test-medulla-secret"  # sanitizer:ignore — test-only value
CONNECTORS = [f"kill-import-{n}" for n in range(4)]


def _tools(connector: str) -> list[ConnectorPackEntryContent]:
    return [
        ConnectorPackEntryContent(
            kind=PackEntryKind.TOOL,
            uri=f"tool://{connector}/tool-{n}",
            name=f"tool-{n}",
            media_type="application/json",
            body=json.dumps({"name": f"tool-{n}", "description": "A tool."}).encode(),
            input_schema=b'{"type":"object"}',
            annotations=PackAnnotations(),
        )
        for n in range(40)
    ]


async def _connect(socket: str) -> MedullaClient:
    return await MedullaClient.connect(
        socket_path=socket, auth_secret=SECRET, verified_context=request_context()
    )


async def _import(socket: str, connector: str) -> dict[str, Any]:
    client = await _connect(socket)
    try:
        return await import_entries(client, connector, _tools(connector))
    finally:
        await client.close()


async def _kill_after_the_first(socket: str, process: Any) -> dict[str, Any]:
    """Send every import at once; kill the engine when one of them is answered."""
    calls = {asyncio.create_task(_import(socket, c)): c for c in CONNECTORS}
    done, waiting = await asyncio.wait(calls, return_when=asyncio.FIRST_COMPLETED)
    process.kill()
    process.wait()
    answered = {calls[call]: call.result() for call in done}
    assert waiting, "no import was waiting when the engine was killed"
    _, stuck = await asyncio.wait(waiting, timeout=60)
    for call in stuck:
        call.cancel()
    rest = await asyncio.gather(*waiting, return_exceptions=True)
    for call, result in zip(waiting, rest, strict=True):
        if isinstance(result, dict):
            answered[calls[call]] = result
    return answered


async def _check(socket: str, answered: dict[str, Any]) -> None:
    client = await _connect(socket)
    packs = ConnectorPackClient(client)
    try:
        for connector in CONNECTORS:
            again = await _import(socket, connector)
            assert again["result"] == "imported", again
            assert again["receipt"]["binding_revision"] == 1, again
            if connector in answered:
                assert again["receipt"] == answered[connector]["receipt"]
            assert await _import(socket, connector) == again
            head = await packs.conformance_evidence(
                tenant_id=TEST_TENANT, connector=connector
            )
            assert head.revision == 1
            assert head.pack_digest == again["receipt"]["pack_digest"]
            assert len(head.tool_fingerprints) == 40
    finally:
        await client.close()


def test_imports_sent_again_after_a_kill_are_stored_once(tmp_path: Path) -> None:
    process, socket, log = _start_engine(tmp_path, "before-the-kill")
    try:
        wait_for_server(process, socket, name="before-the-kill", log_path=log)
        boot = SyncMedullaClient.connect(
            socket_path=socket,
            auth_secret=SECRET,
            verified_context=bootstrap_context(),
        )
        try:
            boot.consensus.bootstrap_system_identity(
                agent_id=TEST_AGENT_ID,
                signer_id=TEST_AGENT_ID,
                signer_key=TEST_SIGNER_KEY,
            )
        finally:
            boot.close()
        answered = asyncio.run(_kill_after_the_first(socket, process))
        process, socket, log = _start_engine(tmp_path, "after-the-kill")
        wait_for_server(process, socket, name="after-the-kill", log_path=log)
        asyncio.run(_check(socket, answered))
    finally:
        stop_server(process, name="import-kill", log_path=log)
