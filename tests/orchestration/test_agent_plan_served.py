"""A plan that names the agent of each step, asked and started over the wire.

A registered workflow of 28 steps, 22 of them side by side, is planned by its identity,
bound to a run, and its steps are started. The engine refuses a start that is not the
bound plan or whose agent has changed since the plan was made.
"""

from __future__ import annotations

import sys
import time
from contextlib import contextmanager
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "typed_packs"))
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "decide"))

import pytest
import test_catalog_assets_served as library
from _decision_resident_fixture import publish, schema_body
from conftest import (
    TEST_AGENT_ID,
    TEST_AUDIENCE,
    TEST_POLICY_VERSION,
    TEST_SIGNER_KEY,
    TEST_TENANT,
    bootstrap_context,
    request_context,
    strict_server_env,
)
from test_native_no_auth_served import server
from test_task_plan_served import TEST_AUTH_FIXTURE_VALUE, _persist_and_read

from medulla.client import EngineResponseError, SyncMedullaClient
from medulla.decision_client import (
    agent_plan_request,
    plan_proposal,
    task_plan_request,
    verify_task_plan_receipt,
    workflow_plan_request,
    workflow_question_request,
)

pytestmark = pytest.mark.no_engine  # Each test owns its engine and restarts it.

GRAPH = "__commons__"
WIDE = [f"look-{index:02}" for index in range(22)]
IDENTITY = {
    "workflow_id": "wf-report",
    "version": "1.0.0",
}


@contextmanager
def _engine(tmp_path, *, first: bool):
    env = strict_server_env(
        str(tmp_path / "security"),
        auth_secret=TEST_AUTH_FIXTURE_VALUE,
        persist_dir=str(tmp_path / "data"),
    )
    env["MEDULLA_ENCRYPTION_KEY"] = "test-medulla-encryption-key"
    with server(tmp_path, mode="authenticated", extra_env=env) as address:
        tcp = f"{address[0]}:{address[1]}"
        if first:
            bootstrap = SyncMedullaClient.connect(
                tcp_addr=tcp,
                auth_secret=TEST_AUTH_FIXTURE_VALUE,
                verified_context=bootstrap_context(),
            )
            try:
                bootstrap.consensus.bootstrap_system_identity(
                    agent_id=TEST_AGENT_ID,
                    signer_id=TEST_AGENT_ID,
                    signer_key=TEST_SIGNER_KEY,
                )
            finally:
                bootstrap.close()
        client = SyncMedullaClient.connect(
            tcp_addr=tcp,
            auth_secret=TEST_AUTH_FIXTURE_VALUE,
            verified_context=request_context(),
        )
        try:
            yield client
        finally:
            client.close()


def _agent(client, name: str, base: int = 0, version: str = "1.0.0") -> dict:
    """Publish one agent; the pin a step names it with."""
    entry = library._publish_agent(client, GRAPH, f"agent:{name}", base, version)
    while "definition_digest" not in entry:
        entry = entry["entry"]
    return {
        "agent_id": entry["agent_id"],
        "version": entry["version"],
        "definition_digest": entry["definition_digest"],
    }


def _steps(agents: dict[str, dict]) -> list[dict]:
    """One reader, 22 at once, and five one after the other: 28 steps."""
    waits = {"read": [], **{name: ["read"] for name in WIDE}}
    before = WIDE
    for name in ("join", "check", "repair", "review", "write"):
        waits[name] = before
        before = [name]
    return [
        {
            "step_id": name,
            "prompt": f"Do the part {name}.",
            "depends_on": depends_on,
            "agent": agents["looker" if name in WIDE else "lead"],
            "changes": name == "write",
        }
        for name, depends_on in waits.items()
    ]


def _register(client, steps, **fields):
    registration = {
        "identity": IDENTITY,
        "owner_scope": "",
        "lifecycle": "active",
        "steps": steps,
        **fields,
    }
    op = {"op": "register", "registration": registration}
    return client._send("WorkflowRegistry", {"op": op}, GRAPH)


def _submit(client, key: str, plan_step: object, agent_id: str = TEST_AGENT_ID) -> dict:
    """Start one step of a plan as a work item of its own."""
    now_ms = int(time.time() * 1000)
    context = {
        "schema_version": "2",
        "request_id": key,
        "trace_id": key,
        "subject_id": agent_id,
        "tenant_id": TEST_TENANT,
        "agent_id": agent_id,
        "scopes": ["*"],
        "audience": TEST_AUDIENCE,
        "authentication_method": "local_process",
        "policy_version": TEST_POLICY_VERSION,
        "graph": GRAPH,
        "placement_epoch": None,
        "issued_at_ms": now_ms,
        "expires_at_ms": now_ms + 3_600_000,
    }
    return client.work_items.submit(
        {
            "run_id": key,
            "schema_version": "1",
            "context": context,
            "work_item_id": None,
            "idempotency_key": key + ":submit",
            "command_digest": "d" * 64,
            "kind": "failure_cluster",
            "priority": 0,
            "depends_on": [],
            "input_ref": key,
            "policy_digest": "sha256:" + "e" * 64,
            "catalog_digest": "fixture-catalog",
            "model_digest": "deterministic-fixture",
            "max_attempts": 1,
            "deadline_unix": None,
            "metadata": {"plan_step": plan_step},
            "provenance_refs": [],
            "max_tenant_in_flight": 4096,
        }
    )


