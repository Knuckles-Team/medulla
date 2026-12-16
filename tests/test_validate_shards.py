"""MEDULLA-CONTRACT-R083.4: the sharded full run splits honestly and merges.

``full --shards n`` spreads one tree over the lane runner's hosts. These
bound tests prove the pieces that make the split safe: the shard plan
covers every collected test even when the recorded durations name only the
slowest ones (a partial seed never drops a test); the generated per-shard
step list gives each host its own nextest partition of the tree's one archive
and its own pytest shard, with the gate steps on the first shard only, and a
deep seed rides the steps in argv-safe chunks; and the merge reads the
returned shard results into one verdict that is green only when every step
and every test passed, refuses overlapping shards, keeps the worktree
byte-identical to the tree the verdict is keyed by, and fetches a second
run's captures over the first run's — a verdict is never keyed to the
wrong run's junit.
"""

from __future__ import annotations

import json
import shlex
import subprocess

import pytest
import validate

pytestmark = pytest.mark.no_engine

SEED = {
    "tests/test_a.py::slow_one": 30.0,
    "tests/test_a.py::slow_two": 20.0,
    "tests/test_b.py::slow_three": 10.0,
}
COLLECTED = SEED.keys() | {
    "tests/test_c.py::t1",
    "tests/test_c.py::t2",
    "tests/test_c.py::t3",
    "tests/test_c.py::t4",
    "tests/test_c.py::t5",
    "tests/test_c.py::t6",
    "tests/test_c.py::t7",
    "tests/test_c.py::t8",
    "tests/test_c.py::t9",
    "tests/test_c.py::t10",
}


@pytest.mark.spec("MEDULLA-CONTRACT-R083.4")
def test_a_partial_seed_shards_every_collected_test_exactly_once(tmp_path):
    # A seed naming only the slowest tests of an earlier run: every collected
    # test still lands in exactly one shard, none is lost and none doubles.
    for total in (2, 3, 4):
        plans = [
            validate.shard_plan(SEED, i, total, fallback_nodes=sorted(COLLECTED))
            for i in range(1, total + 1)
        ]
        again = [
            validate.shard_plan(SEED, i, total, fallback_nodes=sorted(COLLECTED))
            for i in range(1, total + 1)
        ]
        assert plans == again
        flat = [nodeid for shard in plans for nodeid in shard]
        assert sorted(flat) == sorted(COLLECTED)
        assert len(flat) == len(set(flat))
        # The slowest tests spread: no shard's recorded load exceeds the
        # slowest single test plus the least-loaded shard's load.
        loads = [sum(SEED.get(nodeid, 0.0) for nodeid in shard) for shard in plans]
        assert max(loads) - min(loads) <= max(SEED.values())

    # With no durations at all the plan is a stable split of the collected
    # node ids, order-independent and complete.
    nodes = sorted(COLLECTED)
    plans = [validate.shard_plan({}, i, 3, fallback_nodes=nodes) for i in (1, 2, 3)]
    assert plans == [
        validate.shard_plan({}, i, 3, fallback_nodes=list(reversed(nodes)))
        for i in (1, 2, 3)
    ]
    flat = [nodeid for shard in plans for nodeid in shard]
    assert sorted(flat) == nodes

    # The seed loader reads a pytest durations block (phases sum per node id)
    # and a JSON map; an unreadable file is an empty seed, never a refusal.
    block = tmp_path / "durations.txt"
    block.write_text(
        "================ slowest 3 durations ================\n"
        "60.50s call     tests/test_x.py::test_a\n"
        "5.00s teardown tests/test_x.py::test_a\n"
        "2.00s call     tests/test_y.py::test_b\n"
    )
    assert validate.load_durations_seed(block) == {
        "tests/test_x.py::test_a": 65.5,
        "tests/test_y.py::test_b": 2.0,
    }
    mapping = tmp_path / "durations.json"
    mapping.write_text(json.dumps({"tests/test_x.py::test_a": 65.5}))
    assert validate.load_durations_seed(mapping) == {"tests/test_x.py::test_a": 65.5}
    assert validate.load_durations_seed(tmp_path / "absent.txt") == {}
    broken = tmp_path / "broken.json"
    broken.write_text("{not json")
    assert validate.load_durations_seed(broken) == {}


