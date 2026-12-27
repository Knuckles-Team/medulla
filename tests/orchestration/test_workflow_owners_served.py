"""MEDULLA-DECISION-ENGINE-R166.10 served proof: a registered workflow is of one
person or of the tenant, asked and started by two persons of one tenant."""

from __future__ import annotations

import asyncio
import sys
import uuid
from collections.abc import Iterator, Mapping
from pathlib import Path
from typing import Any

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "typed_packs"))
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "decide"))

import pytest
import test_catalog_assets_served as library
from _decision_resident_fixture import publish, schema_body
from conftest import TEST_TENANT, register_commons_agents, request_context

from medulla.client import EngineResponseError, SyncMedullaClient
from medulla.decision_client import workflow_plan_request, workflow_question_request
from tests._sparql_solutions import solution_values

pytestmark = pytest.mark.spec("MEDULLA-DECISION-ENGINE-R166.10")
GRAPH = "__commons__"


@pytest.fixture
def people(start_medulla_server: object) -> Iterator[list[SyncMedullaClient]]:
    """Two persons without administrator rights, and the process."""
    names = [f"usr:{who}-{uuid.uuid4().hex[:8]}" for who in ("first", "second")]
    register_commons_agents(*names)
    contexts = [request_context(agent_id=name) for name in names] + [request_context()]
    clients = [SyncMedullaClient.connect(verified_context=item) for item in contexts]
    yield clients
    for client in clients:
        client.close()


def _send(client: SyncMedullaClient, method: str, params: Mapping[str, object]) -> Any:
    call = client._client._send(method, dict(params), GRAPH)
    return asyncio.run_coroutine_threadsafe(call, client._loop).result(timeout=60)


def _register(client: SyncMedullaClient, name: str, **fields: object) -> dict[str, Any]:
    registration = {
        "identity": {"workflow_id": name, "version": "1"},
        "owner_scope": "",
        "lifecycle": "active",
        **fields,
    }
    op = {"op": "register", "registration": registration}
    return _send(client, "WorkflowRegistry", {"op": op})


def _read(client: SyncMedullaClient, stored: dict[str, Any]) -> dict[str, Any]:
    op = {"op": "read", "identity": stored["identity"]}
    return _send(client, "WorkflowRegistry", {"op": op})


def _listed(client: SyncMedullaClient) -> str:
    return str(client.nodes.list_by_label("WorkflowRegistration"))


def _refusal(call: Any, *args: object, **fields: object) -> str:
    with pytest.raises(EngineResponseError) as refused:
        call(*args, **fields)
    return str(refused.value)


def test_a_workflow_of_a_person_is_of_nobody_else(
    people: list[SyncMedullaClient],
) -> None:
    first, second, _ = people
    name, secret = f"pay-{uuid.uuid4().hex[:8]}", f"secret{uuid.uuid4().hex[:8]}"
    steps = [{"step_id": secret, "duration_ms": 5}]
    content = {"summary": f"Pay {secret}", "steps": steps}
    mine = _register(first, name, **content)
    assert (mine["owner"], _read(first, mine)) == ("mine", mine)
    assert secret in _listed(first)

    # The other person finds it by no way.
    unknown = {**mine, "identity": {**mine["identity"], "workflow_id": "none"}}
    absent = _refusal(_read, second, unknown).replace("none", name)
    assert _refusal(_read, second, mine) == absent
    of = {"kind": "workflow", "identity": mine["identity"]}
    timetable = {"op": {"op": "timetable", "of": of, "places": 1}}
    assert _send(first, "WorkflowRegistry", timetable)["timetable"]["total"] == 5
    assert "WORKFLOW_IDENTITY_UNKNOWN" in _refusal(
        _send, second, "WorkflowRegistry", timetable
    )
    assert mine["owner_ref"] not in _listed(second) and name not in _listed(second)
    everything = second.rdf.sparql("SELECT ?s ?p ?o WHERE { ?s ?p ?o }")
    assert secret not in str(solution_values(everything))

    # What it withdraws is what it never registered, whatever the first person has.
    gone = {**content, "lifecycle": "withdrawn"}
    assert _refusal(_register, second, name, **gone) == _refusal(
        _register, second, f"other-{name}", **gone
    )
    for fields in ({"owner": "tenant"}, {"owner_ref": mine["owner_ref"]}):
        refused = _refusal(_register, second, name, **gone, **fields)
        assert "WORKFLOW_UNAUTHORIZED" in refused and secret not in refused
    # The same names are free for it, with a content of its own.
    theirs = _register(second, name, summary="Something else")
    assert theirs["identity"] != mine["identity"]
    assert _register(second, name, summary="Something else", lifecycle="withdrawn")
    assert _read(first, mine) == mine

    # A version keeps its content.
    refused = _refusal(_register, first, name, summary="Changed")
    assert "WORKFLOW_DIGEST_INVALID" in refused and "new version" in refused
    wrong = {**mine["identity"], "version": "2"}
    assert "WORKFLOW_DIGEST_INVALID" in _refusal(
        _register, first, name, **content, identity=wrong
    )
    assert _register(first, name, **content, lifecycle="withdrawn")["lifecycle"] == (
        "withdrawn"
    )


