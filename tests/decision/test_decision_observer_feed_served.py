"""MEDULLA-DECISION-ENGINE-R902: a commit appends one decision observer event.

The decision is sealed by a served `Decide` (`TaskPlan`) and committed through
`DecisionLog`. The tenant observer log then holds exactly one `decision` event for
it: its subject is the record, its state is `committed` or `abstained`, and its
attributes name the decision, the option count and the policy, with no option text.
"""

from __future__ import annotations

import sys
import time
import uuid
from pathlib import Path

import pytest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "decide"))

from _decision_resident_fixture import publish, schema_body
from sdlc.test_task_dispatch_served import (  # noqa: F401
    _decide,
    _edge,
    _node,
    authenticated_plan_client,
)

from medulla.decision_client import commit_op

pytestmark = pytest.mark.no_engine  # The test owns its authenticated engine.


def _decision_events(client, after_seq: int) -> list[dict]:
    """The decision events after a sequence, polled while the feed drains."""
    deadline = time.monotonic() + 30
    while True:
        page = client.events.list(kinds=["decision"], after_seq=after_seq)
        if page["events"] or time.monotonic() > deadline:
            return page["events"]
        time.sleep(0.5)


@pytest.mark.spec("MEDULLA-DECISION-ENGINE-R902")
def test_a_commit_appends_one_decision_event(authenticated_plan_client) -> None:  # noqa: F811
    client = authenticated_plan_client
    try:
        suffix = uuid.uuid4().hex[:8]
        repo, row = f"repo-{suffix}", "DEMO-R001"
        requirement = f"requirement:{repo}:{row}"
        plan = f"plansection:{repo}:specs/a/plan.md#{row}"
        _node(client, requirement, {"type": "Requirement", "text": f"Serve {row}."})
        _node(
            client,
            plan,
            {
                "type": "PlanSection",
                "title": "Plan",
                "start_line": "3",
                "text": "Plan.",
            },
        )
        _edge(client, plan, requirement, "covers")
        pin = publish(client, "observer-schema-" + suffix, "feed_schema", schema_body())
        record = _decide(client, pin, repo, row)

        before = client.events.list(kinds=["decision"])
        baseline = max((e["seq"] for e in before["events"]), default=0)
        committed = client._send("DecisionLog", {"op": commit_op(record)})
        events = _decision_events(client, baseline)

        assert len(events) == 1, events
        event = events[0]
        assert event["kind"] == "decision"
        assert event["state"] in {"committed", "abstained"}
        assert (
            event["subject"] == f"urn:medulla:decision-record:{committed['record_id']}"
        )
        assert event["attrs"]["decision_id"] == committed["record_id"]
        assert int(event["attrs"]["options"]) >= 1
        assert event["attrs"]["policy"]
        # The event holds the decision id, option count and policy only.
        assert set(event["attrs"]) == {"decision_id", "options", "policy"}

        # A replay of the same commit is not a new decision.
        client._send("DecisionLog", {"op": commit_op(record)})
        time.sleep(2)
        again = client.events.list(kinds=["decision"], after_seq=baseline)
        assert len(again["events"]) == 1, again
    finally:
        client.close()
