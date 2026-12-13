"""MEDULLA-CONTRACT-R083.4: the shard plan and the worker sizing are honest.

The bound tests check that the shard plan over recorded durations is
deterministic, partitions every test into exactly one shard and balances the
shard loads; that an out-of-range shard is refused before any test runs; that
the session engine fixture records its own startup cost (pytest 9 resolves
session-scoped fixtures where a directory conftest's hook does not reach);
and that the xdist worker count never exceeds what the machine memory allows
-- the same shape as the job-count rule of ``scripts/cargo_jobs.sh``.
"""

from __future__ import annotations

import argparse
import time

import pytest
import validate

pytestmark = pytest.mark.no_engine

DURATIONS = {
    "tests/test_a.py::slow": 30.0,
    "tests/test_a.py::mid": 20.0,
    "tests/test_b.py::fast": 5.0,
    "tests/test_b.py::tiny": 1.0,
    "tests/test_c.py::other": 4.0,
}


@pytest.mark.spec("MEDULLA-CONTRACT-R083.4")
def test_the_shard_plan_is_deterministic_and_balances_recorded_durations():
    for total in (2, 3, 5):
        plans = [validate.shard_plan(DURATIONS, i, total) for i in range(1, total + 1)]
        # Deterministic: the same inputs give the same plan on every run.
        again = [validate.shard_plan(DURATIONS, i, total) for i in range(1, total + 1)]
        assert plans == again
        # A partition: every test lands in exactly one shard, none is lost.
        flat = [nodeid for shard in plans for nodeid in shard]
        assert sorted(flat) == sorted(DURATIONS)
        assert len(flat) == len(set(flat))
        # Balanced: the longest-processing-time plan keeps the shard loads
        # within one test's duration of each other on these fixtures.
        loads = [sum(DURATIONS[nodeid] for nodeid in shard) for shard in plans]
        assert max(loads) - min(loads) <= max(DURATIONS.values())

    # Without recorded durations the plan degrades to a stable split of the
    # collected node ids (every collected test still lands in exactly one
    # shard: a partial seed costs the unrecorded tests zero, never drops
    # them).
    nodes = [f"tests/t.py::test_{i}" for i in range(7)]
    assert validate.shard_plan({}, 1, 3, fallback_nodes=nodes) == validate.shard_plan(
        {}, 1, 3, fallback_nodes=list(reversed(nodes))
    )
    flat = [
        nodeid
        for i in (1, 2, 3)
        for nodeid in validate.shard_plan({}, i, 3, fallback_nodes=nodes)
    ]
    assert sorted(flat) == sorted(nodes)


@pytest.mark.spec("MEDULLA-CONTRACT-R083.4")
def test_an_out_of_range_shard_is_refused_before_any_test_runs():
    with pytest.raises(ValueError, match="SHARD_OUT_OF_RANGE"):
        validate.shard_plan(DURATIONS, 0, 3)
    with pytest.raises(ValueError, match="SHARD_OUT_OF_RANGE"):
        validate.shard_plan(DURATIONS, 4, 3)
    with pytest.raises(ValueError, match="SHARD_OUT_OF_RANGE"):
        validate.shard_plan(DURATIONS, 1, 0)
    assert validate.shard_refuses(0, 3)
    assert validate.shard_refuses(4, 3)
    assert not validate.shard_refuses(2, 3)

    # The CLI refuses the same range with its own error.
    parser = validate.build_parser()
    with pytest.raises((argparse.ArgumentTypeError, SystemExit)):
        parser.parse_args(["full", "--shard", "0/3"])
    with pytest.raises((argparse.ArgumentTypeError, SystemExit)):
        parser.parse_args(["full", "--shard", "4/3"])
    assert parser.parse_args(["full", "--shard", "2/3"]).shard == "2/3"


@pytest.mark.spec("MEDULLA-CONTRACT-R083.4")
def test_the_session_engine_fixture_times_its_startup(monkeypatch):
    # pytest 9 resolves session-scoped fixtures at the Session node, whose
    # hook relay does not carry the tests/conftest.py fixture-cost wrapper,
    # so the generic hook never sees the session engine's setup: the fixture
    # times itself, and the capture records the cost under its fixture name
    # (R083.4). The no-engine selection path runs here; the started-engine
    # path records through the same helper on the lane hosts.
    import types

    import conftest

    monkeypatch.setattr(conftest, "_FIXTURE_COSTS", {})
    monkeypatch.setattr(conftest, "selection_needs_engine", lambda items: False)
    request = types.SimpleNamespace(session=types.SimpleNamespace(items=()))
    runner = conftest.start_medulla_server.__wrapped__
    generator = runner(request=request, tmp_path_factory=None)
    assert next(generator) is None
    record = conftest._FIXTURE_COSTS["start_medulla_server"]
    assert record["count"] == 1
    assert record["seconds"] >= 0.0

    # The helper accumulates per worker process: a second startup adds to
    # the same record instead of replacing it.
    conftest._record_session_engine_cost(time.monotonic() - 1.5)
    assert conftest._FIXTURE_COSTS["start_medulla_server"]["count"] == 2
    assert conftest._FIXTURE_COSTS["start_medulla_server"]["seconds"] >= 1.5

    # With the capture off (no MEDULLA_FIXTURE_COST_DIR), the helper is inert.
    monkeypatch.setattr(conftest, "_FIXTURE_COSTS", None)
    conftest._record_session_engine_cost(0.0)  # must not raise


@pytest.mark.spec("MEDULLA-CONTRACT-R083.4")
def test_the_worker_count_fits_the_machine_memory():
    # The memory rule of R074.6 shape: workers = max(1, min(cpus,
    # floor((ram - reserve) / per_worker))).
    assert validate.xdist_workers(22.0, 8) == 6  # (22 - 3) // 3
    assert validate.xdist_workers(8.0, 16) == 1  # memory, not cpus, binds
    assert validate.xdist_workers(64.0, 2) == 2  # cpus, not memory, binds
    assert validate.xdist_workers(3.0, 8) == 1  # a full machine still gets one

    for ram in (4.0, 8.0, 16.0, 22.0, 64.0, 256.0):
        for cpus in (1, 2, 8, 64):
            workers = validate.xdist_workers(ram, cpus)
            assert workers >= 1
            assert workers <= cpus
            assert workers * 3.0 + 3.0 <= ram or workers == 1

    with pytest.raises(ValueError):
        validate.xdist_workers(0.0, 8)
    with pytest.raises(ValueError):
        validate.xdist_workers(8.0, 0)