def _junit(tests: list[tuple[str, str]]) -> str:
    """One junit XML string: (name, status) pairs; status "" passes."""

    cases = []
    for name, status in tests:
        head = (
            f'<testcase classname="t" file="tests/test_x.py" name="{name}" time="1.0"'
        )
        if status == "passed":
            cases.append(head + "/>")
        elif status == "failed":
            cases.append(head + "><failure>boom</failure></testcase>")
        else:
            cases.append(head + "><error>boom</error></testcase>")
    return (
        '<?xml version="1.0" encoding="utf-8"?>'
        "<testsuite>" + "".join(cases) + "</testsuite>"
    )


def _shard(index: int, tests: list[tuple[str, str]], *, exit_code: int = 0) -> dict:
    return {
        "index": index,
        "results": [{"label": "pytest", "exit": exit_code}],
        "pytest_records": validate.parse_junit(_junit(tests)),
        "nextest_records": [],
        "methods": [],
        "fixture_costs": {},
        "problems": [],
    }


@pytest.mark.spec("MEDULLA-CONTRACT-R083.4")
def test_the_shard_step_plan_gives_each_host_its_partition_and_shard():
    first = validate.shard_step_plan(
        "abc123",
        1,
        3,
        gate=["gates=echo gates"],
        setup=["venv=echo venv"],
        pytest_prep=["export MEDULLA_TEST_BINARY=/built/server"],
        pytest_bin="../venv/bin/python",
        pytest_path="tests/",
        pytest_extra=[],
        workers=2,
        packages=[],
        archive_flags=["--workspace", "--all-features"],
        test_threads=4,
        seed={"tests/test_x.py::test_a": 65.54},
        skip_nextest=False,
        skip_pytest=False,
    )
    # The gate steps run on the first shard only; the setup steps on every.
    assert first[0] == "gates=echo gates"
    assert "venv=echo venv" in first
    nextest = next(step for label, step in _split(first) if label == "nextest")
    pytest_step = next(step for label, step in _split(first) if label == "pytest")
    # nextest: archive once per tree SHA, then only this shard's partition.
    assert "cargo nextest archive" in nextest
    assert "../../nextest-abc123.tar.zst" in nextest
    # The part file keeps the .tar.zst extension (nextest detects the format
    # from the name) and the junit move keeps the run's exit code.
    assert "nextest-abc123.part1.tar.zst" in nextest
    assert "exit $rc" in nextest
    assert "--partition 1/3" in nextest
    assert "--no-tests=error" in nextest
    assert ".validate/capture-abc123/shard-1-of-3/nextest-junit.xml" in nextest
    # pytest: this shard's env, the seed file, the junit destination.
    assert "MEDULLA_TEST_SHARD=1/3" in pytest_step
    assert (
        "MEDULLA_SHARD_DURATIONS=.validate/capture-abc123/shard-1-of-3/shard-durations.json"
        in pytest_step
    )
    assert (
        "--junitxml=.validate/capture-abc123/shard-1-of-3/pytest-junit.xml"
        in pytest_step
    )
    assert "-n 2" in pytest_step
    assert "--durations=100" in pytest_step
    assert "-p no:cacheprovider" in pytest_step
    assert "../venv/bin/python -m pytest tests/" in pytest_step
    assert "export MEDULLA_TEST_BINARY=/built/server" in pytest_step
    assert json.dumps({"tests/test_x.py::test_a": 65.54}, sort_keys=True) in pytest_step

    second = validate.shard_step_plan(
        "abc123",
        2,
        3,
        gate=["gates=echo gates"],
        setup=[],
        pytest_prep=[],
        pytest_bin="python3",
        pytest_path="tests/",
        pytest_extra=[],
        workers=None,
        packages=["medulla-core"],
        archive_flags=["--workspace"],
        test_threads=4,
        seed=None,
        skip_nextest=False,
        skip_pytest=False,
    )
    # The second shard's host runs no gate steps and its own partition/shard.
    assert not any(label == "gates" for label, _ in _split(second))
    nextest2 = next(step for label, step in _split(second) if label == "nextest")
    pytest2 = next(step for label, step in _split(second) if label == "pytest")
    assert "--partition 2/3" in nextest2
    assert "nextest-abc123.part2.tar.zst" in nextest2
    assert "-p medulla-core" in nextest2
    assert "MEDULLA_TEST_SHARD=2/3" in pytest2
    assert "-n " not in pytest2
    assert "printf '%s'" not in pytest2  # no seed: no seed file written

    # The suite-scope flags drop their suite entirely.
    only_pytest = validate.shard_step_plan(
        "abc123",
        1,
        2,
        gate=[],
        setup=[],
        pytest_prep=[],
        pytest_bin="python3",
        pytest_path="tests/",
        pytest_extra=[],
        workers=None,
        packages=[],
        archive_flags=[],
        test_threads=4,
        seed=None,
        skip_nextest=True,
        skip_pytest=False,
    )
    assert all(label != "nextest" for label, _ in _split(only_pytest))
    only_nextest = validate.shard_step_plan(
        "abc123",
        1,
        2,
        gate=[],
        setup=[],
        pytest_prep=[],
        pytest_bin="python3",
        pytest_path="tests/",
        pytest_extra=[],
        workers=None,
        packages=[],
        archive_flags=[],
        test_threads=4,
        seed=None,
        skip_nextest=False,
        skip_pytest=True,
    )
    assert all(label != "pytest" for label, _ in _split(only_nextest))


