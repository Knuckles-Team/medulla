"""MEDULLA-DECISION-ENGINE-R902: a commit appends one decision observer event.

The decision is sealed by a served `Decide` and committed through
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

from _decision_resident_fixture import publish
from conftest import TEST_TENANT
from sdlc.test_task_dispatch_served import (  # noqa: F401
    authenticated_plan_client,
)

from medulla import decision_client as dc
from medulla import decision_stat as ds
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
        # A `route` question over one declared option. The observer feed watches
        # the commit, not the question kind; the route record is the committable
        # kind the L1 proof commits — a task plan is the one evaluate-only record
        # the commit path refuses (its score replay does not exist, R902's commit
        # contract).
        pin = publish(
            client,
            "observer-schema-" + suffix,
            "feature_schema",
            ds.feature_schema_body([ds.feature("score", ds.number("score"))]),
        )
        request = dc.decide_request(
            TEST_TENANT,
            (f"q:r902-{suffix}", "route", "ordinary"),
            dc.declared([dc.DeclaredOption("observer-option", numbers={"score": 0})]),
            pin,
        )
        record = client._send("Decide", {"request": request})["records"][0]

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
