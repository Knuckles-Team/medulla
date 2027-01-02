"""MEDULLA-SDLC-R033.4: the hosted Python suite runs in parts with one verdict.

The parts run the real ``tests/conftest.py`` over a small suite; a stand-in for the
server binary only names its build features.
"""

from __future__ import annotations

import json
import os
import shutil
import subprocess
import sys
from pathlib import Path

import pytest
import suite_results
import validate
import yaml

REPO = Path(__file__).resolve().parents[1]
WORKFLOW = REPO / ".github/workflows/ci.yml"
PARTS = 2
SUITE = """
import os
import subprocess
import sys

import pytest

pytestmark = pytest.mark.no_engine


@pytest.mark.parametrize("n", range(6))
def test_ok(n):
    assert "MEDULLA_TEST_SHARD" not in os.environ
    assert "MEDULLA_SUITE_RESULTS" not in os.environ


def test_wrong():
    assert 1 == 2, "first line\\nmiddle\\nlast line"


@pytest.fixture
def broken():
    raise RuntimeError("no fixture")


def test_setup(broken):
    pass


@pytest.mark.skip(reason="not here")
def test_skipped():
    pass


@pytest.mark.engine_feature("object-store")
def test_with():
    pass


@pytest.mark.engine_feature("object-store", present=False)
def test_without():
    pass
"""
pytestmark = pytest.mark.no_engine


def _run_part(root: Path, index: int, *options: str, suite: str = SUITE):
    root.mkdir(exist_ok=True)
    (root / "test_small.py").write_text(suite)
    shutil.copy(REPO / "pyproject.toml", root / "pyproject.toml")
    server = root / "medulla-server"
    server.write_text("#!/bin/sh\necho object-store full\n")
    server.chmod(0o755)
    path = os.pathsep.join(str(REPO / p) for p in ("tests", "scripts", ""))
    return subprocess.run(
        [sys.executable, "-m", "pytest", "-p", "conftest", "-q", *options, str(root)],
        cwd=root,
        capture_output=True,
        text=True,
        timeout=300,
        env={
            **os.environ,
            "PYTHONPATH": path,
            "MEDULLA_TEST_BINARY": str(server),
            "MEDULLA_TEST_SHARD": f"{index}/{PARTS}",
            suite_results.ENVIRONMENT: str(root / "results" / f"part-{index}"),
        },
    )


@pytest.mark.spec("MEDULLA-SDLC-R033.4")
@pytest.mark.parametrize("options", [("-n", "1"), ()], ids=["worker", "alone"])
def test_a_failure_keeps_what_its_server_wrote(tmp_path, options) -> None:
    suite = """
import pytest

pytestmark = pytest.mark.no_engine


def test_server_panics(tmp_path):
    (tmp_path / "quiet.log").write_text("")
    lines = ["thread 'w' panicked at src/a.rs:7:5:", "no row"] + ["later"] * 50
    (tmp_path / "engine.log").write_text("\\n".join(lines))
    assert False
"""
    _run_part(tmp_path / "run", 1, *options, suite=suite)
    verdicts = tmp_path / "run/results/part-1" / suite_results.VERDICTS
    (failed,) = [
        told
        for told in map(json.loads, verdicts.read_text().splitlines())
        if told["outcome"] == "failed"
    ]
    assert "panicked at src/a.rs:7:5:\nno row\nlater" in failed["server"]
    assert failed["server"].count("later") == suite_results.LOG_TAIL + 1


@pytest.fixture(scope="module")
def both(tmp_path_factory) -> tuple[Path, str]:
    """Two parts of one suite: one with workers as in CI, one without."""

    root = tmp_path_factory.mktemp("suite") / "run"
    told = "".join(
        _run_part(root, index, *options).stdout
        for index, options in ((1, ("-n", "2")), (2, ()))
    )
    return root / "results", told


@pytest.fixture
def results(both, tmp_path) -> Path:
    return Path(shutil.copytree(both[0], tmp_path / "results"))


def _edit(results: Path, part: int, change) -> None:
    path = results / f"part-{part}" / suite_results.COLLECTED
    told = json.loads(path.read_text())
    change(told)
    path.write_text(json.dumps(told))


@pytest.mark.spec("MEDULLA-SDLC-R033.4")
def test_each_failure_is_named_when_it_happens(both) -> None:
    _, told = both
    wrong = "test_small.py::test_wrong - test_small.py:"
    assert f"FAILED {wrong}" in told
    line = next(line for line in told.splitlines() if f"FAILED {wrong}" in line)
    assert "AssertionError: first line ... " in line
    assert "ERROR test_small.py::test_setup - " in told
    assert "RuntimeError: no fixture" in told
    # Before the report at the end, which a part that is cut off never prints.
    assert told.index("RuntimeError: no fixture") < told.index("short test summary")


@pytest.mark.spec("MEDULLA-SDLC-R033.4")
def test_the_joined_verdict_names_failures_and_tests_of_a_feature(
    results, capsys
) -> None:
    assert suite_results.join(results, PARTS) == 1
    told = capsys.readouterr().out
    assert "Incomplete: 0" in told
    assert "Failures: 2" in told
    assert "FAILED test_small.py::test_wrong" in told
    assert "ERROR test_small.py::test_setup" in told
    assert "test_small.py::test_with: passed" in told
    assert "without that feature: 1\n  test_small.py::test_without" in told


@pytest.mark.spec("MEDULLA-SDLC-R033.4")
def test_a_complete_suite_without_a_failure_is_green(tmp_path, capsys) -> None:
    suite = SUITE.replace("1 == 2", "True").replace("raise RuntimeError", "str")
    for index in (1, 2):
        done = _run_part(tmp_path / "run", index, suite=suite)
        assert done.returncode == 0, done.stdout + done.stderr
        part = tmp_path / "run/results" / f"part-{index}"
        assert suite_results.main(["part", str(part)]) == 0
    told = ["join", str(tmp_path / "run/results"), "--parts", "2"]
    assert suite_results.main(told) == 0, capsys.readouterr().out