def _claim(client, work_item_id: str, key: str) -> dict:
    return client.work_items.claim(
        {
            "schema_version": "1",
            "tenant_ref": TEST_TENANT,
            "work_item_id": work_item_id,
            "queue_ref": None,
            "resource_class": None,
            "fairness_group": None,
            "worker_ref": key,
            "now_ms": int(time.time() * 1000),
            "lease_ms": 600_000,
            "max_tenant_in_flight": 4096,
        },
        idempotency_key=key + ":claim",
    )


def _refused(code: str, call, *args, **kwargs) -> str:
    with pytest.raises(EngineResponseError, match=code) as told:
        call(*args, **kwargs)
    assert "not declared" not in str(told.value)
    return str(told.value)


# spec: MEDULLA-DECISION-ENGINE-R134.111.26
# spec: MEDULLA-DECISION-ENGINE-R134.111.28
# spec: MEDULLA-DECISION-ENGINE-R134.111.29
# spec: MEDULLA-DECISION-ENGINE-R166.9
def test_a_workflow_is_planned_by_its_identity_and_started_by_its_agents(
    tmp_path, monkeypatch
):
    monkeypatch.setattr(library, "_PIN_DIGESTS", {})
    with _engine(tmp_path, first=True) as client:
        pin = publish(client, "agent-plan-schema", "feature_schema", schema_body())
        agents = {name: _agent(client, name) for name in ("lead", "looker")}
        steps = _steps(agents)
        stored = _register(client, steps, summary="Write a report", questions=["Why?"])
        assert (stored["summary"], stored["questions"]) == ("Write a report", ["Why?"])

        named = stored["identity"]
        asked = workflow_plan_request(TEST_TENANT, "report", GRAPH, named, pin)
        record = client._send("Decide", {"request": asked})["records"][0]
        plan = verify_task_plan_receipt(record, asked, expected_principal=TEST_AGENT_ID)
        assert plan["total_tasks"] == len(steps) == 28
        assert plan["max_concurrency"] == 28
        named = {task["task_id"]: task for task in plan["tasks"]}
        assert named["look-07"]["agent"] == agents["looker"]
        assert named["write"]["agent"] == agents["lead"]
        assert (named["write"]["changes"], named["read"]["changes"]) == (True, False)
        ranks = {r["step_id"]: r["rank"] for r in plan["start_order"]["ranks"]}
        assert plan["start_order"]["basis"] == "equal_lengths"
        by_rank = sorted(ranks, key=lambda step: ranks[step])
        assert by_rank == ["read", *WIDE, "join", "check", "repair", "review", "write"]

        run_id, bound = _persist_and_read(client, plan_proposal(plan), plan)

        def step(name: str, **changes) -> dict:
            whole = {
                "run_id": run_id,
                "plan_digest": plan["plan_digest"],
                "task_id": name,
                "agent": named[name]["agent"] if name in named else agents["lead"],
            }
            return {**whole, **changes}

        assert _submit(client, "start-read", step("read"))["work_item_id"]
        waiting = _submit(client, "start-look", step("look-03"))["work_item_id"]
        for key, code, stated in (
            ("a", "PLAN_NOT_BOUND", step("read", run_id="another-run")),
            (
                "b",
                "PLAN_DIGEST_CHANGED",
                step("read", plan_digest="sha256:" + "0" * 64),
            ),
            ("c", "PLAN_STEP_UNKNOWN", step("invented")),
            ("d", "PLAN_STEP_UNKNOWN", step("read", agent=agents["looker"])),
            ("e", "INVALID_ARGUMENT", {"run_id": run_id}),
        ):
            _refused(code, _submit, client, "refused-" + key, stated)

    # The bound plan and a fresh answer are the same after a restart.
    with _engine(tmp_path, first=False) as client:
        held = {"tenant": TEST_TENANT, "run_id": run_id}
        assert client._send("GetCurrentPlan", held) == bound
        again = client._send("Decide", {"request": asked})["records"][0]
        assert again["answer"]["value"] == plan
        assert _submit(client, "start-after", step("look-04"))["work_item_id"]

        # A new version of one agent stops every start that names the old one.
        newer = _agent(client, "looker", 1, "1.1.0")
        assert newer["definition_digest"] != agents["looker"]["definition_digest"]
        told = _refused(
            "AGENT_DIGEST_CHANGED", _submit, client, "late", step("look-05")
        )
        assert "1.1.0" in told
        _refused("AGENT_DIGEST_CHANGED", _claim, client, waiting, "late")
        _refused("AGENT_DIGEST_CHANGED", client._send, "Decide", {"request": asked})
        _refused(
            "AGENT_DIGEST_CHANGED",
            _persist_and_read,
            client,
            plan_proposal(plan),
            plan,
        )
        _refused("AGENT_DIGEST_CHANGED", _register, client, steps)
        # The steps of the other agent go on.
        assert _submit(client, "start-join", step("join"))["work_item_id"]
        # The definition can be withdrawn although one of its agents has changed.
        texts = {"summary": "Write a report", "questions": ["Why?"]}
        gone = _register(client, steps, lifecycle="withdrawn", **texts)
        assert gone["lifecycle"] == "withdrawn"
        _refused("WORKFLOW_NOT_ACTIVE", client._send, "Decide", {"request": asked})


