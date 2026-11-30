"""Served source roles (MEDULLA-SRC-AUTH-R010.3, R010.6).

`SourceCoverage` passes each source's declared `vg:sourceRole` into selection, so at
equal rank the `live_truth` source wins over a `historical_context` one.
"""

from __future__ import annotations

import os
import uuid
from pathlib import Path
from typing import Any

import msgpack
import pytest
from conftest import register_commons_agents, request_context

from medulla.client import EngineResponseError, SyncMedullaClient

_ROOT = Path(__file__).resolve().parents[2]
CONFLICT = (_ROOT / "tests/fixtures/source_authority/role_conflict.ttl").read_text()
INCIDENT = "https://knuckles-team.github.io/ontology/core#Incident"
GRAPH = "__commons__"
SOURCE = {"Mcp": {"server": "role-test-mcp", "tool": "search"}}


@pytest.fixture(autouse=True)
def _detach_after() -> Any:
    """Detach this module's schema source after each test.

    The source's authority rows live in the shared commons graph; left attached, they
    would rank for the same class in every later coverage test of the run.
    """
    yield
    client = SyncMedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        verified_context=request_context(),
    )
    try:
        client._send(
            "GraphSchema",
            {"op": {"op": "detach", "source_id": "admin:authority-roles"}},
            GRAPH,
            idempotency_key=f"detach-{uuid.uuid4().hex}",
        )
    except EngineResponseError:
        pass  # this test never attached the source
    finally:
        client.close()


def _client() -> Any:
    agent = f"role-{uuid.uuid4().hex[:8]}"
    register_commons_agents(agent)
    return SyncMedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        verified_context=request_context(agent_id=agent),
    )


def _attach(document: str) -> None:
    """Attach the schema source as the System identity: attaching is an admin action."""
    client = SyncMedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        verified_context=request_context(),
    )
    try:
        client._send(
            "GraphSchema",
            {
                "op": {
                    "op": "attach",
                    "source_id": "admin:authority-roles",
                    "ontology_ttl": document,
                }
            },
            GRAPH,
            idempotency_key=f"attach-{uuid.uuid4().hex}",
        )
    finally:
        client.close()


def _coverage(client: Any, **extra: Any) -> dict[str, Any]:
    result = client._send(
        "SourceCoverage", {"classes": [INCIDENT], "hop_budget": 0, **extra}, GRAPH
    )
    if isinstance(result, (bytes, bytearray)):
        result = msgpack.unpackb(result, raw=False)
    return result


@pytest.mark.spec("MEDULLA-SRC-AUTH-R010.3")
def test_live_truth_wins_conflict() -> None:
    owner = _client()
    for name in ("live-incidents-mcp", "history-incidents-mcp"):
        owner._send(
            "RegisterForeignSource",
            {"name": name, "source": SOURCE},
            None,
            idempotency_key=f"register-{name}-{uuid.uuid4().hex}",
        )
    _attach(CONFLICT)
    verdict = next(v for v in _coverage(owner)["verdicts"] if v["class"] == INCIDENT)
    assert verdict["verdict"] == "covered", verdict.get("premises")
    assert verdict["source"] == "live-incidents-mcp"
    assert "history-incidents-mcp" in verdict["alternates"]
    assert any("Role" in premise for premise in verdict["premises"])


@pytest.mark.spec("MEDULLA-SRC-AUTH-R010.3")
def test_unknown_source_role_is_refused_at_attach() -> None:
    with pytest.raises(EngineResponseError) as refused:
        _attach(CONFLICT.replace('"live_truth"', '"primary"'))
    assert "SOURCE_ROLE_UNKNOWN" in str(refused.value)


def _register_pair(owner: Any) -> None:
    for name in ("live-incidents-mcp", "history-incidents-mcp"):
        owner._send(
            "RegisterForeignSource",
            {"name": name, "source": SOURCE},
            None,
            idempotency_key=f"register-{name}-{uuid.uuid4().hex}",
        )


def _incident(reply: dict[str, Any]) -> dict[str, Any]:
    return next(v for v in reply["verdicts"] if v["class"] == INCIDENT)


@pytest.mark.spec("MEDULLA-SRC-AUTH-R010.6")
def test_role_conflict_audit_names_both_sources_and_roles() -> None:
    owner = _client()
    _register_pair(owner)
    _attach(CONFLICT)
    reply = _coverage(owner)
    # The displaced source is not a `not_used` entry: the winner's evidence names it
    # once.
    [used] = reply["audit"]["used"]
    assert used["source"] == "live-incidents-mcp"
    assert used["role"] == "live_truth"
    verdict = _incident(reply)
    assert any(
        "history-incidents-mcp" in premise
        and "LiveTruth" in premise
        and "HistoricalContext" in premise
        for premise in verdict["premises"]
    ), verdict["premises"]
    assert "history-incidents-mcp" in verdict["alternates"]


@pytest.mark.spec("MEDULLA-SRC-AUTH-R010.6")
def test_inspiration_only_abstains_role_insufficient() -> None:
    owner = _client()
    _register_pair(owner)
    _attach(
        CONFLICT.replace('"live_truth"', '"inspiration"').replace(
            '"historical_context"', '"inspiration"'
        )
    )
    reply = _coverage(owner, needs_current_state=True)
    verdict = _incident(reply)
    assert verdict["verdict"] == "abstained", verdict.get("premises")
    assert verdict["reason"] == "role_insufficient", verdict.get("premises")
    assert verdict["source"], "the abstention names a source"
    assert any(
        entry["reason"] == "role_insufficient" for entry in reply["audit"]["not_used"]
    ), reply["audit"]


@pytest.mark.spec("MEDULLA-SRC-AUTH-R010.6")
def test_other_principal_sees_no_role_verdict() -> None:
    owner = _client()
    other = _client()
    _register_pair(owner)
    _attach(CONFLICT)
    reply = _coverage(other)
    assert _incident(reply)["verdict"] != "covered"
    assert not reply["audit"]["used"]
