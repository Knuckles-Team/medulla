"""Workflow registry served over the wire (MEDULLA-DECISION-ENGINE-R166.6).

The journey registers one workflow, reads it back and reads an unknown identity
over the loopback engine with authentication. ``Register`` goes through the
mutation gateway; ``Read`` is answered by the catalog admin route.
"""

from __future__ import annotations

import asyncio
import os
from typing import Any

import pytest
from conftest import request_context

from medulla.client import EngineResponseError, MedullaClient
from medulla.generated import coordination as gen

IDENTITY = {
    "workflow_id": "wf-summarize",
    "version": "1.0.0",
}


SKILL = {
    "component_id": "skill-triage",
    "kind": "skill",
    "definition_digest": "sha256:" + "b" * 64,
}


async def _skills_journey() -> dict[str, Any]:
    client = await MedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        verified_context=request_context(),
    )
    try:
        identity = dict(IDENTITY, workflow_id="wf-with-skills")
        registered = await gen.send_workflow_registry(
            client,
            {
                "op": {
                    "op": "register",
                    "registration": {
                        "identity": identity,
                        "owner_scope": "",
                        "lifecycle": "active",
                        "skills": [SKILL],
                    },
                }
            },
        )
        identity = registered.payload["identity"]
        read = await gen.send_workflow_registry(
            client, {"op": {"op": "read", "identity": identity}}
        )
        return read.payload
    finally:
        await client.close()


async def _journey() -> tuple[dict[str, Any], dict[str, Any], str]:
    client = await MedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        verified_context=request_context(),
    )
    try:
        registered = await gen.send_workflow_registry(
            client,
            {
                "op": {
                    "op": "register",
                    "registration": {
                        "identity": IDENTITY,
                        "owner_scope": "",
                        "lifecycle": "active",
                    },
                }
            },
        )
        identity = registered.payload["identity"]
        read = await gen.send_workflow_registry(
            client, {"op": {"op": "read", "identity": identity}}
        )
        unknown = dict(identity, version="9.9.9")
        refusal = ""
        try:
            await gen.send_workflow_registry(
                client, {"op": {"op": "read", "identity": unknown}}
            )
        except EngineResponseError as error:
            refusal = str(error)
        return registered.payload, read.payload, refusal
    finally:
        await client.close()


# spec: MEDULLA-DECISION-ENGINE-R166.6
@pytest.mark.spec("MEDULLA-DECISION-ENGINE-R166.6")
def test_register_read_and_unknown_refusal(clean_graph):
    registered, read, refusal = asyncio.run(_journey())
    assert read == registered
    assert read["identity"].pop("content_digest").startswith("sha256:")
    assert read["identity"] == IDENTITY
    assert read["owner"] == "mine"
    assert read["lifecycle"] == "active"
    assert "WORKFLOW_IDENTITY_UNKNOWN" in refusal


# spec: MEDULLA-DECISION-ENGINE-R166.7
@pytest.mark.spec("MEDULLA-DECISION-ENGINE-R166.7")
def test_read_answers_the_declared_skills(clean_graph):
    read = asyncio.run(_skills_journey())
    assert read["skills"] == [SKILL]


STEPS = [
    {"step_id": "read", "duration_ms": 10},
    {"step_id": "long", "depends_on": ["read"], "duration_ms": 50},
    {"step_id": "short", "depends_on": ["read"], "duration_ms": 5},
    {"step_id": "write", "depends_on": ["long", "short"], "duration_ms": 20},
]
STEPS[1]["reasoning"] = {"wish": {"kind": "most"}, "model_profile": "large"}


async def _send(op: dict[str, Any]) -> dict[str, Any]:
    client = await MedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        verified_context=request_context(),
    )
    try:
        return (await gen.send_workflow_registry(client, {"op": op})).payload
    finally:
        await client.close()


def _register(identity: dict[str, Any], steps: list[dict[str, Any]]) -> dict[str, Any]:
    registration = {
        "identity": identity,
        "owner_scope": "",
        "lifecycle": "active",
        "steps": steps,
    }
    return asyncio.run(_send({"op": "register", "registration": registration}))


