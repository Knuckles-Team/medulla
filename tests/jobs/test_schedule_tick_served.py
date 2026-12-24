"""Served schedule tick: one fire per window, only on the leader.

spec: MEDULLA-PLACEMENT-R751.753

The executor tick task reads the `Schedule` nodes of a graph and fires each due
window once, but only while it holds the leader lease record of the graph. A
rival engine that holds a live lease keeps this engine from submitting; once the
rival's lease lapses this engine takes it over with a higher fence and
acknowledges one `ScheduleTick` node per window.
"""

import time
import uuid

import pytest

from medulla.client import EngineResponseError

LEASE = "leader_lease:schedules"
GRAPH = "__commons__"
EVERY_MS = 2_000


def _ticks(client) -> dict[str, dict]:
    ids = [row[0] for row in client.nodes.list() if row[0].startswith("schedule-tick:")]
    return {node_id: client.nodes.properties(node_id) for node_id in ids}


def _wait_for(predicate, timeout_s: float):
    deadline = time.time() + timeout_s
    while time.time() < deadline:
        found = predicate()
        if found:
            return found
        time.sleep(0.5)
    return predicate()


@pytest.mark.spec("MEDULLA-PLACEMENT-R751.753")
# Two engines contend for the leader lease; only the leader submits, once per window.
def test_tick_runs_once_per_window_on_leader(clean_graph):
    name = f"tick-{uuid.uuid4().hex[:8]}"
    now_ms = int(time.time() * 1000)
    rival = {
        "type": "LeaderLease",
        "state": "held",
        "holder": "rival-engine",
        "fence": 7,
        "revision": 1,
        "expires_ms": now_ms + 600_000,
    }
    clean_graph.lifecycle.batch_update(
        [{"op": "upsert_node", "id": LEASE, "properties": rival}]
    )
    clean_graph.jobs.schedule_create(
        GRAPH,
        name,
        {"interval": {"every_ms": EVERY_MS, "start_ms": now_ms}},
        "association.refresh",
    )

    # The rival leads: windows come due and this engine submits nothing.
    time.sleep(2 * EVERY_MS / 1000 + 2)
    assert _ticks(clean_graph) == {}
    assert clean_graph.nodes.properties(LEASE)["holder"] == "rival-engine"

    # The rival's lease lapses: this engine takes the lease with a higher fence.
    clean_graph.lifecycle.batch_update(
        [
            {
                "op": "upsert_node",
                "id": LEASE,
                "properties": {**rival, "revision": 2, "expires_ms": 1},
            }
        ]
    )
    ticks = _wait_for(lambda: _ticks(clean_graph), 20)
    assert ticks, "the new leader fires the due windows"
    time.sleep(EVERY_MS / 1000 * 2 + 1)
    ticks = _ticks(clean_graph)

    lease = clean_graph.nodes.properties(LEASE)
    assert lease["holder"] != "rival-engine"
    assert lease["fence"] > 7
    windows = sorted(props["window_start_ms"] for props in ticks.values())
    # One tick per window: interval-aligned, none twice, none skipped.
    assert len(windows) == len(set(windows))
    assert all((w - now_ms) % EVERY_MS == 0 for w in windows)
    assert windows == [windows[0] + EVERY_MS * i for i in range(len(windows))]
    assert {props["host"] for props in ticks.values()} == {lease["holder"]}
    assert all(props["schedule"] == name for props in ticks.values())


@pytest.mark.spec("MEDULLA-PLACEMENT-R751.754")
def test_a_one_shot_whose_time_is_over_is_refused(clean_graph):
    """Create and an update to such a time refuse; the stored schedule stays."""
    name = f"over-{uuid.uuid4().hex[:8]}"
    now_ms = int(time.time() * 1000)
    over = {"one_shot": {"at_ms": now_ms - 1_000}}
    later = {"one_shot": {"at_ms": now_ms + 10**9}}
    with pytest.raises(EngineResponseError, match="INVALID_SCHEDULE"):
        clean_graph.jobs.schedule_create(GRAPH, name, over, "association.refresh")
    clean_graph.jobs.schedule_create(GRAPH, name, later, "association.refresh")
    with pytest.raises(EngineResponseError, match="INVALID_SCHEDULE"):
        clean_graph.jobs.schedule_update(GRAPH, name, over, "association.refresh")
    assert clean_graph.jobs.schedule_get(GRAPH, name)["spec"] == later
    clean_graph.jobs.schedule_delete(GRAPH, name)


@pytest.mark.spec("MEDULLA-PLACEMENT-R751.757")
def test_an_accepted_one_shot_fires_exactly_once(clean_graph):
    """Its time may pass while it is stored: each accepted one still fires once."""
    accepted = {}
    for wait_ms in (1, 5, 10, 20, 40, 80, 160, 320, 640, 1_280):
        name = f"once-{wait_ms}-{uuid.uuid4().hex[:8]}"
        at_ms = int(time.time() * 1000) + wait_ms
        spec = {"one_shot": {"at_ms": at_ms}}
        try:
            clean_graph.jobs.schedule_create(GRAPH, name, spec, "association.refresh")
        except EngineResponseError as error:
            assert "INVALID_SCHEDULE" in str(error)
        else:
            accepted[name] = at_ms
    assert accepted

    def outcomes() -> dict[str, list]:
        found: dict[str, list] = {name: [] for name in accepted}
        for tick in _ticks(clean_graph).values():
            if tick["schedule"] in found:
                found[tick["schedule"]].append(
                    (tick["window_start_ms"], tick["outcome"])
                )
        return found

    _wait_for(lambda: all(outcomes().values()), 20)
    time.sleep(2.5)
    assert outcomes() == {name: [(at, "fired")] for name, at in accepted.items()}
