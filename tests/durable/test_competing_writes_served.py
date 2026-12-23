"""MEDULLA-DURABLE-KERNEL-R948 served proof: of several writers that start from
one stored state one wins, the others are refused, and no refused write is stored."""

from __future__ import annotations

import asyncio
from collections.abc import Callable
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from typing import Any

import pytest
from conftest import (
    TEST_AGENT_ID,
    TEST_SIGNER_KEY,
    TEST_TENANT,
    bootstrap_context,
    request_context,
)

from medulla.client import EngineResponseError, SyncMedullaClient
from tests.decide.test_process_plan_served import STEPS, _workflow
from tests.identity.test_share_restart_served import AUTH_SECRET, _engine
from tests.identity.test_shared_records_served import ACCOUNT

pytestmark = pytest.mark.spec("MEDULLA-DURABLE-KERNEL-R948")
WRITERS = 6
ROUNDS = 5


def _connect(socket_path: str, context: Any = None) -> SyncMedullaClient:
    return SyncMedullaClient.connect(
        socket_path=socket_path,
        auth_secret=AUTH_SECRET,
        verified_context=context or request_context(),
    )


def _document(name: str) -> dict[str, Any]:
    text = (
        '<?xml version="1.0"?><definitions id="d" targetNamespace="http://example.org" '
        'xmlns="http://www.omg.org/spec/BPMN/20100524/MODEL">'
        f'<process id="p" name="{name}" isExecutable="false">'
        '<startEvent id="a"/><endEvent id="b"/>'
        '<sequenceFlow id="f" sourceRef="a" targetRef="b"/></process></definitions>'
    )
    return {"format": "bpmn20", "document": text.encode()}


def _workflow_named(name: str) -> dict[str, Any]:
    steps = [dict(step) for step in STEPS]
    steps[1]["label"] = name
    return _workflow(steps)


def _finance(client: SyncMedullaClient, record: str, name: str) -> Any:
    fields = {**ACCOUNT, "recordSource": f'"{name}"'}
    put = {
        "kind": "Account",
        "schema_version": "finance-v1",
        "record": {"record_id": record, "tenant": TEST_TENANT, "fields": fields},
        "expected_head": None,
    }
    call = client._client._send("FinanceRecordPut", put, "__commons__")
    return asyncio.run_coroutine_threadsafe(call, client._loop).result(timeout=60)


Write = Callable[[SyncMedullaClient, str, str], Any]
WAYS: dict[str, tuple[Write, str]] = {
    "import": (
        lambda c, key, name: c.graph.process_model_import(
            _workflow_named(name), key, 0
        ),
        "WORKFLOW_VERSION_CONFLICT",
    ),
    "document": (
        lambda c, key, name: c.graph.process_document_import(_document(name), key, 0),
        "WORKFLOW_VERSION_CONFLICT",
    ),
    "finance": (_finance, "RECORD_HEAD_CONFLICT"),
}


def _attempt(write: Write, client: SyncMedullaClient, key: str, name: str) -> str:
    try:
        write(client, key, name)
    except EngineResponseError as error:
        return str(error)
    return ""


def _rows(client: SyncMedullaClient) -> dict[str, dict[str, Any]]:
    """Every stored row; the tenant stamp of the store is not in the memory image."""
    return {
        node: {key: value for key, value in row.items() if key != "tenant"}
        for node, row in client.nodes.list()
    }


def test_one_of_several_competing_writers_wins(tmp_path: Path) -> None:
    with _engine(tmp_path) as socket_path:
        first = _connect(socket_path, bootstrap_context())
        first.consensus.bootstrap_system_identity(
            agent_id=TEST_AGENT_ID,
            signer_id=TEST_AGENT_ID,
            signer_key=TEST_SIGNER_KEY,
        )
        first.close()
        clients = [_connect(socket_path) for _ in range(WRITERS)]
        with ThreadPoolExecutor(WRITERS) as pool:
            for way, (write, conflict) in WAYS.items():
                for turn in range(ROUNDS):
                    calls = [
                        pool.submit(
                            _attempt, write, client, f"{way}-{turn}", f"writer-{n}"
                        )
                        for n, client in enumerate(clients)
                    ]
                    refused = [error for call in calls if (error := call.result())]
                    assert len(refused) == WRITERS - 1, (way, turn, refused)
                    assert all(conflict in error for error in refused), (way, refused)
        before = _rows(clients[0])
        for client in clients:
            client.close()

    with _engine(tmp_path) as socket_path:
        client = _connect(socket_path)
        after = _rows(client)
        client.close()
    assert after == before