@pytest.mark.spec("MEDULLA-SDLC-R033.4")
def test_a_part_that_is_cut_off_is_red_and_says_so(results, capsys) -> None:
    part = results / "part-1"
    (part / suite_results.FINISHED).unlink()
    with open(part / suite_results.VERDICTS, "a") as handle:
        handle.write('{"nodeid": "test_small.py::test_hangs", "outcome": "started"}\n')
        handle.write('{"nodeid": "test_sm')
    assert suite_results.main(["part", str(part)]) == 1
    told = capsys.readouterr().out
    assert "::error title=Python suite incomplete::SUITE_INCOMPLETE: part-1 was" in told
    assert "running at that time: test_small.py::test_hangs" in told
    assert suite_results.join(results, PARTS) == 1
    assert "part-1 was cut off after" in capsys.readouterr().out


@pytest.mark.spec("MEDULLA-SDLC-R033.4")
def test_a_part_without_a_result_is_red(results, capsys) -> None:
    shutil.rmtree(results / "part-2")
    assert suite_results.join(results, PARTS) == 1
    assert "part-2 left no result" in capsys.readouterr().out


@pytest.mark.spec("MEDULLA-SDLC-R033.4")
def test_a_collection_error_is_red(tmp_path, capsys) -> None:
    for index, options in ((1, ("-n", "1")), (2, ())):
        done = _run_part(tmp_path / "run", index, *options, suite="import nowhere\n")
        assert "No module named 'nowhere'" in done.stdout
    assert suite_results.join(tmp_path / "run/results", PARTS) == 1
    assert "ERROR test_small.py" in capsys.readouterr().out


@pytest.mark.spec("MEDULLA-SDLC-R033.4")
@pytest.mark.parametrize(
    ("change", "problem"),
    [
        (lambda told: told["selected"].pop(), "no part holds test_small.py::"),
        (
            lambda told: told["selected"].append("test_small.py::test_new"),
            "gave no verdict for test_small.py::test_new",
        ),
        (
            lambda told: told["collected"].update({"test_small.py::test_new": False}),
            "collected other tests than part-1: test_small.py::test_new",
        ),
        (lambda told: told.update(shard="1/3"), "ran shard '1/3'"),
    ],
)
def test_what_the_parts_leave_out_is_red(results, capsys, change, problem) -> None:
    _edit(results, 2, change)
    assert suite_results.join(results, PARTS) == 1
    told = capsys.readouterr().out
    assert problem in told
    assert "SUITE_INCOMPLETE" in told


@pytest.mark.spec("MEDULLA-SDLC-R033.4")
def test_a_test_in_two_parts_or_skipped_despite_the_feature_is_red(
    results, capsys
) -> None:
    first = json.loads((results / "part-1" / suite_results.COLLECTED).read_text())
    second = json.loads((results / "part-2" / suite_results.COLLECTED).read_text())
    _edit(results, 2, lambda told: told["selected"].append(first["selected"][0]))
    skipped = "test_small.py::test_skipped"
    holder = 1 if skipped in first["selected"] else 2
    assert skipped in (first["selected"] + second["selected"])
    _edit(results, holder, lambda told: told["needs_feature"].append(skipped))
    assert suite_results.join(results, PARTS) == 1
    told = capsys.readouterr().out
    assert f"more than one part holds {first['selected'][0]}" in told
    assert f"and skipped {skipped}" in told


@pytest.mark.spec("MEDULLA-CONTRACT-R083.4")
def test_tests_without_a_recorded_time_are_shared_out_evenly() -> None:
    nodes = [f"tests/t.py::test_{n:04}" for n in range(1001)]
    for durations in ({}, {nodes[0]: 30.0, nodes[1]: 2.0}):
        sizes = [
            len(validate.shard_plan(durations, i, 4, fallback_nodes=nodes))
            for i in (1, 2, 3, 4)
        ]
        assert sum(sizes) == len(nodes)
        assert max(sizes) - min(sizes) <= 2


@pytest.mark.spec("MEDULLA-SDLC-R033.4")
def test_the_workflow_joins_as_many_parts_as_it_runs() -> None:
    jobs = yaml.safe_load(WORKFLOW.read_text(encoding="utf-8"))["jobs"]
    suite, verdict = jobs["python-suite"], jobs["python-suite-verdict"]
    parts = suite["strategy"]["matrix"]["part"]
    assert parts == list(range(1, len(parts) + 1))
    assert suite["strategy"]["fail-fast"] is False
    steps = {step.get("name"): step for step in suite["steps"]}
    test = next(step for name, step in steps.items() if str(name).startswith("Test ("))
    assert test["env"]["MEDULLA_TEST_SHARD"] == (
        "${{ matrix.part }}/${{ strategy.job-total }}"
    )
    # The step is cut before the job is, so that the cut is a failure.
    assert test["timeout-minutes"] < 90
    for name in ("Say whether this part was cut off", "Keep the results of this part"):
        assert steps[name]["if"] == "always()"
        assert suite["steps"].index(steps[name]) > suite["steps"].index(test)
    assert verdict["name"] == "Python suite (tests/)"
    assert verdict["if"] == "always() && needs.changes.outputs.code == 'true'"
    assert verdict["steps"][-1]["run"] == (
        "python3 scripts/suite_results.py join python-suite-results "
        f"--parts {len(parts)}"
    )
    for name in ("ci-required", "engine-main-wheel"):
        assert "python-suite-verdict" in jobs[name]["needs"]
