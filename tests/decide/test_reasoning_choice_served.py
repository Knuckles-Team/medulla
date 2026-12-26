"""The reasoning setting of a model over the wire: its controls in the profile
(MEDULLA-DECISION-ENGINE-R815.1), the choice of a value (R039.4), the attempts of
a run (R158.8, R158.9), the level of each step of a plan with its start order
(R134.111.23, R134.111.25) and the three settings of the usage ledger (R801.10)."""

from __future__ import annotations

import asyncio
import json
import os
import time
import uuid
from typing import Any

import pytest
from _decision_resident_fixture import publication, publish, schema_body
from conftest import TEST_AGENT_ID, TEST_TENANT, request_context

from medulla import decision_client as dc
from medulla.client import EngineResponseError, MedullaClient
from medulla.decision import policy_digest

Q32 = 1 << 32
FAST_PATH = "eg:route/fast-path"
LEVELS = {
    "form": "named_levels",
    "values": ["low", "medium", "high"],
    "can_switch_off": True,
    "default_value": "medium",
    "strengths": ["planning"],
}
ALWAYS_ON = {
    "form": "named_levels",
    "values": ["low", "high"],
    "can_switch_off": False,
    "default_value": "high",
}
SWITCH = {
    "form": "on_off",
    "values": ["on"],
    "can_switch_off": True,
    "default_value": "on",
}
BUDGET = {
    "form": "token_budget",
    "values": ["1024", "8192"],
    "can_switch_off": True,
    "default_value": "1024",
}
NO_CONTROL = {"form": "none"}


def _profile_request(component_id: str, controls: dict[str, Any] | None) -> dict:
    request = publication(component_id, "model_profile", {})
    facts: dict[str, Any] = {
        "facts": "model_profile",
        "provider": "provider",
        "model_identity": f"model:{component_id}",
        "context_window_tokens": 32_000,
        "max_output_tokens": 4_096,
        "supports_tools": False,
        "supports_structured_output": False,
        "supports_vision": False,
        "modalities": {"input": [], "output": []},
    }
    if controls is not None:
        facts["reasoning_controls"] = controls
    request["op"]["request"]["component"]["facts"] = facts
    return request


def _publish_profile(client: Any, name: str, controls: dict[str, Any] | None) -> str:
    client._send("AgentComponent", _profile_request(name, controls))
    return name


def _read(client: Any, component_id: str) -> Any:
    """The current revision of a component, or nothing."""
    return client._send(
        "AgentComponent",
        {
            "op": {
                "op": "current",
                "tenant_id": TEST_TENANT,
                "component_id": component_id,
            }
        },
    )


def _policy(client: Any, knobs: dict[str, Any]) -> dict[str, Any]:
    body = {
        "schema_version": 1,
        "objective": {
            "order": "lexicographic",
            "levels": [
                "uncovered",
                "components",
                "declared_cost",
                "declared_p95_latency",
            ],
        },
        "unknown_cost": "exclude_when_strict",
        "accepted_gap": "0",
        "node_budget": 100000,
        "max_templates": 8,
        "max_slots": 6,
        "max_nogood_rounds": 8,
        "max_why_not_per_slot": 3,
        "a2a_requires_observation": True,
        "cold_start": {"mode": "advisory_uncalibrated"},
        "statistical": None,
        "knobs": knobs,
    }
    component_id = f"reasoning-policy-{uuid.uuid4().hex[:8]}"
    request = publication(component_id, "decision_policy", {})
    component = request["op"]["request"]["component"]
    component["content_digest"] = policy_digest(body)
    component["attributes"] = {"decision.policy": json.dumps(body)}
    entry = client._send("AgentComponent", request)["component"]
    return {
        "policy": "pinned",
        "component": {
            "component_id": component_id,
            "kind": "decision_policy",
            "definition_digest": entry["definition_digest"],
        },
    }


def _schema(client: Any) -> dict[str, Any]:
    name = f"reasoning-schema-{uuid.uuid4().hex[:8]}"
    return publish(client, name, "feature_schema", schema_body())


