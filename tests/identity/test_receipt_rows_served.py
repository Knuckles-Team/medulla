"""A receipt of a finished work item names no owner, so only the engine's own
identity reads its row (MEDULLA-IDENTITY-R763.2)."""

from __future__ import annotations

import time
import uuid
from typing import Any

import msgpack
import pytest
from conftest import (
    TEST_AGENT_ID,
    TEST_SIGNER_KEY,
    TEST_TENANT,
    request_context,
)
from decide.test_run_work_item_served import authenticated_plan_session
from decide.test_runtime_quota_served import _claim, _extension, _submit

from medulla.client import SyncMedullaClient, WorkItemClient

from ._write_paths import send


pytestmark = [pytest.mark.no_engine]


@pytest.fixture
def system(tmp_path):
    yield from authenticated_plan_session(tmp_path)


def _reader(system: SyncMedullaClient, person: str) -> SyncMedullaClient:
    """A person who reads and writes the commons."""
    system.rbac.add_role("commons-access")
    for action in ("Read", "Write"):
        system.rbac.add_grant("commons-access", {"Graph": "__commons__"}, action)
    system.consensus.register_identity(
        person,
        "Agent",
        [],
        ["commons-access"],
        signer_id=TEST_AGENT_ID,
        signer_key=TEST_SIGNER_KEY,
    )
    return system.connect_as(verified_context=request_context(agent_id=person))


def _with_tool_call(extension: dict[str, Any], node_id: str) -> dict[str, Any]:
    """Add a tool call receipt, and let each receipt name its own class."""
    outcome = extension["receipt_nodes"][1]
    row = msgpack.unpackb(outcome["properties_msgpack"], raw=False)
    payload_ref = f"cas:receipt:{node_id}"
    call = {**row, "node_id": node_id, "kind": "tool_call", "payload_ref": payload_ref}
    pack = WorkItemClient.receipt_properties
    extension["receipt_nodes"][1] = {
        **outcome,
        "properties_msgpack": pack({**row, "node_type": "OutcomeEvaluation"}),
    }
    extension["receipt_nodes"].append(
        {
            **outcome,
            "node_id": node_id,
            "kind": "tool_call",
            "payload_ref": payload_ref,
            "properties_msgpack": pack({**call, "node_type": "ToolCall"}),
        }
    )
    extension["outcome_bundle"]["tool_call_refs"] = [node_id]
    return extension


def _labelled(client: SyncMedullaClient, label: str) -> set[str]:
    rows = send(
        client, "GetNodesByLabel", {"label": label, "after": None, "limit": 1000}
    )
    return {node_id for node_id, _ in rows}


@pytest.mark.spec("MEDULLA-IDENTITY-R763.2")
def test_a_receipt_without_an_owner_is_closed_to_a_second_person(system) -> None:
    stem = uuid.uuid4().hex
    person = f"usr:receipts-{stem}"
    second = _reader(system, person)
    try:
        run, item, call = f"run-{stem}", f"workitem:receipts:{stem}", f"toolcall:{stem}"
        now_ms = int(time.time() * 1000)
        _submit(system, item, run, now_ms)
        claim = _claim(system, item, now_ms + 1)
        fence = claim["fencing_token"]
        extension = _extension(system, item, run, f"trace:{run}", fence)
        committed = system.work_items.commit_result(
            tenant=TEST_TENANT,
            work_item_id=item,
            worker_id=TEST_AGENT_ID,
            lease_epoch=claim["lease_epoch"],
            fencing_token=fence,
            idempotency_key=f"commit-{item}",
            outcome="succeeded",
            result_ref=f"cas:result:{run}",
            outcome_extension=_with_tool_call(extension, call),
            now_ms=int(time.time() * 1000),
        )
        assert committed["outcome"] == "succeeded", committed

        # The second person reads this graph, so an empty answer is the row rule.
        own = f"note:{stem}"
        second.nodes.add(own, {"type": f"Own_{stem}"})
        assert _labelled(second, f"Own_{stem}") == {own}
        for label, node in (
            ("RunTrace", f"trace:{run}"),
            ("ToolCall", call),
            ("OutcomeEvaluation", f"outcome:{run}"),
        ):
            assert node in _labelled(system, label), label
            assert node not in _labelled(second, label), label
    finally:
        second.close()
