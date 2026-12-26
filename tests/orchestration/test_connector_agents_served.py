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
from collections.abc import Iterator
from dataclasses import dataclass
from pathlib import Path
from typing import Any

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "typed_packs"))
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "decide"))
sys.path.insert(0, str(Path(__file__).resolve().parent))

import pytest
from _decision_resident_fixture import publish, schema_body
from conftest import TEST_AGENT_ID, TEST_TENANT, request_context
from fleet_support import (
    PACKS,
    SECRET,
    Pack,
    _prompt,
    _tool,
    loaded,
    small_fleet,
    the_fleet,
)
from test_agent_plan_served import _refused, _submit
from test_task_plan_served import _persist_and_read

from medulla.client import SyncMedullaClient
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


def _agent_of(asked: dict[str, Any], record: dict[str, Any]) -> dict[str, str]:
    """The agent that the plan of one step names."""
    plan = verify_task_plan_receipt(record, asked, expected_principal=TEST_AGENT_ID)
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
            yield Library(client, schema)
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