@pytest.mark.spec("MEDULLA-CONTRACT-R083.4")
def test_a_deep_seed_rides_the_shard_steps_in_argv_safe_chunks():
    # A mature store's durations (thousands of tests) overflow one argv
    # element -- the kernel's MAX_ARG_STRLEN, 128 KiB -- so the plan must
    # not try to ride the payload inline on the pytest step: each chunk is
    # its own step, appended in order before the pytest step reads the
    # durations file.
    seed = {f"tests/test_deep.py::test_{i:05d}": 1.25 + i / 1000 for i in range(6000)}
    steps = validate.shard_step_plan(
        "abc123",
        1,
        1,
        gate=[],
        setup=[],
        pytest_prep=[],
        pytest_bin="python3",
        pytest_path="tests/",
        pytest_extra=[],
        workers=None,
        packages=[],
        archive_flags=[],
        test_threads=4,
        seed=seed,
        skip_nextest=True,
        skip_pytest=False,
    )
    pairs = _split(steps)
    seed_pairs = [
        (label, command) for label, command in pairs if label.startswith("seed-")
    ]
    assert seed_pairs, "a deep seed must be chunked, not stuffed inline"
    # Every step is one argv element: under the kernel's per-argument limit.
    for step in steps:
        assert len(step.encode()) < validate.SEED_ARG_LIMIT
    # The chunks reassemble, in step order, into exactly the seed payload.
    chunks = []
    for index, (_, command) in enumerate(seed_pairs):
        words = shlex.split(command)
        chunks.append(words[words.index("%s") + 1])
        # The first chunk creates the capture directory and truncates the
        # file; the rest append.
        assert ("&&" in words) == (index == 0)
        assert (">>" in words) == (index != 0)
    assert "".join(chunks) == json.dumps(seed, sort_keys=True)
    # The pytest step still reads the durations file the chunks assembled,
    # and no longer carries the payload itself.
    pytest_step = next(command for label, command in pairs if label == "pytest")
    assert "printf '%s'" not in pytest_step
    assert (
        "MEDULLA_SHARD_DURATIONS=.validate/capture-abc123/shard-1-of-1/"
        "shard-durations.json" in pytest_step
    )


def _split(steps: list[str]) -> list[tuple[str, str]]:
    """(label, command) pairs of ``label=command`` step strings."""

    pairs = []
    for step in steps:
        label, _, command = step.partition("=")
        pairs.append((label, command))
    return pairs


