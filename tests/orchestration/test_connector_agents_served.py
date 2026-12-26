"""The agents that come with connectors take the steps of plans and workflows.

A connector brings its agents as templates. A question that names no connector finds the
right one among all of them, a workflow is registered with it, and its step is started.
With ``MEDULLA_TEST_PACKS`` the questions of ``agents.json`` of that folder, a list of
``{"text", "connector"}``, are asked over the real packs.
"""

from __future__ import annotations

import json
import sys
import time
import uuid
from collections.abc import Iterator
from dataclasses import dataclass
from pathlib import Path
from typing import Any

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "typed_packs"))
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "decide"))
sys.path.insert(0, str(Path(__file__).resolve().parent))

import pytest
from _decision_resident_fixture import publish, schema_body
from conftest import TEST_AGENT_ID, TEST_SIGNER_KEY, TEST_TENANT, request_context
from fleet_support import (
    PACKS,
    SECRET,
    Pack,
    _prompt,
    _tool,
    loaded,
    pack_graph,
    small_fleet,
    the_fleet,
)
from test_agent_plan_served import _refused, _submit
from test_task_plan_served import _persist_and_read

from medulla.client import EngineResponseError, SyncMedullaClient
from medulla.decision_client import (
    agent_plan_request,
    plan_proposal,
    verify_task_plan_receipt,
    workflow_plan_request,
)

GRAPH = "__commons__"
SHUT = "fleet-shut"
IDENTITY = {
    "workflow_id": "wf-connector-agents",
    "version": "1.0.0",
    "content_digest": "sha256:" + "c" * 64,
}
QUESTIONS = [
    {"text": "Which invoices are on the list?", "connector": "fleet-books"},
]


@dataclass
class Library:
    client: Any
    schema: dict[str, Any]
    socket_path: str
    asker: str = TEST_AGENT_ID
    role: str = ""

    def template(self, template_id: str) -> dict[str, Any]:
        op = {"op": "current", "tenant_id": TEST_TENANT, "template_id": template_id}
        return self.client._send("AgentTemplate", {"op": op}, GRAPH)

    def pin(self, template_id: str) -> dict[str, str]:
        entry = self.template(template_id)
        return {
            "agent_id": template_id,
            "version": entry["version"],
            "definition_digest": entry["definition_digest"],
        }

    def ask(self, text: str) -> tuple[dict[str, Any], dict[str, Any]]:
        query = {"output_task_id": "a", "parts": [{"id": "a", "text": text}]}
        asked = agent_plan_request(TEST_TENANT, "part", query, self.schema)
        return asked, self.decide(asked)

    def decide(self, asked: dict[str, Any]) -> dict[str, Any]:
        return self.client._send("Decide", {"request": asked})["records"][0]

    def register(self, agent: dict[str, str]) -> dict[str, Any]:
        step = {"step_id": "a", "prompt": "Look.", "agent": agent}
        registration = {
            "identity": IDENTITY,
            "owner_scope": "",
            "lifecycle": "active",
            "steps": [step],
        }
        op = {"op": "register", "registration": registration}
        return self.client._send("WorkflowRegistry", {"op": op}, GRAPH)


def _fleet() -> tuple[list[Pack], list[dict[str, str]]]:
    if PACKS:
        questions = json.loads((Path(PACKS) / "agents.json").read_text())
        return the_fleet().packs, questions
    blocked = _prompt(SHUT, "porter", {"kind": "worker", "tools": ["absent"]})
    shut = Pack(SHUT, (_tool(SHUT, "open_the_gate"), blocked))
    return [*small_fleet().packs, shut], QUESTIONS


def _agent_of(
    asked: dict[str, Any], record: dict[str, Any], asker: str = TEST_AGENT_ID
) -> dict[str, str]:
    """The agent that the plan of one step names."""
    plan = verify_task_plan_receipt(record, asked, expected_principal=asker)
    return plan["tasks"][0]["agent"]


