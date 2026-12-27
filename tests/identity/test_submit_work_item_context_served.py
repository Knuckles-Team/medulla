"""The served SubmitWorkItem binds its command context to the request graph
(MEDULLA-IDENTITY-R763.1)."""

from __future__ import annotations

import hashlib
import os
import time
import uuid

import pytest
from conftest import (
    TEST_AGENT_ID,
    TEST_AUDIENCE,
    TEST_POLICY_VERSION,
    TEST_TENANT,
    register_commons_agents,
    request_context,
)

from medulla.client import EngineResponseError, SyncMedullaClient


def _item(graph: str) -> dict:
    key = uuid.uuid4().hex
    now_ms = int(time.time() * 1000)
    return {
        "schema_version": "1",
        "context": {
            "schema_version": "2",
            "request_id": uuid.uuid4().hex,
            "subject_id": TEST_AGENT_ID,
            "tenant_id": TEST_TENANT,
            "agent_id": TEST_AGENT_ID,
            "scopes": [],
            "audience": TEST_AUDIENCE,
            "authentication_method": "local_process",
            "policy_version": TEST_POLICY_VERSION,
            "graph": graph,
            "placement_epoch": None,
            "trace_id": uuid.uuid4().hex,
            "issued_at_ms": now_ms,
            "expires_at_ms": now_ms + 60_000,
        },
        "work_item_id": f"workitem:{key}",
        "idempotency_key": key,
        "command_digest": hashlib.sha256(key.encode()).hexdigest(),
        "kind": "failure_cluster",
        "priority": 0,
        "depends_on": [],
        "input_ref": "input:1",
        "policy_digest": "policy:1",
        "catalog_digest": "catalog:1",
        "model_digest": "model:1",
        "max_attempts": 1,
        "deadline_unix": None,
        "metadata": {},
        "provenance_refs": [],
        "max_tenant_in_flight": 8,
    }


# spec: MEDULLA-IDENTITY-R763.1
@pytest.mark.spec("MEDULLA-IDENTITY-R763.1")
def test_context_graph_other_than_the_request_graph_refuses_invalid_argument(
    clean_graph,
) -> None:
    with pytest.raises(EngineResponseError) as refused:
        clean_graph._send("SubmitWorkItem", {"request": _item("another-graph")})
    assert refused.value.code == "INVALID_ARGUMENT"
    assert "context graph does not match request graph" in str(refused.value)


# spec: MEDULLA-IDENTITY-R945
@pytest.mark.spec("MEDULLA-IDENTITY-R945")
def test_a_context_repeats_the_scopes_of_its_token_and_gains_no_right() -> None:
    """A person whose token holds `kg:admin` starts work without being an administrator."""
    person = f"usr:repeats-{uuid.uuid4().hex}"
    register_commons_agents(person)

    def submit(held: list[str], named: list[str]) -> None:
        with SyncMedullaClient.connect(
            socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
            graph_name="__commons__",
            verified_context=request_context(agent_id=person, scopes=held),
        ) as client:
            item = _item("__commons__")
            item["context"] |= {
                "subject_id": person,
                "agent_id": person,
                "scopes": named,
            }
            client._send("SubmitWorkItem", {"request": item}, "__commons__")
            with pytest.raises(EngineResponseError, match="ADMIN_RIGHT_MISSING"):
                client._send("RbacAdmin", {"op": "List"}, "__commons__")

    held = ["kg:read", "kg:write", "kg:admin", "work:submit"]
    submit(held, held)
    for narrower in (["*"], ["kg:write", "work:submit"]):
        with pytest.raises(EngineResponseError, match="carrier bounds"):
            submit(narrower, ["kg:admin"])