# spec: MEDULLA-DECISION-ENGINE-R166.9
def test_a_registration_that_names_agents_can_be_started_or_is_refused(
    tmp_path, monkeypatch
):
    monkeypatch.setattr(library, "_PIN_DIGESTS", {})
    with _engine(tmp_path, first=True) as client:
        agent = _agent(client, "lead")
        whole = {"step_id": "a", "prompt": "Do it.", "agent": agent}
        for code, steps in (
            (
                "AGENT_UNKNOWN",
                [{**whole, "agent": {**agent, "agent_id": "agent:gone"}}],
            ),
            ("WORKFLOW_NOT_STARTABLE", [{"step_id": "a", "agent": agent}]),
            ("WORKFLOW_NOT_STARTABLE", [whole, {**whole, "step_id": "b"}]),
            ("PLAN_AGENT_INVALID", [{**whole, "agent": {**agent, "version": " "}}]),
            ("gone", [{**whole, "depends_on": ["gone"]}]),
            (
                "cycle",
                [
                    {**whole, "depends_on": ["b"]},
                    {**whole, "step_id": "b", "depends_on": ["a"]},
                ],
            ),
        ):
            _refused(code, _register, client, steps)
        absent = dict(IDENTITY, content_digest="sha256:" + "c" * 64)
        read = {"op": {"op": "read", "identity": absent}}
        _refused("WORKFLOW_IDENTITY_UNKNOWN", client._send, "WorkflowRegistry", read)
        # Steps that only describe a definition are stored and not started.
        stored = _register(client, [{"step_id": "a"}])
        assert stored["steps"]
        named = stored["identity"]
        pin = publish(client, "agent-plan-schema", "feature_schema", schema_body())
        asked = workflow_plan_request(TEST_TENANT, "report", GRAPH, named, pin)
        _refused("WORKFLOW_NOT_STARTABLE", client._send, "Decide", {"request": asked})
        other = workflow_plan_request(
            TEST_TENANT, "report", GRAPH, dict(named, version="9.9.9"), pin
        )
        _refused(
            "WORKFLOW_IDENTITY_UNKNOWN", client._send, "Decide", {"request": other}
        )


# spec: MEDULLA-DECISION-ENGINE-R134.111.27
def test_a_plan_of_a_thousand_steps_is_answered_and_bound(tmp_path):
    def proposal(count: int) -> dict:
        names = [f"part-{index:04}" for index in range(count - 1)]
        return {
            "tasks": [
                *({"task_id": name, "prompt": f"Do {name}."} for name in names),
                {"task_id": "whole", "prompt": "Join it.", "depends_on": names},
            ],
            "output_task_id": "whole",
            "max_concurrency": 200,
            "max_steps": count,
        }

    with _engine(tmp_path, first=True) as client:
        pin = publish(client, "agent-plan-schema", "feature_schema", schema_body())
        asked = task_plan_request(TEST_TENANT, "large", proposal(1_000), pin)
        record = client._send("Decide", {"request": asked})["records"][0]
        plan = verify_task_plan_receipt(record, asked, expected_principal=TEST_AGENT_ID)
        assert plan["total_tasks"] == 1_000
        assert plan["limits"]["max_tasks"] == 1_000
        _persist_and_read(client, plan_proposal(plan), plan)
        larger = task_plan_request(TEST_TENANT, "larger", proposal(1_001), pin)
        told = _refused("PLAN_BOUNDS", client._send, "Decide", {"request": larger})
        assert "1001 tasks" in told and "task_plan.max_tasks" in told