def test_a_workflow_of_the_tenant_is_read_by_all_and_changed_by_the_process(
    people: list[SyncMedullaClient],
) -> None:
    first, second, process = people
    name = f"common-{uuid.uuid4().hex[:8]}"
    common = _register(process, name, summary="How we pay")
    assert common["owner"] == "tenant"
    assert _register(process, name, summary="How we pay") == common
    for person in (first, second):
        assert _read(person, common) == common
        assert name in _listed(person)
        for fields in ({}, {"lifecycle": "withdrawn"}):
            refused = _refusal(
                _register, person, name, summary="How we pay", owner="tenant", **fields
            )
            assert "WORKFLOW_UNAUTHORIZED" in refused
        with pytest.raises(EngineResponseError):
            person.nodes.add(
                person.nodes.list_by_label("WorkflowRegistration")[0][0],
                {"type": "WorkflowRegistration", "lifecycle": "withdrawn"},
            )
    assert _read(first, common)["lifecycle"] == "active"


def test_a_question_and_a_start_find_what_the_person_may_read(
    people: list[SyncMedullaClient], monkeypatch: pytest.MonkeyPatch
) -> None:
    first, second, process = people
    monkeypatch.setattr(library, "_PIN_DIGESTS", {})
    mark = uuid.uuid4().hex[:8]
    pin = publish(process, f"owners-{mark}", "feature_schema", schema_body())
    entry = library._publish_agent(process, GRAPH, f"agent:owners-{mark}", 0, "1.0.0")
    while "definition_digest" not in entry:
        entry = entry["entry"]
    agent = {key: entry[key] for key in ("agent_id", "version", "definition_digest")}
    step = {"step_id": "a", "prompt": "Do it.", "agent": agent}

    def decided(client: SyncMedullaClient, asked: dict[str, Any]) -> str:
        try:
            return str(_send(client, "Decide", {"request": asked})["records"][0])
        except EngineResponseError as refused:
            return str(refused)

    def asks(client: SyncMedullaClient, text: str) -> str:
        return decided(
            client, workflow_question_request(TEST_TENANT, mark, GRAPH, text, pin)
        )

    def starts(client: SyncMedullaClient, stored: dict[str, Any]) -> str:
        named = stored["identity"]
        return decided(
            client, workflow_plan_request(TEST_TENANT, mark, GRAPH, named, pin)
        )

    question = f"Who feeds the walrus{mark}?"
    mine = _register(first, f"mine-{mark}", steps=[step], questions=[question])
    ours = _register(
        process, f"ours-{mark}", steps=[step], questions=[f"Who sweeps the ice{mark}?"]
    )
    assert f"mine-{mark}" in asks(first, question)
    assert "'total_tasks': 1" in starts(first, mine)
    refused = asks(second, question)
    assert "NO_WORKFLOW_FOR_QUESTION" in refused and f"mine-{mark}" not in refused
    assert "WORKFLOW_IDENTITY_UNKNOWN" in starts(second, mine)
    for person in (first, second):
        assert f"ours-{mark}" in asks(person, f"Who sweeps the ice{mark}?")
        assert "'total_tasks': 1" in starts(person, ours)