def _route(
    client: Any,
    schema: dict[str, Any],
    models: list[str],
    wish: str | None,
    value: str | None = None,
    policy: dict[str, Any] | None = None,
) -> dict[str, Any]:
    """One short turn: the first option that stays takes the fast path."""
    params = [
        dc.param("needs", "iri_list", ["eg:capability/retrieval"]),
        dc.param("query", "text", "plan the work"),
        dc.param("route.turn_tokens", "int", 100),
    ]
    if wish is not None:
        params.append(dc.param("route.reasoning_wish", "text", wish))
    if value is not None:
        params.append(dc.param("route.reasoning_value", "text", value))
    request = dc.decide_request(
        TEST_TENANT,
        ("route.model", "route", "ordinary"),
        dc.declared(
            [
                dc.DeclaredOption(model, classification=(FAST_PATH,))
                for model in sorted(models)
            ]
        ),
        schema,
        policy=policy,
        params=params,
    )
    return client._send("Decide", {"request": request})["records"][0]


def _choice(record: dict[str, Any]) -> tuple[str, str | None, str]:
    answer = record["answer"]
    assert answer["type"] == "model_choice", answer
    choice = answer["value"]
    setting = choice["reasoning"]
    chosen = [score["option_id"] for score in record["outcome"]["scores"]]
    assert chosen == [choice["option_id"]] == [choice["model_profile"]]
    assert choice["profile_digest"].startswith("sha256:")
    return choice["option_id"], setting.get("value"), setting["reason"]


# spec: MEDULLA-DECISION-ENGINE-R815.1
@pytest.mark.spec("MEDULLA-DECISION-ENGINE-R815.1")
def test_each_form_of_control_is_stored_and_read(clean_graph):
    suffix = uuid.uuid4().hex[:8]
    digests = set()
    for name, controls in {
        "none": NO_CONTROL,
        "switch": SWITCH,
        "levels": LEVELS,
        "budget": BUDGET,
        "unknown": None,
    }.items():
        component_id = _publish_profile(clean_graph, f"form-{name}-{suffix}", controls)
        stored = _read(clean_graph, component_id)
        read = stored["facts"].get("reasoning_controls")
        if controls is None:
            assert read is None, "controls that are not stated are not known"
        else:
            assert {key: read[key] for key in controls} == controls
        digests.add(stored["definition_digest"])
    assert len(digests) == 5

    for bad in (
        dict(LEVELS, values=["low", "low"]),
        dict(LEVELS, values=["low", ""]),
        dict(LEVELS, default_value="extreme"),
        dict(LEVELS, values=[f"v{i}" for i in range(17)], default_value="v0"),
        dict(BUDGET, values=["8192", "1024"]),
        dict(NO_CONTROL, can_switch_off=True),
    ):
        component_id = f"form-bad-{uuid.uuid4().hex[:8]}"
        with pytest.raises(EngineResponseError, match="REASONING_CONTROLS_INVALID"):
            _publish_profile(clean_graph, component_id, bad)
        assert _read(clean_graph, component_id) is None, "nothing was stored"


