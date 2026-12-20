"""MEDULLA-ORCH-VOCAB-R800 served definitions.

L4: every call goes through the running engine over the wire client. A prompt template
and a workflow pattern are graph nodes of the request graph; ``AgentAssemble`` reads the
ones the request names and renders each assigned prompt. An agent definition is an Agent
Library entry: an edit publishes a new revision and the champion pointer selects the
current one.
"""

from __future__ import annotations

import hashlib
import json
import uuid
from typing import Any

import pytest
from _commons_generation import restartable_engine
from _decision_resident_fixture import publication
from composed_support import publish_composed_library
from conftest import TEST_TENANT, request_context
from decide.test_task_plan_served import (  # noqa: F401  (fixture reused by name)
    authenticated_plan_client,
)
from run_scope_support import provision_run_scope

from medulla.client import SyncMedullaClient

BODY = "Hi {{name}}: {{count}} items for {{task}} ({{tags}})"
SLOTS = [
    {"name": "name", "slot_type": "text"},
    {"name": "count", "slot_type": "integer"},
    {"name": "task", "slot_type": "iri"},
    {"name": "tags", "slot_type": "list"},
]
VALUES = {
    "name": {"type": "text", "value": "Ada"},
    "count": {"type": "integer", "value": 3},
    "task": {"type": "iri", "value": "urn:task:xyz"},
    "tags": {"type": "list", "value": ["a", "b"]},
}


@pytest.fixture
def isolated_client(tmp_path):
    """A client of an engine of its own.

    The tenant Agent Library is tenant-wide and no ``graph.clear()`` reaches
    it: on the worker's shared engine the components earlier tests published
    accumulate into every assembly's candidate scan, and once the tenant
    library holds more than ``MAX_ASSEMBLY_CANDIDATES`` (64) components the
    scan refuses ``CANDIDATE_SCOPE_TOO_LARGE`` (MEDULLA-DECISION-ENGINE-R065)
    for every assembly that follows. These proofs drive their own engine, so
    the library holds only this test's components."""
    with restartable_engine(tmp_path, "definitions", bootstrap=True) as engine:
        client = SyncMedullaClient.connect(
            socket_path=engine.socket,
            auth_secret=engine.secret,
            verified_context=request_context(),
        )
        try:
            yield client
        finally:
            client.close()


def _put_template(client: Any, template_id: str, body: str = BODY) -> str:
    """Store one template node; returns its digest."""
    digest = hashlib.sha256(body.encode()).hexdigest()
    client.nodes.add(
        f"prompttemplate:{template_id}",
        {
            "node_type": "PromptTemplate",
            "tenant_id": TEST_TENANT,
            "revision_ref": f"program:{template_id}",
            "slots": json.dumps(SLOTS),
            "digest": f"sha256:{digest}",
            "body": body,
        },
    )
    return f"sha256:{digest}"


def _assemble(client: Any, **fields: Any) -> dict[str, Any]:
    request = {
        "tenant_id": TEST_TENANT,
        "policy": {"policy": "default"},
        # The candidate search filters strictly by kind, and the solver staffs
        # an agent only when the candidates carry every kind the agent slots
        # name (exactly one model profile and system prompt, at least one
        # tool, skill and ontology): a tool-only scope makes the programme
        # infeasible and staffs no agent, so an assigned agent_slot would
        # refuse ASSEMBLY_INPUTS_INVALID.
        "candidates": {
            "kinds": ["model_profile", "system_prompt", "tool", "skill", "ontology"]
        },
        "requirements": {},
    }
    request.update(fields)
    return client._send("AgentAssemble", {"request": request})


def _prompt(template_id: str, values: dict[str, Any]) -> dict[str, Any]:
    return {
        "agent_slot": 0,
        "template_id": template_id,
        "values": [{"name": name, "value": value} for name, value in values.items()],
    }