@pytest.fixture(scope="module")
def questions() -> list[dict[str, str]]:
    return _fleet()[1]


@pytest.fixture(scope="module")
def library(tmp_path_factory: pytest.TempPathFactory) -> Iterator[Library]:
    with loaded(tmp_path_factory.mktemp("agents"), _fleet()[0]) as found:
        client = SyncMedullaClient.connect(
            socket_path=found.socket_path,
            auth_secret=SECRET,
            graph_name=GRAPH,
            verified_context=request_context(),
        )
        try:
            schema = publish(
                client, "agent-plan-schema", "feature_schema", schema_body()
            )
            yield Library(client, schema, found.socket_path)
        finally:
            client.close()


# spec: MEDULLA-DECISION-ENGINE-R134.111.33
def test_a_question_finds_the_agent_of_the_right_connector_among_all(
    library: Library, questions: list[dict[str, str]]
) -> None:
    wrong, seconds = {}, []
    for question in questions:
        started = time.monotonic()
        asked, record = library.ask(question["text"])
        seconds.append(time.monotonic() - started)
        if record.get("answer") is None:
            wrong[question["text"]] = record["outcome"]["reasons"]
            continue
        given = _agent_of(asked, record)
        if given["agent_id"].split("/")[0] != question["connector"]:
            wrong[question["text"]] = record["answer"]
        assert given == library.pin(given["agent_id"])
    assert questions and not wrong, wrong
    assert max(seconds) < 5.0 and min(seconds) < 1.0, seconds
    print("seconds", seconds)


# spec: MEDULLA-DECISION-ENGINE-R134.111.33
def test_a_workflow_is_registered_and_started_with_the_agent_of_a_connector(
    library: Library, questions: list[dict[str, str]]
) -> None:
    client, pin = library.client, _agent_of(*library.ask(questions[0]["text"]))
    assert library.register(pin)["steps"][0]["agent"] == pin
    asked = workflow_plan_request(
        TEST_TENANT, "connector", GRAPH, IDENTITY, library.schema
    )
    plan = verify_task_plan_receipt(
        library.decide(asked), asked, expected_principal=TEST_AGENT_ID
    )
    assert plan["tasks"][0]["agent"] == pin
    run_id, _ = _persist_and_read(client, plan_proposal(plan), plan)
    start = {
        "run_id": run_id,
        "plan_digest": plan["plan_digest"],
        "task_id": "a",
        "agent": pin,
    }
    assert _submit(client, "connector-start", start)["work_item_id"]
    changed = {**pin, "version": "entry-of-before"}
    _refused("AGENT_DIGEST_CHANGED", library.register, changed)
    other = {**start, "agent": changed}
    _refused("PLAN_STEP_UNKNOWN", _submit, client, "connector-other", other)


# spec: MEDULLA-DECISION-ENGINE-R134.111.33
@pytest.mark.skipif(bool(PACKS), reason="the pack with the blocked agent is made here")
def test_a_blocked_agent_of_a_connector_is_never_offered(library: Library) -> None:
    porter = f"{SHUT}/porter"
    assert library.template(porter)["blocked"] == "no_tool"
    record = library.ask("porter of the shut fleet")[1]
    assert record.get("answer") is None or porter not in str(record["answer"])
    told = _refused("AGENT_TAKES_NO_NEW_WORK", library.register, library.pin(porter))
    assert porter in told and "no_tool" in told
    gone = {**library.pin(porter), "agent_id": f"{SHUT}/nobody"}
    assert f"{SHUT}/nobody" in _refused("AGENT_UNKNOWN", library.register, gone)