# spec: MEDULLA-DECISION-ENGINE-R039.4
@pytest.mark.spec("MEDULLA-DECISION-ENGINE-R039.4")
def test_a_wish_gives_one_pair_or_one_named_refusal(clean_graph):
    suffix = uuid.uuid4().hex[:8]
    schema = _schema(clean_graph)
    always = _publish_profile(clean_graph, f"m1-always-{suffix}", ALWAYS_ON)
    levels = _publish_profile(clean_graph, f"m2-levels-{suffix}", LEVELS)
    unknown = _publish_profile(clean_graph, f"m3-unknown-{suffix}", None)

    def route(models, wish, value=None, policy=None):
        return _choice(_route(clean_graph, schema, models, wish, value, policy))

    assert route([levels], "off") == (levels, "off", "as_wished")
    assert route([levels], "least") == (levels, "low", "as_wished")
    assert route([levels], "most") == (levels, "high", "as_wished")
    assert route([levels], "free") == (levels, "medium", "model_default")
    assert route([levels], "exact", "high") == (levels, "high", "as_wished")
    # Without a wish the first option stays and the answer names its setting.
    assert route([always, levels], None) == (always, "high", "model_default")
    # A model with unknown controls is an option and runs with its default.
    assert route([unknown], "most") == (unknown, None, "controls_unknown")
    # The first option cannot switch its reasoning off, so the next one is chosen.
    assert route([always, levels], "off") == (levels, "off", "as_wished")
    # A value that only one model has chooses this model.
    assert route([always, levels], "exact", "medium") == (levels, "medium", "as_wished")

    with pytest.raises(EngineResponseError) as unmet:
        _route(clean_graph, schema, [always], "off")
    assert "REASONING_VALUE_UNKNOWN" in str(unmet.value)
    assert "low, high" in str(unmet.value), "the refusal names the allowed values"
    with pytest.raises(EngineResponseError, match="REASONING_VALUE_UNKNOWN"):
        _route(clean_graph, schema, [levels], "exact", "extreme")

    # The policy of the tenant allows two values: off and low.
    tight = _policy(
        clean_graph,
        {"route.reasoning_values_allowed": {"type": "integer", "value": 2}},
    )
    assert route([levels], "most", policy=tight) == (levels, "low", "lowered_by_policy")
    with pytest.raises(EngineResponseError, match="REASONING_VALUE_FORBIDDEN"):
        _route(clean_graph, schema, [levels], "exact", "high", tight)

    # A wish of a wrong form is refused.
    for wish, value in (("lots", None), ("most", "high"), ("exact", None)):
        with pytest.raises(EngineResponseError, match="PARAMETER_INVALID"):
            _route(clean_graph, schema, [levels], wish, value)


def _attempt(attempt_id: str, model: str, value: str, end: str, **facts: int) -> dict:
    return {
        "attempt_id": attempt_id,
        "model": model,
        "value": value,
        "end": end,
        **facts,
    }


def _next(
    client: Any,
    schema: dict[str, Any],
    models: list[str],
    attempts: list[dict[str, Any]],
    policy: dict[str, Any] | None = None,
    **limits: int,
) -> tuple[dict[str, Any], dict[str, Any]]:
    params = [
        dc.param("attempts", "text", json.dumps(attempts)),
        dc.param("grade_floor_ppm", "int", 800_000),
    ]
    params += [dc.param(name, "int", value) for name, value in limits.items()]
    request = dc.decide_request(
        TEST_TENANT,
        ("run.attempts", "run_adjustment", "ordinary"),
        dc.declared(
            [
                dc.DeclaredOption(
                    model, numbers={"tier": tier * Q32, "cost_weight": tier * Q32}
                )
                for tier, model in enumerate(models, start=1)
            ]
        ),
        schema,
        policy=policy,
        params=params,
    )
    record = client._send("Decide", {"request": request})["records"][0]
    assert record["answer"]["type"] == "attempts", record["answer"]
    return record["outcome"], record["answer"]["value"]


# spec: MEDULLA-DECISION-ENGINE-R158.8
@pytest.mark.spec("MEDULLA-DECISION-ENGINE-R158.8")
def test_each_bad_end_changes_one_knob_until_the_limit(clean_graph):
    suffix = uuid.uuid4().hex[:8]
    schema = _schema(clean_graph)
    small = _publish_profile(clean_graph, f"a-small-{suffix}", LEVELS)
    large = _publish_profile(clean_graph, f"b-large-{suffix}", LEVELS)
    models = [small, large]

    for end, facts, knob, model, value in (
        ("answered", {"grade_ppm": 400_000}, "higher_value", small, "high"),
        ("check_failed", {}, "higher_value", small, "high"),
        ("person_asks_again", {"grade_ppm": 990_000}, "higher_value", small, "high"),
        ("length", {}, "lower_value", small, "low"),
        ("time", {}, "lower_value", small, "low"),
    ):
        outcome, answer = _next(
            clean_graph, schema, models, [_attempt("t1", small, "medium", end, **facts)]
        )
        assert answer["next"] == {
            "step": "again",
            "knob": knob,
            "after": end,
            "model": model,
            "value": value,
        }
        assert sorted(score["option_id"] for score in outcome["scores"]) == [
            f"model:{model}",
            f"value:{value}",
        ]

    # No value above is left: the model changes and the value stays.
    _, answer = _next(
        clean_graph, schema, models, [_attempt("t1", small, "high", "check_failed")]
    )
    assert (answer["next"]["knob"], answer["next"]["model"]) == ("other_model", large)
    assert answer["next"]["value"] == "high"

    def ended(attempts, policy=None, **limits):
        outcome, answer = _next(
            clean_graph, schema, models, attempts, policy=policy, **limits
        )
        assert outcome["outcome"] == "abstained", outcome
        assert "ATTEMPTS_EXHAUSTED" in json.dumps(outcome["reasons"]), outcome
        return answer["next"]["reason"]

    bad = [
        _attempt(f"t{i}", small, value, "check_failed")
        for i, value in enumerate(("low", "medium", "high"))
    ]
    assert ended(bad) == "attempt_limit"
    assert ended(bad[:1], time_left_ms=10, expected_ms=20) == "time_limit"
    one = _policy(clean_graph, {"attempts.further": {"type": "integer", "value": 1}})
    assert ended(bad[:2], policy=one) == "attempt_limit"
    dear = [_attempt("t1", small, "low", "check_failed", cost_micros=300)]
    assert ended(dear, expected_cost_micros=100) == "cost_limit"

    with pytest.raises(EngineResponseError, match="ATTEMPTS_INVALID"):
        _next(
            clean_graph,
            schema,
            models,
            [_attempt("t1", small, "low", "answered", grade_ppm=1_000_001)],
        )