@pytest.mark.spec("MEDULLA-CONTRACT-R083.4")
def test_the_merge_reads_the_shard_results_into_one_verdict(tmp_path):
    # Every step green and every test passing: one green verdict, one entry.
    shards = [
        _shard(1, [("test_one", "passed"), ("test_two", "passed")]),
        _shard(2, [("test_three", "passed")]),
    ]
    verdict, entry = validate.merge_shard_results("abc123", 2, shards)
    assert verdict == 0
    assert entry["tree_sha"] == "abc123"
    assert entry["pytest"]["status"] == "passed"
    assert len(entry["pytest"]["tests"]) == 3
    assert entry["sharded"]["total"] == 2

    # A failing test in one shard fails the merged verdict.
    shards = [
        _shard(1, [("test_one", "passed")]),
        _shard(2, [("test_two", "failed")]),
    ]
    verdict, entry = validate.merge_shard_results("abc123", 2, shards)
    assert verdict == 1
    assert entry["pytest"]["status"] == "failed"

    # A step that exited non-zero fails the verdict even with no test records.
    shards = [_shard(1, [("test_one", "passed")], exit_code=3)]
    verdict, _ = validate.merge_shard_results("abc123", 1, shards)
    assert verdict == 1

    # A node id in two shards means the split lied: refuse with 2.
    shards = [
        _shard(1, [("test_one", "passed")]),
        _shard(2, [("test_one", "passed")]),
    ]
    verdict, _ = validate.merge_shard_results("abc123", 2, shards)
    assert verdict == 2

    # A shard whose junit never came home fails the verdict.
    shards = [
        _shard(1, [("test_one", "passed")]),
        {
            "index": 2,
            "results": [],
            "problems": ["the pytest junit file was not returned"],
        },
    ]
    verdict, _ = validate.merge_shard_results("abc123", 2, shards)
    assert verdict == 1

    # The method log and the fixture costs merge across shards.
    shards = [
        {
            "index": 1,
            "results": [],
            "pytest_records": validate.parse_junit(_junit([("test_one", "passed")])),
            "nextest_records": [],
            "methods": [
                json.dumps({"nodeid": "tests/test_x.py::test_one", "method": "Query"})
            ],
            "fixture_costs": {"engine": {"seconds": 2.0, "count": 1}},
            "problems": [],
        },
        {
            "index": 2,
            "results": [],
            "pytest_records": [],
            "nextest_records": [],
            "methods": [
                json.dumps({"nodeid": "tests/test_x.py::test_one", "method": "Insert"})
            ],
            "fixture_costs": {"engine": {"seconds": 3.0, "count": 2}},
            "problems": [],
        },
    ]
    verdict, entry = validate.merge_shard_results("abc123", 2, shards)
    assert verdict == 0
    assert entry["method_map"]["tests"]["tests/test_x.py::test_one"] == [
        "Insert",
        "Query",
    ]
    assert entry["pytest"]["fixture_costs"]["engine"] == {"seconds": 5.0, "count": 3}

    # The dotted junit classname pytest writes (no file attribute) becomes
    # the pytest nodeid the merge, the coverage proof and the targeted
    # rerun select by.
    dotted = (
        '<?xml version="1.0" encoding="utf-8"?>'
        '<testsuite><testcase classname="tests.test_x" name="test_a"'
        ' time="1.0"/></testsuite>'
    )
    assert validate.parse_junit(dotted)[0]["nodeid"] == "tests/test_x.py::test_a"
    classed = (
        '<?xml version="1.0" encoding="utf-8"?>'
        '<testsuite><testcase classname="tests.test_x.Cls" name="test_b"'
        ' time="1.0"/></testsuite>'
    )
    records = validate.parse_junit(classed)
    assert records[0]["nodeid"] == "tests/test_x.py::Cls::test_b"

    # The return patch carries every tree file the run changed on the host,
    # not only the captures: the lane host's cargo rewrote Cargo.lock and the
    # generated workspace-hack manifest mid-run, and the fetch applied both.
    # The merge puts tracked files back to the submitted tree — the verdict is
    # keyed by that tree's SHA — leaves an untracked file on disk but out of
    # the index, and never touches the store's own paths.
    repo = tmp_path / "repo"
    (repo / "sub").mkdir(parents=True)
    (repo / "Cargo.lock").write_text("version = 4\n")
    (repo / "sub" / "lib.rs").write_text("old\n")
    git = ["git", "-c", "user.email=lane@test", "-c", "user.name=lane"]
    subprocess.run(["git", "init", "-q"], cwd=repo, check=True)
    subprocess.run(
        [*git, "add", "--", "Cargo.lock", "sub/lib.rs"], cwd=repo, check=True
    )
    subprocess.run([*git, "commit", "-qm", "base"], cwd=repo, check=True)
    before = validate.dirty_paths(repo)
    assert before == set()

    # What the fetch's apply leaves behind, staged as the 3-way apply stages
    # it: a rewritten tracked file, a deleted tracked file, a capture under
    # the store, and a file the submitted tree never tracked (staged); plus a
    # second untracked file the apply left out of the index.
    (repo / "Cargo.lock").write_text("version = 5\n")
    (repo / "sub" / "lib.rs").unlink()
    (repo / ".validate").mkdir()
    (repo / ".validate" / "capture-x.json").write_text("{}")
    (repo / "generated.txt").write_text("junk\n")
    (repo / "loose.txt").write_text("junk\n")
    subprocess.run([*git, "add", "-u", "--", "Cargo.lock", "sub/lib.rs"], cwd=repo)
    subprocess.run(
        [*git, "add", "--", ".validate/capture-x.json", "generated.txt"], cwd=repo
    )
    after = validate.dirty_paths(repo)
    assert after == {
        ".validate/capture-x.json",
        "Cargo.lock",
        "generated.txt",
        "loose.txt",
        "sub/lib.rs",
    }

    restored, notes = validate.restore_submitted_tree(repo, before, after)
    # The tracked files go back to HEAD; the staged-new file goes back to the
    # submitted tree's state too, which is "not there".
    assert restored == ["Cargo.lock", "generated.txt", "sub/lib.rs"]
    assert (repo / "Cargo.lock").read_text() == "version = 4\n"
    assert (repo / "sub" / "lib.rs").read_text() == "old\n"
    assert not (repo / "generated.txt").exists()
    assert (repo / ".validate" / "capture-x.json").exists()
    # The purely untracked file stays on disk, out of the index, reported.
    assert (repo / "loose.txt").exists()
    assert len(notes) == 1 and "loose.txt" in notes[0]
    status = subprocess.run(
        ["git", "status", "--porcelain"], cwd=repo, capture_output=True, text=True
    ).stdout
    lines = status.splitlines()
    # The store's entry stays staged for the merge's own unstage step, the
    # untracked file is out of the index, and the tracked files are clean.
    assert "A  .validate/capture-x.json" in lines
    assert "?? loose.txt" in lines
    assert not any(
        name in line
        for line in lines
        for name in ("Cargo.lock", "sub/lib.rs", "generated.txt")
    )