@pytest.fixture
def person(library: Library) -> Iterator[Library]:
    """Somebody who may use the fleet, with a role of their own."""
    name = uuid.uuid4().hex[:8]
    person, role = f"service:{name}", f"suite:{name}"
    rbac = library.client.rbac
    rbac.add_role(role)
    for action in ("Read", "Write"):
        rbac.add_grant(role, {"Graph": GRAPH}, action, "Allow")
    library.client.consensus.register_identity(
        person,
        "Agent",
        [],
        [role],
        signer_id=TEST_AGENT_ID,
        signer_key=TEST_SIGNER_KEY,
    )
    client = SyncMedullaClient.connect(
        socket_path=library.socket_path,
        auth_secret=SECRET,
        graph_name=GRAPH,
        verified_context=request_context(agent_id=person),
    )
    try:
        yield Library(client, library.schema, library.socket_path, person, role)
    finally:
        client.close()


def _deny(library: Library, person: Library, connector: str) -> None:
    """From now on ``person`` may not read the pack of ``connector``."""
    graph = {"Graph": pack_graph(connector)}
    library.client.rbac.add_grant(person.role, graph, "Read", "Deny")


def _planned(library: Library, text: str) -> dict[str, Any]:
    """The start of the one step of a live plan that ``text`` asks for."""
    asked, record = library.ask(text)
    plan = verify_task_plan_receipt(record, asked, expected_principal=library.asker)
    run_id, _ = _persist_and_read(
        library.client, plan_proposal(plan), plan, agent=library.asker
    )
    step = {"task_id": "a", "agent": plan["tasks"][0]["agent"]}
    return {"run_id": run_id, "plan_digest": plan["plan_digest"], **step}


# spec: MEDULLA-DECISION-ENGINE-R134.111.33
def test_who_may_not_read_a_pack_has_none_of_its_agents(
    library: Library, person: Library, questions: list[dict[str, str]]
) -> None:
    text, shut = questions[0]["text"], questions[0]["connector"]
    pin = _agent_of(*library.ask(text))
    assert pin["agent_id"].startswith(f"{shut}/")
    # The person has the agent, and plans with it, until the rule is made.
    started, waiting = _planned(person, text), _planned(person, text)
    assert started["agent"] == waiting["agent"] == pin
    assert _submit(person.client, "before", started, person.asker)["work_item_id"]
    _deny(library, person, shut)

    asked, record = person.ask(text)
    assert pin["agent_id"] not in json.dumps(record), record
    if record.get("answer") is not None:
        other = _agent_of(asked, record, person.asker)
        assert not other["agent_id"].startswith(f"{shut}/")
    _refused("AGENT_UNKNOWN", _submit, person.client, "after", waiting, person.asker)
    # Naming it is answered as for an agent that nobody published.
    told = _refused("AGENT_UNKNOWN", person.register, pin)
    nobody = {**pin, "agent_id": f"{shut}/nobody"}
    unknown = _refused("AGENT_UNKNOWN", person.register, nobody)
    assert told.replace(pin["agent_id"], nobody["agent_id"]) == unknown
    # Nobody else loses it.
    assert _agent_of(*library.ask(text)) == pin


# spec: MEDULLA-FEDERATED-QUERY-R768
def test_a_denied_pack_is_answered_as_one_that_is_not_there(
    library: Library, person: Library, questions: list[dict[str, str]]
) -> None:
    shut = questions[0]["connector"]
    _deny(library, person, shut)

    def revision(client: Any, connector: str) -> Any:
        resource = f"projection:{pack_graph(connector)}"
        return client.await_watermark(resource, 0, deadline_ms=0)

    def needs(client: Any, connector: str) -> Any:
        ask = "ASK { ?s ?p ?o }"
        return client.rdf.sparql(ask, requires_packs=[connector])

    for door in (revision, needs):
        assert door(library.client, shut) is not None
        told = []
        for connector in (shut, "nobody"):
            with pytest.raises(EngineResponseError) as refused:
                door(person.client, connector)
            name = str(refused.value).replace(pack_graph(connector), "GRAPH")
            told.append(name.replace(connector, "CONNECTOR"))
        assert told[0] == told[1], told