# spec: MEDULLA-DECISION-ENGINE-R158.9
@pytest.mark.spec("MEDULLA-DECISION-ENGINE-R158.9")
def test_a_worse_second_attempt_does_not_win(clean_graph):
    schema = _schema(clean_graph)
    model = _publish_profile(clean_graph, f"best-{uuid.uuid4().hex[:8]}", LEVELS)

    def best(*attempts):
        return _next(clean_graph, schema, [model], list(attempts))[1].get(
            "best_attempt"
        )

    first = _attempt("t1", model, "medium", "answered", grade_ppm=700_000)
    worse = _attempt("t2", model, "high", "answered", grade_ppm=600_000)
    assert best(first, worse) == "t1"
    ungraded = _attempt("t2", model, "high", "answered")
    assert best(first, ungraded) == "t1"
    cheap = dict(first, attempt_id="t3", cost_micros=5)
    assert best(dict(first, cost_micros=9), cheap) == "t3"
    assert best(ungraded) is None
    outcome, answer = _next(
        clean_graph, schema, [model], [first, dict(worse, grade_ppm=900_000)]
    )
    assert answer == {
        "best_attempt": "t2",
        "next": {"step": "end", "reason": "good_enough"},
    }
    assert [score["option_id"] for score in outcome["scores"]] == ["attempt:t2"]


def _plan(client: Any, schema: dict[str, Any], tasks: list[dict[str, Any]]) -> Any:
    asked = dc.task_plan_request(
        TEST_TENANT,
        "plan-" + uuid.uuid4().hex,
        {
            "tasks": tasks,
            "output_task_id": tasks[-1]["task_id"],
            "max_concurrency": 2,
            "max_steps": len(tasks),
        },
        schema,
    )
    record = client._send("Decide", {"request": asked})["records"][0]
    return record, asked