# spec: MEDULLA-DECISION-ENGINE-R134.111.30
def test_the_parts_of_a_task_go_to_the_agents_that_speak_of_them(tmp_path, monkeypatch):
    monkeypatch.setattr(library, "_PIN_DIGESTS", {})
    with _engine(tmp_path, first=True) as client:
        pin = publish(client, "agent-plan-schema", "feature_schema", schema_body())
        query = {
            "output_task_id": "write",
            "parts": [
                {
                    "id": "sum",
                    "text": "Sum the ledger of this quarter",
                    "depends_on": [],
                },
                {"id": "tax", "text": "Find the tax in the ledger", "depends_on": []},
                {
                    "id": "write",
                    "text": "Be the writer of the letter",
                    "depends_on": ["sum", "tax"],
                },
            ],
        }

        def ask(parts: dict) -> tuple[dict, dict]:
            asked = agent_plan_request(TEST_TENANT, "parts", parts, pin)
            return asked, client._send("Decide", {"request": asked})["records"][0]

        def abstained(parts: dict) -> str:
            record = ask(parts)[1]
            assert record.get("answer") is None
            assert record["outcome"]["outcome"] == "abstained"
            return str(record["outcome"]["reasons"])

        assert "EMPTY_AGENT_INDEX" in abstained(query)
        agents = {
            name: _agent(client, name) for name in ("ledger", "writer", "painter")
        }
        asked, record = ask(query)
        plan = verify_task_plan_receipt(record, asked, expected_principal=TEST_AGENT_ID)
        given = {task["task_id"]: task["agent"] for task in plan["tasks"]}
        # Two parts of one agent stay two steps.
        assert given == {
            "sum": agents["ledger"],
            "tax": agents["ledger"],
            "write": agents["writer"],
        }
        why = {choice["task_id"]: choice for choice in plan["agent_choices"]}
        assert why["sum"]["words"] == ["ledger"] and why["sum"]["relevance_q32"] > 0
        _persist_and_read(client, plan_proposal(plan), plan)

        nobody = {**query, "parts": [{"id": "write", "text": "Translate the manual"}]}
        assert "NO_AGENT_FOR_STEP" in (told := abstained(nobody)) and "write" in told
        part: dict[str, object] = {"id": "write", "text": "ledger or painter"}
        both = {**query, "parts": [part]}
        told = abstained(both)
        assert "AGENT_TIE" in told
        assert "agent:ledger" in told and "agent:painter" in told
        part["agent"] = agents["painter"]
        asked, record = ask(both)
        plan = verify_task_plan_receipt(record, asked, expected_principal=TEST_AGENT_ID)
        assert plan["tasks"][0]["agent"] == agents["painter"]


# spec: MEDULLA-DECISION-ENGINE-R134.111.31
def test_a_question_finds_the_registered_workflow_that_answers_it(
    tmp_path, monkeypatch
):
    monkeypatch.setattr(library, "_PIN_DIGESTS", {})
    with _engine(tmp_path, first=True) as client:
        pin = publish(client, "agent-plan-schema", "feature_schema", schema_body())
        agent = _agent(client, "lead")

        def ask(text: str) -> tuple[dict, dict]:
            asked = workflow_question_request(TEST_TENANT, "ask", GRAPH, text, pin)
            return asked, client._send("Decide", {"request": asked})["records"][0]

        assert "NO_WORKFLOW_FOR_QUESTION" in str(ask("Why did it fail?")[1]["outcome"])
        step = {"step_id": "a", "prompt": "Do it.", "agent": agent}
        for name, questions in {
            "outage": [
                "Which deployment caused the outage?",
                "Why did a service fail?",
            ],
            "revenue": ["How did revenue develop this quarter against the plan?"],
        }.items():
            identity = dict(IDENTITY, workflow_id=name)
            _register(client, [step], identity=identity, questions=questions)
        asked, record = ask("What deployment has caused this outage?")
        plan = verify_task_plan_receipt(record, asked, expected_principal=TEST_AGENT_ID)
        assert plan["tasks"][0]["agent"] == agent
        found = next(
            item["value"]["value"]["ranking"]
            for item in record["inputs"]["params"]
            if item["name"] == "workflow_query"
        )
        assert found["considered"] == 2
        assert found["best"]["identity"]["workflow_id"] == "outage"
        assert found["matches"][0]["text"] == "Which deployment caused the outage?"
        none = ask("Which restaurant is open this quarter?")[1]
        assert none.get("answer") is None
        assert "NO_WORKFLOW_FOR_QUESTION" in str(none["outcome"])
        twin = dict(IDENTITY, workflow_id="outage-two")
        _register(
            client,
            [step],
            identity=twin,
            questions=["Which deployment caused the outage?"],
        )
        assert "WORKFLOW_TIE" in str(ask("Which deployment caused the outage?")[1])
