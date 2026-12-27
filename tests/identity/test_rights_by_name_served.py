"""A right to decide, approve or delegate is asked by its own name.

The aggregate scopes hold what the registry gives them and nothing else. Every refusal
names the missing right, so a caller knows what to ask for.
"""

from __future__ import annotations

import os
import time
import uuid
from collections.abc import Iterator

import pytest
from _decision_resident_fixture import publication
from _run_delegation import record_for
from conftest import (
    TEST_TENANT,
    register_administrators,
    register_commons_agents,
    request_context,
)

from medulla.client import EngineResponseError, SyncMedullaClient
from medulla.decision_stat import feature, feature_schema_body, text_bm25

BY_NAME = "MEDULLA-IDENTITY-R760.36"
SERVICE = "MEDULLA-IDENTITY-R760.37"
GRAPH = "__commons__"

ORDINARY = ["kg:read", "kg:write"]
#: Method, parameters that name nothing real, and the right it asks.
DECIDING: dict[str, tuple[dict[str, object], str]] = {
    "FinanceOrderPromote": (
        {
            "request": {
                "tenant_id": TEST_TENANT,
                "proposal_id": "p",
                "candidate_revision": 1,
                "snapshot_digest": "sha256:0",
                "expected_promoted_revision": None,
                "required_gate_manifest_digest": "sha256:0",
                "manifest_gate_ids": [],
                "gate_receipts": [],
                "approver": None,
                "veto_reason": None,
            }
        },
        "finance:approve-live-order",
    ),
    "AccessRequestDecide": (
        {"product": "p", "principal": "q", "approve": True, "tenant": TEST_TENANT},
        "catalog:access-decide",
    ),
    "RbacElevation": (
        {
            "op": {
                "op": "approve",
                "request": {"elevation_id": "e", "request_digest": "sha256:0"},
            }
        },
        "rbac:approve-elevation",
    ),
    "RetentionCleanupRun": (
        {"request": {"graph": GRAPH, "dry_run": True}},
        "retention:run",
    ),
    "AuditList": ({"chain": "graph"}, "audit:operator"),
}
STATE = ("Ping", "Health", "EngineCapabilities", "IngestWorkerStatus")


class Sessions:
    """Sessions of one person or of several, each with the scopes it names."""

    def __init__(self) -> None:
        self.word = uuid.uuid4().hex
        self.names = {who: f"usr:{who}-{self.word}" for who in ("ann", "bob")}
        register_commons_agents(*self.names.values())
        self.open: list[SyncMedullaClient] = []

    def of(self, who: str, *scopes: str) -> SyncMedullaClient:
        client = SyncMedullaClient.connect(
            socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
            graph_name=GRAPH,
            verified_context=request_context(
                agent_id=self.names[who], scopes=list(scopes)
            ),
        )
        self.open.append(client)
        return client


@pytest.fixture
def sessions() -> Iterator[Sessions]:
    present = Sessions()
    yield present
    for client in present.open:
        client.close()


def refusal(client: SyncMedullaClient, method: str, params: dict[str, object]) -> str:
    try:
        client._send(method, params, GRAPH)
    except EngineResponseError as refused:
        return str(refused)
    return ""


@pytest.mark.spec(BY_NAME)
@pytest.mark.parametrize("method", DECIDING)
def test_a_right_to_decide_needs_its_own_name(sessions: Sessions, method: str) -> None:
    params, right = DECIDING[method]
    missing = f"required scope '{right}'"
    assert missing in refusal(sessions.of("ann", *ORDINARY), method, params)
    # With the name the gate is open; what the method itself says is another matter.
    assert "required scope" not in refusal(sessions.of("ann", right), method, params)


@pytest.mark.spec(BY_NAME)
def test_an_administrator_holds_every_right_but_the_release_of_an_order(
    sessions: Sessions,
) -> None:
    register_administrators(sessions.names["ann"])
    admin = sessions.of("ann", "kg:admin")
    for method, (params, right) in DECIDING.items():
        said = refusal(admin, method, params)
        assert ("required scope" in said) == (right == "finance:approve-live-order"), (
            method,
            said,
        )