# spec: MEDULLA-DECISION-ENGINE-R134.111.23
# spec: MEDULLA-DECISION-ENGINE-R134.111.25
@pytest.mark.spec("MEDULLA-DECISION-ENGINE-R134.111.23")
@pytest.mark.spec("MEDULLA-DECISION-ENGINE-R134.111.25")
def test_a_plan_names_its_start_order_and_the_level_of_each_step(clean_graph):
    schema = _schema(clean_graph)
    large = _publish_profile(clean_graph, f"plan-{uuid.uuid4().hex[:8]}", LEVELS)

    def task(task_id: str, deps: list[str], ms: int, **more: Any) -> dict[str, Any]:
        return {
            "task_id": task_id,
            "prompt": f"Do {task_id} with cited evidence.",
            "depends_on": deps,
            "duration_ms": ms,
            "priority_weight": 1,
            **more,
        }

    def tasks(kind: str) -> list[dict[str, Any]]:
        wish = {"wish": {"kind": kind}, "model_profile": large}
        return [
            task("a", [], 10),
            task("b", [], 90, reasoning=wish),
            task("c", [], 40, reasoning={"wish": {"kind": "least"}}),
            task("end", ["a", "b", "c"], 5),
        ]

    record, asked = _plan(clean_graph, schema, tasks("most"))
    plan = dc.verify_task_plan_receipt(record, asked, expected_principal=TEST_AGENT_ID)
    assert plan["start_order"]["basis"] == "durations"
    assert [rank["step_id"] for rank in plan["start_order"]["ranks"]] == [
        "b",
        "c",
        "a",
        "end",
    ]
    levels = {step["task_id"]: step["setting"] for step in plan["reasoning"]}
    assert levels == {
        "b": {"wish": {"kind": "most"}, "value": "high", "reason": "as_wished"},
        # The host named no model for this step, so no value is known for it.
        "c": {"wish": {"kind": "least"}, "reason": "controls_unknown"},
    }
    again, _ = _plan(clean_graph, schema, tasks("most"))
    assert again["answer"]["value"]["plan_digest"] == plan["plan_digest"]
    other, _ = _plan(clean_graph, schema, tasks("off"))
    assert other["answer"]["value"]["plan_digest"] != plan["plan_digest"]
    changed = json.loads(json.dumps(record))
    changed["answer"]["value"]["start_order"]["ranks"].reverse()
    with pytest.raises(ValueError, match="plan digest"):
        dc.verify_task_plan_receipt(changed, asked, expected_principal=TEST_AGENT_ID)

    refused = tasks("most")
    refused[1]["reasoning"]["wish"] = {"kind": "exact", "value": "extreme"}
    with pytest.raises(EngineResponseError) as error:
        _plan(clean_graph, schema, refused)
    assert "REASONING_VALUE_UNKNOWN" in str(error.value)
    assert "step b" in str(error.value)


async def _usage(op: dict[str, Any], scopes: list[str]) -> dict[str, Any]:
    client = await MedullaClient.connect(
        socket_path=os.environ["GRAPH_SERVICE_SOCKET"],
        verified_context=request_context(scopes=scopes),
    )
    try:
        return await dc.DecisionClient(client=client).usage(op)
    finally:
        await client.close()


# spec: MEDULLA-DECISION-ENGINE-R801.10
@pytest.mark.spec("MEDULLA-DECISION-ENGINE-R801.10")
def test_the_ledger_keeps_the_three_settings(clean_graph):
    child = f"reasoning-{uuid.uuid4().hex[:8]}"
    now = int(time.time() * 1000)
    known = {
        "asked": {"kind": "most"},
        "chosen": "high",
        "used": "medium",
        "tokens": 12,
    }

    def record(run: str, **parts: Any) -> dict[str, Any]:
        return dc.usage_record(
            TEST_TENANT, child, "answer", f"{child}-{run}", now, **parts
        )

    good = [
        record("a", reasoning=known, first_word_ms=20),
        record("b", reasoning={"chosen": "low"}),
        record("c"),
    ]
    asyncio.run(_usage(dc.usage_append_op(good), ["usage:write"]))

    def stored() -> dict[str, dict[str, Any]]:
        page = asyncio.run(
            _usage(dc.usage_read_op(now, now, "records"), ["usage:read", "kg:write"])
        )
        return {
            row["run_id"].removeprefix(f"{child}-"): row
            for row in page["records"]
            if row["child_id"] == child
        }

    rows = stored()
    assert rows["a"]["reasoning"] == known
    assert (rows["a"]["first_word_ms"], rows["a"]["latency_ms"]) == (20, 50)
    # What the model did not report is not known; it never reads as zero.
    assert rows["b"]["reasoning"].get("tokens") is None
    assert rows["b"]["reasoning"]["chosen"] == "low"
    assert rows["c"].get("reasoning") is None and rows["c"].get("first_word_ms") is None

    for bad in (
        record("bad", reasoning=dict(known, tokens=21)),
        record("bad", reasoning=dict(known, used="")),
        record("bad", first_word_ms=51),
    ):
        with pytest.raises(EngineResponseError, match="USAGE_REASONING_INVALID"):
            asyncio.run(_usage(dc.usage_append_op([record("d"), bad]), ["usage:write"]))
    assert sorted(stored()) == ["a", "b", "c"], "a refused batch stores nothing"
