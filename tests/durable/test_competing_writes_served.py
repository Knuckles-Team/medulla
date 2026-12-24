"""MEDULLA-DURABLE-KERNEL-R948 served proof: of several writers that start from
one stored state one wins, the others are refused, and no refused write is stored."""

from __future__ import annotations

import asyncio
import contextlib
import json
import threading
import time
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
    register_commons_agents,
    request_context,
)

from medulla.client import EngineResponseError, SyncMedullaClient
from medulla.decision_client import participant_wire, put_participant_op
from tests.decide.test_process_plan_served import STEPS, _workflow
from tests.identity.test_share_restart_served import AUTH_SECRET, _engine
from tests.identity.test_shared_records_served import ACCOUNT

pytestmark = pytest.mark.spec("MEDULLA-DURABLE-KERNEL-R948")
WRITERS = 6
ROUNDS = 5
DIMENSION = "dimension-competing"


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


def _send(client: SyncMedullaClient, method: str, params: dict[str, Any]) -> Any:
    call = client._client._send(method, params, "__commons__")
    return asyncio.run_coroutine_threadsafe(call, client._loop).result(timeout=60)


def _finance(client: SyncMedullaClient, record: str, name: str) -> Any:
    fields = {**ACCOUNT, "recordSource": f'"{name}"'}
    put = {
        "kind": "Account",
        "schema_version": "finance-v1",
        "record": {"record_id": record, "tenant": TEST_TENANT, "fields": fields},
        "expected_head": None,
    }
    return _send(client, "FinanceRecordPut", put)


def _create_edit(client: SyncMedullaClient, edit: str, name: str) -> Any:
    op = {"op": "create", "edit_id": edit, "dimension_iri": DIMENSION, "round": 1}
    return _send(client, "HarnessEdit", {"op": op})


def _ship_edit(client: SyncMedullaClient, edit: str, name: str) -> Any:
    """Ship the edit the way before created."""
    created = edit.replace("ship", "create")
    op = {"op": "transition", "edit_id": created, "event": "ship"}
    return _send(client, "HarnessEdit", {"op": op})


def _participant(client: SyncMedullaClient, slug: str, name: str, *acts: str) -> Any:
    wire = participant_wire(
        participant_id=slug,
        workspace="competing",
        kind="person",
        display_name=name,
        represents=f"urn:person:{slug}",
        acts_as=acts,
    )
    return _send(client, "Participant", {"op": put_participant_op(wire)})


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
    "create": (_create_edit, "HARNESS_EDIT_EXISTS"),
    "ship": (_ship_edit, "TRANSITION_REFUSED"),
}


def _bootstrap(socket_path: str) -> None:
    first = _connect(socket_path, bootstrap_context())
    first.consensus.bootstrap_system_identity(
        agent_id=TEST_AGENT_ID,
        signer_id=TEST_AGENT_ID,
        signer_key=TEST_SIGNER_KEY,
    )
    first.close()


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
        _bootstrap(socket_path)
        clients = [_connect(socket_path) for _ in range(WRITERS)]
        clients[0].nodes.add(DIMENSION, {"type": "HarnessDimension"})
        with ThreadPoolExecutor(WRITERS) as pool:
            for way, (write, conflict) in WAYS.items():
                for turn in range(ROUNDS):
                    calls = [
                        pool.submit(
                            _attempt, write, client, f"{way}_{turn}", f"writer-{n}"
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


@pytest.mark.spec("MEDULLA-DECISION-ENGINE-R617.10")
def test_who_is_taken_off_a_participant_does_not_write_itself_back(
    tmp_path: Path,
) -> None:
    names = [f"usr:competing-{n}" for n in range(WRITERS)]
    iri = "urn:medulla:participant:competing:"

    def acting(client: SyncMedullaClient, slug: str) -> list[str]:
        row = json.loads(client.nodes.properties(iri + slug)["json"])
        return list(row["acts_as"])

    kept: dict[str, list[str]] = {}
    with _engine(tmp_path) as socket_path:
        _bootstrap(socket_path)
        register_commons_agents(
            *names, socket_path=socket_path, auth_secret=AUTH_SECRET
        )
        system = _connect(socket_path)
        people = [_connect(socket_path, request_context(agent_id=n)) for n in names]
        owner, removed = people[:2]
        with ThreadPoolExecutor(WRITERS) as pool:
            for turn in range(ROUNDS):
                # Of six first registrations of one id, one wins with its own account.
                slug = f"first-{turn}"
                calls = [
                    pool.submit(
                        _attempt,
                        lambda c, key, name: _participant(c, key, name, name),
                        client,
                        slug,
                        name,
                    )
                    for client, name in zip(people, names, strict=True)
                ]
                answers = [call.result() for call in calls]
                assert answers.count("") == 1, answers
                assert all("PARTICIPANT_NOT_VISIBLE" in a for a in answers if a)
                kept[slug] = [names[answers.index("")]]
                assert acting(system, slug) == kept[slug]

                # Who is removed while it keeps on saving stays removed.
                slug = f"removed-{turn}"
                _participant(owner, slug, "start", *names[:2])
                gone = threading.Event()

                def keep_saving(slug: str = slug, gone: threading.Event = gone) -> None:
                    count = 0
                    while not gone.is_set():
                        count += 1
                        with contextlib.suppress(EngineResponseError):
                            _participant(removed, slug, f"n{count}", *names[:2])

                saving = pool.submit(keep_saving)
                time.sleep(0.05)
                _participant(owner, slug, "alone", names[0])
                time.sleep(0.05)
                gone.set()
                saving.result()
                kept[slug] = [names[0]]
                assert acting(system, slug) == kept[slug]
                with pytest.raises(EngineResponseError, match="NOT_VISIBLE"):
                    _participant(removed, slug, "back", *names[:2])
        for client in (system, *people):
            client.close()

    with _engine(tmp_path) as socket_path:
        system = _connect(socket_path)
        assert {slug: acting(system, slug) for slug in kept} == kept
        system.close()