@pytest.mark.spec(BY_NAME)
def test_an_administrator_publishes_what_the_engine_decides_by(
    sessions: Sessions,
) -> None:
    """The feature schema of a plan is published with ``kg:admin`` and the capability."""
    register_administrators(sessions.names["ann"])
    schema = feature_schema_body([feature("text", text_bm25("summary", "query"))])
    params = publication(f"schema-{sessions.word}", "feature_schema", schema)
    assert refusal(sessions.of("ann", "kg:admin"), "AgentComponent", params) == ""
    right = "admin:decision-catalog"
    said = refusal(sessions.of("bob", *ORDINARY), "AgentComponent", params)
    assert f"required scope '{right}'" in said
    # The scope of an administrator without the capability is refused for the capability.
    said = refusal(sessions.of("bob", "kg:admin"), "AgentComponent", params)
    assert "ADMIN_RIGHT_MISSING" in said and right in said


@pytest.mark.spec(BY_NAME)
def test_the_name_of_the_right_alone_releases_no_order(sessions: Sessions) -> None:
    params, right = DECIDING["FinanceOrderPromote"]
    assert refusal(sessions.of("ann", right), "FinanceOrderPromote", params)


@pytest.mark.spec(SERVICE)
def test_the_state_is_read_without_the_right_to_interfere(sessions: Sessions) -> None:
    register_administrators(sessions.names["ann"])
    for right in ("service:read", "service:control", "kg:admin"):
        reader = sessions.of("ann", right)
        for method in STATE:
            assert not refusal(reader, method, {}), (right, method)
    ordinary = sessions.of("bob", *ORDINARY)
    for method in STATE:
        assert "required scope 'service:read'" in refusal(ordinary, method, {})
    cancel = ("CancelRequest", {"target_req_id": 1})
    watcher = sessions.of("bob", "service:read")
    assert "required scope 'request:cancel'" in refusal(watcher, *cancel)
    assert not refusal(ordinary, *cancel)
    assert "required scope" in refusal(sessions.of("bob", "kg:read"), *cancel)


@pytest.mark.spec(SERVICE)
def test_a_reader_registers_no_worker_and_runs_no_function(sessions: Sessions) -> None:
    reader = sessions.of("ann", "kg:read")
    for method, params, right in (
        ("RunUdf", {"id": "none", "input": b"\x90"}, "udf:exec"),
    ):
        assert f"required scope '{right}'" in refusal(reader, method, params)
    # A query of the same reader is no such call.
    assert not refusal(reader, "Uql", {"text": "MATCH (:Nothing)"})


@pytest.mark.spec(SERVICE)
def test_a_person_reads_the_delegations_made_for_them_only(sessions: Sessions) -> None:
    # The identity store knows the person: it takes over nobody registered elsewhere.
    cat = sessions.names["cat"] = f"usr:cat-{sessions.word}"
    name = f"dlg-{sessions.word}"
    record = {
        "tenant": TEST_TENANT,
        "principal": cat,
        "tool": "",
        "kind": "agent_run",
        "run_id": "run",
        "agent": "agent",
        "operations": ["node:read"],
        "expires_at": int(time.time() * 1000) + 600_000,
    }
    record_for(cat, name, record)
    hers, bob = (sessions.of(who, *ORDINARY) for who in ("cat", "bob"))
    asked = ("GetDelegationRecord", {"work_item_id": name})
    assert not refusal(hers, *asked)
    foreign = refusal(bob, *asked)
    absent = refusal(bob, "GetDelegationRecord", {"work_item_id": "none"})
    assert foreign == absent and "DELEGATION_UNKNOWN" in foreign
    assert not refusal(sessions.of("bob", "identity:read"), *asked)