@pytest.mark.spec("MEDULLA-CONTRACT-R083.4")
def test_the_merge_fetches_a_second_runs_captures_over_another_runs(
    tmp_path, monkeypatch
):
    # Two runs of one tree: the second run's merge must not reuse the first
    # run's junit — the store keys by tree SHA, and a stale reuse would key
    # this verdict's records to the wrong run. The capture directory carries
    # the run id it holds: without it (or with another run's, or a file of
    # this run missing) the shard's whole capture directory is dropped and
    # re-fetched; with it, a re-merge of the same plan reuses the captures.
    repo = tmp_path / "repo"
    repo.mkdir()
    git = ["git", "-c", "user.email=lane@test", "-c", "user.name=lane"]
    subprocess.run(["git", "init", "-q"], cwd=repo, check=True)
    (repo / "README").write_text("base\n")
    subprocess.run([*git, "add", "--", "README"], cwd=repo, check=True)
    subprocess.run([*git, "commit", "-qm", "base"], cwd=repo, check=True)

    tree_sha = "abc123"
    capture = repo / ".validate" / f"capture-{tree_sha}" / "shard-1-of-1"
    capture.mkdir(parents=True)
    # Run 1's captures on disk: its junit and a methods file the fresh
    # return does not carry.
    (capture / "pytest-junit.xml").write_text(_junit([("test_stale", "passed")]))
    (capture / "methods-1.jsonl").write_text("{}\n")

    # The fresh run's captures, and a fake lane tool whose fetch places them.
    fresh = tmp_path / "fresh"
    fresh.mkdir()
    (fresh / "pytest-junit.xml").write_text(_junit([("test_fresh", "passed")]))
    (fresh / "methods-2.jsonl").write_text("{}\n")
    counter = tmp_path / "fetch-count"
    counter.write_text("0")
    tool = tmp_path / "lane-tool"
    tool.write_text(
        "#!/usr/bin/env python3\n"
        "import json, os, shutil, sys\n"
        "from pathlib import Path\n"
        "args = sys.argv[1:]\n"
        "if args and args[0] == 'status':\n"
        "    print(json.dumps({'state': 'finished', 'results': []}))\n"
        "elif args and args[0] == 'fetch':\n"
        "    counter = Path(os.environ['FAKE_FETCH_COUNTER'])\n"
        "    counter.write_text(str(int(counter.read_text()) + 1))\n"
        "    dest = Path(os.environ['FAKE_CAPTURE_DIR'])\n"
        "    dest.mkdir(parents=True, exist_ok=True)\n"
        "    for item in Path(os.environ['FAKE_FRESH_DIR']).iterdir():\n"
        "        shutil.copy2(item, dest / item.name)\n"
        "else:\n"
        "    sys.exit(f'unexpected args {args}')\n"
    )
    tool.chmod(0o755)
    monkeypatch.setenv("FAKE_FETCH_COUNTER", str(counter))
    monkeypatch.setenv("FAKE_FRESH_DIR", str(fresh))
    monkeypatch.setenv("FAKE_CAPTURE_DIR", str(capture))

    payload = {
        "schema": validate.STORE_SCHEMA,
        "tree_sha": tree_sha,
        "total": 1,
        "hosts": ["HOST"],
        "runs": [{"run_id": "run-2", "host": "HOST", "index": 1}],
        "skip_nextest": True,
        "skip_pytest": False,
        "pytest_path": "tests/",
        "seed_source": "test",
        "submitted": "2026-12-13T00:00:00Z",
    }
    states = {
        "run-2": {
            "state": "finished",
            "results": [{"label": "pytest", "exit": 0, "seconds": 5}],
        }
    }
    verdict = validate._merge_collected(
        repo,
        payload,
        states,
        tool=str(tool),
        pytest_path="tests/",
        verify_coverage=False,
    )
    assert verdict == 0
    # The fetch ran despite run 1's junit being on disk, and the verdict's
    # records are run 2's: run 1's junit and its methods file are gone.
    assert counter.read_text() == "1"
    entry = validate.load_store(repo)[tree_sha]
    nodeids = {record["nodeid"] for record in entry["pytest"]["tests"]}
    assert nodeids == {"tests/test_x.py::test_fresh"}
    assert not (capture / "methods-1.jsonl").exists()
    assert (capture / "methods-2.jsonl").exists()
    # The capture directory records which run's captures it holds.
    assert (capture / validate.RUN_MARKER).read_text().strip() == "run-2"

    # A re-merge of the same plan reuses them instead of re-fetching.
    verdict2 = validate._merge_collected(
        repo,
        payload,
        states,
        tool=str(tool),
        pytest_path="tests/",
        verify_coverage=False,
    )
    assert verdict2 == 0
    assert counter.read_text() == "1"