# spec: MEDULLA-DECISION-ENGINE-R166.8
@pytest.mark.spec("MEDULLA-DECISION-ENGINE-R166.8")
def test_a_registration_keeps_its_steps_and_refuses_a_plan_that_cannot_run(clean_graph):
    identity = dict(IDENTITY, workflow_id="wf-with-steps")
    registered = _register(identity, STEPS)
    named = registered["identity"]
    read = asyncio.run(_send({"op": "read", "identity": named}))
    assert read == registered
    assert [step["step_id"] for step in read["steps"]] == [
        step["step_id"] for step in STEPS
    ]
    assert read["steps"][1]["reasoning"] == STEPS[1]["reasoning"]
    assert read["steps"][3]["depends_on"] == ["long", "short"]
    digest = read["steps_digest"]
    assert digest.startswith("sha256:") and digest != named["content_digest"]

    # The digest is that of the steps, whatever the order they were declared in.
    again = _register(identity, STEPS[::-1])
    assert again["steps_digest"] == digest
    slower = [dict(STEPS[0], duration_ms=11), *STEPS[1:]]
    # Other steps are another version: the content of a version never changes.
    with pytest.raises(EngineResponseError, match="WORKFLOW_DIGEST_INVALID"):
        _register(identity, slower)
    assert _register(dict(identity, version="1.1.0"), slower)["steps_digest"] != digest

    for steps, named in (
        ([{"step_id": "a", "depends_on": ["gone"]}], "gone"),
        (
            [
                {"step_id": "a", "depends_on": ["b"]},
                {"step_id": "b", "depends_on": ["a"]},
            ],
            "cycle",
        ),
        ([{"step_id": "a", "duration_ms": 0}], "duration"),
    ):
        refused = dict(IDENTITY, workflow_id="wf-refused")
        with pytest.raises(EngineResponseError) as error:
            _register(refused, steps)
        assert "INVALID_ARGUMENT" in str(error.value) and named in str(error.value)
        with pytest.raises(EngineResponseError, match="WORKFLOW_IDENTITY_UNKNOWN"):
            of_none = dict(refused, content_digest="sha256:" + "a" * 64)
            asyncio.run(_send({"op": "read", "identity": of_none}))


# spec: MEDULLA-DECISION-ENGINE-R134.111.24
@pytest.mark.spec("MEDULLA-DECISION-ENGINE-R134.111.24")
def test_the_timetable_of_a_workflow_and_of_stated_steps(clean_graph):
    identity = dict(IDENTITY, workflow_id="wf-timetable")
    registered = _register(identity, STEPS)

    def timetable(of: dict[str, Any], places: int) -> dict[str, Any]:
        op = {"op": "timetable", "of": of, "places": places}
        return asyncio.run(_send(op))

    stored = {"kind": "workflow", "identity": registered["identity"]}
    two = timetable(stored, 2)
    assert two["steps_digest"] == registered["steps_digest"]
    run = two["timetable"]
    assert run["basis"] == "durations"
    assert [round_["step_ids"] for round_ in run["rounds"]] == [
        ["read"],
        ["long", "short"],
        ["write"],
    ]
    assert run["critical_chain"] == ["read", "long", "write"]
    assert (run["widest_round"], run["total"]) == (1, 80)
    assert [(step["step_id"], step["start"], step["end"]) for step in run["steps"]] == [
        ("read", 0, 10),
        ("long", 10, 60),
        ("short", 10, 15),
        ("write", 60, 80),
    ]
    # One place takes the longest way first.
    alone = timetable(stored, 1)["timetable"]
    assert [step["step_id"] for step in alone["steps"]] == [
        "read",
        "long",
        "short",
        "write",
    ]
    assert alone["total"] == 85

    # Steps without a duration count one each, and the answer says so.
    stated = {"kind": "steps", "steps": [{"step_id": "b"}, {"step_id": "a"}]}
    equal = timetable(stated, 2)
    assert equal.get("steps_digest") is None
    assert equal["timetable"]["basis"] == "equal_lengths"
    assert equal["timetable"]["rounds"][0]["step_ids"] == ["a", "b"]

    for of, places in (
        (stated, 0),
        (stated, 10_001),
        ({"kind": "steps", "steps": []}, 2),
    ):
        with pytest.raises(EngineResponseError, match="INVALID_ARGUMENT"):
            timetable(of, places)
    unknown = {"kind": "workflow", "identity": dict(identity, version="9.9.9")}
    with pytest.raises(EngineResponseError, match="WORKFLOW_IDENTITY_UNKNOWN"):
        timetable(unknown, 2)