@pytest.mark.spec("MEDULLA-ORCH-VOCAB-R800.6")
def test_assembly_renders_prompts_for_each_assigned_agent(isolated_client):
    # spec: MEDULLA-ORCH-VOCAB-R800.6
    suffix = f"-{uuid.uuid4().hex[:8]}"
    publish_composed_library(isolated_client, suffix)
    template_id = f"greet{suffix}"
    digest = _put_template(isolated_client, template_id)
    # The engine admits the plan's tool set against the caller's STORED
    # run-scope bound (MEDULLA-IDENTITY-R008.1): name the tenant's tools
    # before the first assembly, or the bound refuses them all.
    provision_run_scope(isolated_client)

    result = _assemble(isolated_client, prompts=[_prompt(template_id, VALUES)])
    assert result["agents"], "the assembly staffs at least one agent"
    rendered = result["rendered_prompts"]
    assert len(rendered) == 1
    assert rendered[0]["agent_slot"] == 0
    assert rendered[0]["template_id"] == template_id
    assert rendered[0]["template_digest"] in (digest, digest.removeprefix("sha256:"))
    assert rendered[0]["text"] == "Hi Ada: 3 items for urn:task:xyz (a, b)"
    assert len(rendered[0]["render_digest"]) == 64
    # The same template and values render to the same digest.
    again = _assemble(isolated_client, prompts=[_prompt(template_id, VALUES)])
    assert again["rendered_prompts"][0]["render_digest"] == rendered[0]["render_digest"]
    # A value that holds a placeholder is kept verbatim: values are never re-scanned.
    tricky = dict(VALUES, name={"type": "text", "value": "{{count}}"})
    kept = _assemble(isolated_client, prompts=[_prompt(template_id, tricky)])
    assert kept["rendered_prompts"][0]["text"].startswith("Hi {{count}}: 3 items")


@pytest.mark.spec("MEDULLA-ORCH-VOCAB-R800.4")
def test_three_faults_refuse_with_codes(isolated_client):
    # spec: MEDULLA-ORCH-VOCAB-R800.4
    suffix = f"-{uuid.uuid4().hex[:8]}"
    publish_composed_library(isolated_client, suffix)
    template_id = f"faults{suffix}"
    _put_template(isolated_client, template_id)
    # The scope gate runs before the template faults it must not mask
    # (MEDULLA-IDENTITY-R008.1): the bound names the tenant's tools first.
    provision_run_scope(isolated_client)

    unfilled = {name: value for name, value in VALUES.items() if name != "tags"}
    with pytest.raises(Exception, match="TEMPLATE_SLOT_UNFILLED"):
        _assemble(isolated_client, prompts=[_prompt(template_id, unfilled)])

    mistyped = dict(VALUES, count={"type": "text", "value": "three"})
    with pytest.raises(Exception, match="TEMPLATE_SLOT_TYPE"):
        _assemble(isolated_client, prompts=[_prompt(template_id, mistyped)])

    pattern_id = f"workflow:process:faults{suffix}:v1"
    isolated_client.nodes.add(
        pattern_id,
        {
            "node_type": "WorkflowPattern",
            "tenant_id": TEST_TENANT,
            "process_iri": f"process:faults{suffix}",
            "version": 1,
            "steps": json.dumps(["s1", "s9"]),
            "workflowDigest": "sha256:" + "ab" * 32,
            "canonical": json.dumps({"steps": [{"id": "s1"}, {"id": "s2"}]}),
            "preconditions": "[]",
        },
    )
    with pytest.raises(Exception, match="PATTERN_STEP_UNKNOWN"):
        _assemble(isolated_client, patterns=[pattern_id])

    # A refusal writes nothing: a clean request still assembles.
    assert _assemble(isolated_client)["agents"]