@pytest.mark.spec("MEDULLA-CONTRACT-R083.4")
def test_the_cli_maps_the_suite_flags_and_the_collect_merge(monkeypatch):
    # --pytest-only skips the nextest suite and --nextest-only skips the
    # pytest suite, in the sharded path and in the local one alike.
    seen: dict = {}

    def fake_sharded(root, total, hosts, **kwargs):
        seen.clear()
        seen.update(kwargs)
        seen["total"] = total
        return 0

    def fake_full(root, packages, shard, workers, extra, skip_nextest, skip_pytest):
        seen.clear()
        seen["skip_nextest"] = skip_nextest
        seen["skip_pytest"] = skip_pytest
        return 0

    monkeypatch.setattr(validate, "run_sharded_full", fake_sharded)
    monkeypatch.setattr(validate, "run_full", fake_full)

    assert (
        validate.main(["full", "--shards", "3", "--hosts", "h1,h2", "--pytest-only"])
        == 0
    )
    assert seen["skip_nextest"] is True
    assert seen["skip_pytest"] is False

    assert (
        validate.main(["full", "--shards", "3", "--hosts", "h1,h2", "--nextest-only"])
        == 0
    )
    assert seen["skip_nextest"] is False
    assert seen["skip_pytest"] is True

    # The local path maps the same way.
    assert validate.main(["full", "--pytest-only"]) == 0
    assert seen["skip_nextest"] is True
    assert seen["skip_pytest"] is False

    # --collect-only alone merges the recorded plan instead of submitting.
    assert validate.main(["full", "--collect-only"]) == 0
    assert seen["collect_only"] is True
    # --collect-only with --shards refuses: the plan, not a new split, wins.
    assert (
        validate.main(["full", "--collect-only", "--shards", "2", "--hosts", "h"]) == 2
    )