@pytest.mark.spec("MEDULLA-ORCH-VOCAB-R800.3")
def test_edit_creates_new_revision_and_champion_selects_current(
    authenticated_plan_client,  # noqa: F811
):
    # spec: MEDULLA-ORCH-VOCAB-R800.3
    from medulla import decision_client as dc

    client = authenticated_plan_client
    agent_id = f"agent:definition-{uuid.uuid4().hex[:8]}"
    subject = {
        "kind": "definition",
        "definition_kind": "agent",
        "definition_ref": agent_id,
    }
    try:
        first = _publish_revision_sync(client, agent_id, 0, "v1")
        second = _publish_revision_sync(client, agent_id, 1, "v2")
        # An edit is a new revision: the first stays exactly as published.
        assert first["entry_revision"] == 1 and second["entry_revision"] == 2
        history = _history(client, agent_id)
        assert [entry["entry_revision"] for entry in history] == [1, 2]
        assert history[0]["definition_digest"] == first["definition_digest"]

        # An edit that reuses the published revision is refused and changes nothing.
        with pytest.raises(
            Exception,
            match="STALE_AGENT_LIBRARY_REVISION",
        ):
            _publish_revision_sync(client, agent_id, 0, "v1-again")
        again = _history(client, agent_id)
        assert again == history

        # The current revision is the champion pointer, not the newest write.
        # Each promotion is decided against a baseline: the first against a
        # pre-revision baseline (no champion is active yet), the second against
        # the revision it replaces.
        for target, baseline in (
            (first, "definition:baseline"),
            (second, first["definition_digest"]),
        ):
            record_id = _promote(client, subject, target["definition_digest"], baseline)
            moved = client._send(
                "DecisionLog",
                {
                    "op": dc.learn_op(
                        TEST_TENANT,
                        "move_pointer",
                        pointer={"pointer": "champion", "subject": subject},
                        movement={
                            "movement": "activate",
                            "target": target["definition_digest"],
                            "receipt_digest": record_id,
                        },
                    )
                },
            )
            assert moved["recorded"] == "pointer", moved
            pointer = client._send(
                "DecisionLog",
                {
                    "op": dc.pointer_op(
                        TEST_TENANT, f"champion:definition:agent:{agent_id}"
                    )
                },
            )
            assert pointer["revision_ref"] == target["definition_digest"], pointer
    finally:
        client.close()


def _history(client: Any, agent_id: str) -> list[dict[str, Any]]:
    return client._send(
        "AgentComponent",
        {
            "op": {
                "op": "history",
                "tenant_id": TEST_TENANT,
                "component_id": agent_id,
            }
        },
    )


def _publish_revision_sync(
    client: Any, agent_id: str, expected: int, content: str
) -> dict[str, Any]:
    request = publication(agent_id, "tool", {})
    inner = request["op"]["request"]
    inner["context"]["expected_revision"] = expected
    inner["context"]["idempotency_key"] = f"{agent_id}:{expected}:{content}"
    inner["component"]["content_digest"] = (
        "sha256:" + hashlib.sha256(content.encode()).hexdigest()
    )
    return client._send("AgentComponent", request)["component"]


def _paired_rollouts() -> list[dict[str, Any]]:
    """The paired rollouts of a definition challenger: 60 cases (the promotion
    minimum is 50) in which the challenger beats the champion baseline on every
    case, so the paired-bootstrap lower bound clears the margin."""
    return [
        {
            "seed": index % 3,
            "task_id": f"task-{index}",
            "challenger_score_ppm": 750_000,
            "champion_score_ppm": 600_000,
            "trace_ref": f"trace-{index}",
        }
        for index in range(60)
    ]


def _promote(client: Any, subject: dict[str, Any], target: str, baseline: str) -> str:
    """Promote ``target`` as the champion of ``subject``; the committed record id.

    A Definition is promoted on the paired rollouts of its challenger
    (MEDULLA-DECISION-ENGINE-R805.10, R654.3): the receipt is a recorded
    ``RolloutSet`` whose digest the ``Promotion`` decision cites -- the
    policy-evolution gate admits only ModelPolicy/KnobSet subjects and refuses
    a definition. ``baseline`` names the revision the champion scores were
    measured against."""
    from _decision_resident_fixture import publish, schema_body

    from medulla import decision_client as dc

    schema = publish(
        client,
        f"definition-schema-{uuid.uuid4().hex[:8]}",
        "feature_schema",
        schema_body(),
    )
    recorded = client._send(
        "DecisionLog",
        {
            "op": dc.record_rollouts_op(
                TEST_TENANT,
                dc.rollout_set(
                    subject["definition_ref"], target, baseline, _paired_rollouts()
                ),
            )
        },
    )
    asked = dc.decide_request(
        TEST_TENANT,
        ("promote.definition", "promotion", "ordinary"),
        dc.declared([dc.DeclaredOption(target)]),
        schema,
        params=[
            dc.param("mode", "text", "promote"),
            dc.param("receipt_digest", "text", recorded["receipt_digest"]),
            dc.param("subject", "text", json.dumps(subject)),
        ],
    )
    record = client._send("Decide", {"request": asked})["records"][0]
    facts = [p["fact"] for p in record["premises"]]
    assert "promotion.verdict=promote" in facts, facts
    return client._send("DecisionLog", {"op": dc.commit_op(record)})["record_id"]
